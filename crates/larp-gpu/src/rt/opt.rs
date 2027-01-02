// Adapted from larp-more-better v0.6.3 rt/opt.rs, GPL-3.0-or-later.
//! Ray-tracing CPU and VRAM optimizations (on by default; each individually
//! disableable via `LARP_OPT_RT_*=0`):
//!
//! - `LARP_OPT_RT_PREBUILD_MEMO`: caches `GetRaytracingAccelerationStructurePrebuildInfo`
//!   by input geometry shape.
//! - `LARP_OPT_RT_KEPT_PLACE`: reuses a standing acceleration structure's buffer/span
//!   when rebuilding or updating at the same address and size, avoiding the title's
//!   arena lock and duplicate span reservation.
//! - `LARP_OPT_RT_LIVE_LEAN`: builds `rt::Live` in one pass, deduplicating host
//!   buffers before cloning COM pointers (eliminating redundant `AddRef`/`Release` ops).
//! - `LARP_OPT_RT_NO_POSITIONS`: when `LARP_SHADER_REPLACE=0` (and no shader binds
//!   the positions pool), skips copying BLAS triangle positions into the pool.
//! - `LARP_OPT_RT_ONE_READ`: reads the 24-byte RT header and 56-byte geometry desc
//!   from title memory in a single contiguous read instead of per-field reads.
//! - `LARP_OPT_RT_SAID_LOCAL`: per-thread cache ahead of `walks_bound` / `walks_unbuilt`
//!   so repeated binds skip the shared log lock.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use crate::optimization as enabled;

struct Switches {
    memo: bool,
    kept: bool,
    lean: bool,
    no_positions: bool,
    one_read: bool,
    said_local: bool,
    replace_off: bool,
}

static SWITCHES: OnceLock<Switches> = OnceLock::new();

// In Tequila the replacement loader treats "0" as a folder name.
// It can also be pointed at an empty directory. Check the immutable pack
// identity for these candidates, so a real pack named "0" always wins.
fn replacements_off() -> bool {
    let Some(path) = std::env::var_os("LARP_SHADER_REPLACE") else {
        return false;
    };
    let explicit = path == "0" || path.to_str().is_some_and(|v| v.eq_ignore_ascii_case("off"));
    if !explicit && !std::fs::read_dir(&path).is_ok_and(|mut files| files.next().is_none()) {
        return false;
    }
    let active = crate::shader_replace::identity();
    // Replacements::identity starts with the selected file count (u64).
    active == *blake3::hash(&0u64.to_le_bytes()).as_bytes()
        || (explicit && active == *blake3::hash(b"no shader replacements").as_bytes())
}

fn switches() -> &'static Switches {
    SWITCHES.get_or_init(|| {
        let s = Switches {
            memo: enabled("LARP_OPT_RT_PREBUILD_MEMO"),
            kept: enabled("LARP_OPT_RT_KEPT_PLACE"),
            lean: enabled("LARP_OPT_RT_LIVE_LEAN"),
            no_positions: enabled("LARP_OPT_RT_NO_POSITIONS"),
            one_read: enabled("LARP_OPT_RT_ONE_READ"),
            said_local: enabled("LARP_OPT_RT_SAID_LOCAL"),
            replace_off: replacements_off(),
        };
        tracing::info!(
            prebuild_memo = s.memo,
            kept_place = s.kept,
            live_lean = s.lean,
            no_positions = s.no_positions && s.replace_off,
            one_read = s.one_read,
            said_local = s.said_local,
            "ray tracing CPU optimizations (LARP_OPT_RT_*)"
        );
        s
    })
}

/// `LARP_OPT_RT_PREBUILD_MEMO` (default on): `super::prebuild` keeps the
/// driver's prebuild sizes by input shape.
pub(super) fn memo() -> bool {
    switches().memo
}

// Reuse only a published, exact-size title allocation. Pending writers,
// compacted slab leases and changed sizes take the normal placement path.
pub(super) fn kept_place(dest: u64, need: u64, top: bool) -> Option<super::Placement> {
    if !switches().kept || need == 0 {
        return None;
    }
    let map = super::map_read();
    let versions = map.as_ref()?.get(&dest)?;
    let s = versions.standing()?;
    if s.gpu != dest || s.top != top || s.lease.is_some() || s.size != need {
        return None;
    }
    Some(super::Placement::Block {
        resource: s.resource.clone(),
        span: s.span.clone(),
        capacity: need,
    })
}

// Scoped tables still resolve pending generations per recording list.
// Adjacent BLASes frequently share a slab, so skip even the set lookup.
#[derive(Default)]
pub(super) struct LiveBuffers {
    last: Option<usize>,
    seen: crate::host::FastSet<usize>,
}

impl LiveBuffers {
    pub(super) fn first(&mut self, raw: usize) -> bool {
        if switches().lean && self.last.replace(raw) == Some(raw) {
            return false;
        }
        self.seen.insert(raw)
    }
}

// ---- NO_POSITIONS ----

static POOL_WANTED: AtomicBool = AtomicBool::new(false);

pub(super) fn copied_triangles(triangles: u64) -> u64 {
    let s = switches();
    copy_count(
        triangles,
        s.no_positions,
        s.replace_off,
        POOL_WANTED.load(Ordering::Acquire),
    )
}

fn copy_count(triangles: u64, skip: bool, replace_off: bool, wanted: bool) -> u64 {
    if skip && replace_off && !wanted {
        0
    } else {
        triangles
    }
}

pub(super) fn pool_asked() {
    let s = switches();
    if !(s.no_positions && s.replace_off) || POOL_WANTED.swap(true, Ordering::AcqRel) {
        return;
    }
    tracing::warn!(
        "RT positions pool requested without active shader replacements; re-enabling BLAS position copies"
    );
}

// A local window cannot leak into a nested header or outlive a call.
// A failed contiguous probe falls back to the original guarded field reads.
pub(super) struct Window<const N: usize> {
    at: u64,
    bytes: Option<[u8; N]>,
}

impl<const N: usize> Window<N> {
    pub(super) fn new(at: u64) -> Self {
        let bytes = (switches().one_read && at >= 0x1_0000 && at.checked_add(N as u64).is_some())
            .then(|| {
                let mut bytes = [0; N];
                (crate::safecopy::copy_known(at as *const u8, bytes.as_mut_ptr(), N)
                    || crate::host::read_into(at as *const u8, &mut bytes))
                .then_some(bytes)
            })
            .flatten();
        Self { at, bytes }
    }

    fn field<const M: usize>(&self, at: u64) -> Option<[u8; M]> {
        let off = usize::try_from(at.checked_sub(self.at)?).ok()?;
        self.bytes
            .as_ref()?
            .get(off..off.checked_add(M)?)?
            .try_into()
            .ok()
    }

    pub(super) fn word(&self, at: u64) -> Option<u32> {
        self.field(at)
            .map(u32::from_le_bytes)
            .or_else(|| super::read(at))
    }

    pub(super) fn long(&self, at: u64) -> Option<u64> {
        self.field(at)
            .map(u64::from_le_bytes)
            .or_else(|| super::read(at))
    }
}

// ---- SAID_LOCAL ----

pub(super) const SAID_BOUND: usize = 0;
pub(super) const SAID_UNBUILT: usize = 1;
pub(super) const SAID_MISSED: usize = 2;

thread_local! {
    static SAID_HERE: std::cell::RefCell<[HashSet<String>; 3]> =
        std::cell::RefCell::new([HashSet::new(), HashSet::new(), HashSet::new()]);
}

pub(super) fn said_here(which: usize, hash: &str) -> bool {
    if !switches().said_local {
        return false;
    }
    SAID_HERE.with(|s| {
        let mut sets = s.borrow_mut();
        let seen = &mut sets[which];
        if seen.contains(hash) {
            return true;
        }
        seen.insert(hash.to_owned());
        false
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_rejects_partial_and_wrapped_fields() {
        let w = Window {
            at: 0x10000,
            bytes: Some(0xdead_beef_cafe_babe_u64.to_le_bytes()),
        };
        assert_eq!(w.long(w.at), Some(0xdead_beef_cafe_babe));
        assert_eq!(w.word(w.at + 4), Some(0xdead_beef));
        assert!(w.field::<8>(w.at + 1).is_none());
        assert!(w.field::<4>(w.at - 1).is_none());
        assert!(w.field::<4>(u64::MAX).is_none());
    }

    #[test]
    fn only_an_unbound_pool_without_replacements_can_skip_copies() {
        assert_eq!(copy_count(12, true, true, false), 0);
        assert_eq!(copy_count(12, false, true, false), 12);
        assert_eq!(copy_count(12, true, false, false), 12);
        assert_eq!(copy_count(12, true, true, true), 12);
    }

    #[test]
    fn repeated_and_interleaved_slabs_are_retained_once() {
        let mut buffers = LiveBuffers::default();
        assert_eq!(
            [1, 1, 2, 1, 3].map(|p| buffers.first(p)),
            [true, false, true, false, true]
        );
    }
}
