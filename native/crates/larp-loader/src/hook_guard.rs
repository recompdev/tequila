//! Watches the entries of inline hooks for code that another module writes
//! over them: a jump taken away, or `int3` padding laid where execution can
//! arrive. It only reads memory, and the table is fixed in size: sites past
//! [`CAPACITY`] are not watched.

use std::sync::{Mutex, MutexGuard};

/// The most sites watched.
pub const CAPACITY: usize = 256;
/// Bytes kept of each site.
pub const SNAPSHOT: usize = 16;
/// Bytes kept of an owner's name.
const OWNER: usize = 64;

/// `int3`.
const TRAP: u8 = 0xCC;

/// How a jump was damaged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverwriteKind {
    /// A jump is still there, with new traps behind it.
    Int3InResumePad,
    /// The jump gave way to other bytes, traps among them.
    Int3OverJump,
    /// The jump gave way to other code.
    JumpRemoved,
}

/// A watched site that changed for the worse.
#[derive(Debug, Clone)]
pub struct HookConflict {
    pub site: usize,
    pub prev_owner: String,
    pub new_owner: String,
    pub kind: OverwriteKind,
    pub before: [u8; SNAPSHOT],
    pub after: [u8; SNAPSHOT],
    /// How many bytes of `before` and `after` were watched.
    pub len: usize,
}

#[derive(Clone, Copy)]
struct Watched {
    site: usize,
    orig_bytes: [u8; SNAPSHOT],
    len: usize,
    owner: [u8; OWNER],
    owner_len: usize,
}

impl Watched {
    const EMPTY: Self = Self {
        site: 0,
        orig_bytes: [0; SNAPSHOT],
        len: 0,
        owner: [0; OWNER],
        owner_len: 0,
    };

    fn set_owner(&mut self, owner: &str) {
        let mut end = owner.len().min(OWNER);
        while !owner.is_char_boundary(end) {
            end -= 1;
        }
        self.owner[..end].copy_from_slice(&owner.as_bytes()[..end]);
        self.owner_len = end;
    }
}

static TABLE: Mutex<[Watched; CAPACITY]> = Mutex::new([Watched::EMPTY; CAPACITY]);

fn table() -> MutexGuard<'static, [Watched; CAPACITY]> {
    TABLE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Watches `site`, whose bytes are now `bytes` and were written by `owner`.
/// A site already watched is brought up to date.
pub fn record_detour(site: usize, owner: &str, bytes: &[u8]) {
    if site == 0 || bytes.is_empty() {
        return;
    }
    let mut table = table();
    let found = table.iter().position(|w| w.site == site);
    let Some(at) = found.or_else(|| table.iter().position(|w| w.site == 0)) else {
        return;
    };
    let watched = &mut table[at];
    watched.site = site;
    watched.len = bytes.len().min(SNAPSHOT);
    watched.orig_bytes[..watched.len].copy_from_slice(&bytes[..watched.len]);
    watched.set_owner(owner);
}

/// The length of the jump `code` starts with: `jmp rel32`, or `jmp [rip+d]`
/// (with its address where that follows at once).
fn jump_len(code: &[u8]) -> Option<usize> {
    match code {
        [0xE9, _, _, _, _, ..] => Some(5),
        [0xFF, 0x25, 0, 0, 0, 0, ..] => Some(14),
        [0xFF, 0x25, _, _, _, _, ..] => Some(6),
        _ => None,
    }
}

/// Whether the change from `before` to `after` damaged a jump that was
/// there. A jump that was only aimed elsewhere (a chained hook) is fine, and
/// so are traps that were there already.
pub fn check_overwrite(before: &[u8], after: &[u8]) -> Option<OverwriteKind> {
    jump_len(before)?;
    if before == after {
        return None;
    }
    let new_trap = |from: usize| {
        after
            .iter()
            .enumerate()
            .skip(from)
            .any(|(i, &byte)| byte == TRAP && before.get(i) != Some(&TRAP))
    };
    match jump_len(after) {
        // The jump's own operand may hold any byte: only what follows counts.
        Some(len) => new_trap(len).then_some(OverwriteKind::Int3InResumePad),
        None if new_trap(0) => Some(OverwriteKind::Int3OverJump),
        None => Some(OverwriteKind::JumpRemoved),
    }
}

/// Reads every watched site again after `last_loaded_mod` was loaded, and
/// returns those it damaged. What was read is what the next call compares
/// with, so a change is reported once.
pub fn verify_recorded(last_loaded_mod: &str) -> Vec<HookConflict> {
    let mut conflicts = Vec::new();
    for watched in table().iter_mut().filter(|w| w.site != 0) {
        // Unreadable (unloaded, or no access): left as it was.
        let Some(mut now) = crate::crash::diagnostic_bytes::<SNAPSHOT>(watched.site) else {
            continue;
        };
        let len = watched.len;
        now[len..].fill(0);
        let before = watched.orig_bytes;
        if before == now {
            continue;
        }
        if let Some(kind) = check_overwrite(&before[..len], &now[..len]) {
            conflicts.push(HookConflict {
                site: watched.site,
                prev_owner: String::from_utf8_lossy(&watched.owner[..watched.owner_len])
                    .into_owned(),
                new_owner: last_loaded_mod.to_owned(),
                kind,
                before,
                after: now,
                len,
            });
        }
        watched.orig_bytes = now;
        watched.set_owner(last_loaded_mod);
    }
    conflicts
}

#[cfg(test)]
mod tests {
    use super::{OverwriteKind, check_overwrite, record_detour, verify_recorded};

    const NEAR: [u8; 8] = [0xE9, 1, 2, 3, 4, 0x48, 0x89, 0x5C];
    const FAR: [u8; 16] = [0xFF, 0x25, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 0x90, 0x90];

    #[test]
    fn a_chained_or_unchanged_jump_is_fine() {
        assert_eq!(check_overwrite(&NEAR, &NEAR), None);
        let chained = [0xE9, 0xCC, 0xCC, 9, 9, 0x48, 0x89, 0x5C];
        assert_eq!(check_overwrite(&NEAR, &chained), None);
        let padded = [0xE9, 1, 2, 3, 4, 0xCC, 0xCC, 0xCC];
        assert_eq!(
            check_overwrite(&padded, &[0xE9, 5, 6, 7, 8, 0xCC, 0xCC, 0xCC]),
            None
        );
        let mut aimed = FAR;
        aimed[6] = 0xCC;
        assert_eq!(check_overwrite(&FAR, &aimed), None);
    }

    #[test]
    fn traps_or_other_code_over_a_jump_are_reported() {
        let padded = [0xE9, 9, 9, 9, 9, 0xCC, 0x89, 0x5C];
        assert_eq!(
            check_overwrite(&NEAR, &padded),
            Some(OverwriteKind::Int3InResumePad)
        );
        let trapped = [0xCC; 16];
        assert_eq!(
            check_overwrite(&FAR, &trapped),
            Some(OverwriteKind::Int3OverJump)
        );
        let plain = [0x48, 0x89, 0x5C, 0x24, 0x08, 0x48, 0x89, 0x5C];
        assert_eq!(
            check_overwrite(&NEAR, &plain),
            Some(OverwriteKind::JumpRemoved)
        );
        assert_eq!(check_overwrite(&plain, &trapped[..8]), None);
    }

    #[test]
    fn a_change_is_reported_once() {
        let mut code = [0u8; 16];
        code[..8].copy_from_slice(&NEAR);
        let code = std::hint::black_box(&mut code);
        let site = code.as_ptr() as usize;
        record_detour(site, "first", code);
        code[5] = 0xCC;
        std::hint::black_box(&*code);
        let found: Vec<_> = verify_recorded("second")
            .into_iter()
            .filter(|c| c.site == site)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].prev_owner.as_str(), found[0].new_owner.as_str()),
            ("first", "second")
        );
        assert!(verify_recorded("third").iter().all(|c| c.site != site));
    }
}
