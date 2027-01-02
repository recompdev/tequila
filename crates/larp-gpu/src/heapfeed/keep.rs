// Adapted from larp-more-better v0.6.3 (GPL-3.0-or-later).
//! Pool for large (>4 MiB) fed-heap upload buffers (`LARP_OPT_FEED_KEEP_UPLOAD`,
//! on by default; `0` disables).
//!
//! Pieces larger than `ARENA_PIECE_MOST` (4 MiB, such as the ~12 MiB per-frame
//! heap flip on non-ReBAR GPUs) bypass the 16 MiB staging arenas and get a
//! dedicated upload buffer. Keeping up to 4 buffers (64 MiB max) and reusing
//! the smallest finished buffer avoids allocating, mapping, and retiring a
//! ~12 MiB upload buffer every frame. No-op on ReBAR GPUs (`MAPPED_BASE != 0`).

use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::staging::{self, Piece, Staging};

/// Largest dedicated upload buffer kept in the pool.
const ONE_MOST: u64 = 32 << 20;
/// Maximum total bytes and buffer count retained.
const MOST_BYTES: u64 = 64 << 20;
const MOST_COUNT: usize = 4;
/// Allocation rounding granularity.
const STEP: u64 = 1 << 20;
/// Idle sweeps before retiring an unused pooled buffer.
const IDLE_SWEEPS: u8 = 3;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        !std::env::var("LARP_OPT_FEED_KEEP_UPLOAD")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
    })
}

struct Entry<B> {
    buffer: B,
    data: *mut u8,
    len: u64,
    sent_in: u64,
    idle_sweeps: u8,
}

struct Pool<B> {
    kept: Vec<Entry<B>>,
    reused: u64,
}

// SAFETY: `data` points into a persistently mapped upload buffer owned by `Entry::buffer`;
// all access is serialized by `POOL`; D3D12 resources are free-threaded.
unsafe impl<B: Send> Send for Pool<B> {}

impl<B> Pool<B> {
    const fn new() -> Pool<B> {
        Pool {
            kept: Vec::new(),
            reused: 0,
        }
    }

    fn bytes(&self) -> u64 {
        self.kept.iter().map(|e| e.len).sum()
    }

    fn take(&mut self, len: u64, finished: u64) -> Option<Entry<B>> {
        let i = self
            .kept
            .iter()
            .enumerate()
            .filter(|(_, e)| e.len >= len && e.sent_in <= finished)
            .min_by_key(|(_, e)| e.len)
            .map(|(i, _)| i)?;
        self.reused += 1;
        Some(self.kept.swap_remove(i))
    }

    fn put(&mut self, e: Entry<B>, finished: u64) -> (Vec<Entry<B>>, Option<Entry<B>>) {
        if e.len > ONE_MOST {
            return (Vec::new(), Some(e));
        }
        let mut gone = Vec::new();
        while self.kept.len() >= MOST_COUNT || self.bytes() + e.len > MOST_BYTES {
            let idle = self
                .kept
                .iter()
                .enumerate()
                .filter(|(_, k)| k.sent_in <= finished)
                .min_by_key(|(_, k)| k.len)
                .map(|(i, _)| i);
            match idle {
                Some(i) => gone.push(self.kept.swap_remove(i)),
                None => return (gone, Some(e)),
            }
        }
        self.kept.push(e);
        (gone, None)
    }

    fn sweep(&mut self, finished: u64) -> Vec<Entry<B>> {
        let mut gone = Vec::new();
        let mut i = 0;
        while i < self.kept.len() {
            let e = &mut self.kept[i];
            if e.sent_in <= finished {
                e.idle_sweeps += 1;
                if e.idle_sweeps >= IDLE_SWEEPS {
                    gone.push(self.kept.swap_remove(i));
                    continue;
                }
            }
            i += 1;
        }
        gone
    }
}

static POOL: Mutex<Pool<ID3D12Resource>> = Mutex::new(Pool::new());

// Wrap the local staging API without exposing its private arena bookkeeping.
// Creation and eviction must stay outside the feed/shard locks.
pub(super) enum Want {
    Staging(staging::Want),
    Dedicated(u64),
}

pub(super) enum Made {
    Staging(staging::Made),
    Dedicated(Piece, u64),
}

/// A feed retry can need an arena for small writes that arrived during a
/// dedicated allocation. Keep the two reservations independent across retries.
/// Both are owned by the caller, outside the feed lock.
pub(super) struct Reservations<T = Made> {
    arena: Option<T>,
    dedicated: Option<T>,
}

impl<T> Reservations<T> {
    pub(super) fn new() -> Self {
        Self { arena: None, dedicated: None }
    }

    pub(super) fn for_flush(&mut self, max_span: u64) -> &mut Option<T> {
        debug_assert!(max_span <= staging::ARENA_PIECE_MOST);
        &mut self.arena
    }

    /// The caller's range may have shrunk after ownership changed. It can
    /// still use the dedicated buffer it requested. `cut_from` checks capacity.
    pub(super) fn for_range(&mut self, len: u64) -> &mut Option<T> {
        if len > staging::ARENA_PIECE_MOST || (self.arena.is_none() && self.dedicated.is_some()) {
            &mut self.dedicated
        } else {
            &mut self.arena
        }
    }
}

impl Reservations {
    /// Called only after unlocking. A changed range can supersede an earlier
    /// request of the same kind, but an arena must not displace a large upload.
    pub(super) fn prepare(&mut self, want: Want) -> bool {
        let dedicated = match &want {
            Want::Dedicated(_) => true,
            Want::Staging(w) => w.is_dedicated(),
        };
        let slot = if dedicated { &mut self.dedicated } else { &mut self.arena };
        drop(slot.take());
        *slot = want.make();
        slot.is_some()
    }
}

fn eligible(len: u64) -> bool {
    len > 4 << 20 && len <= ONE_MOST && on() && super::FED.get().is_none_or(|heap| heap.fed_mapping().is_none())
}

pub(super) fn cut_from(staging: &mut Staging, len: u64, made: &mut Option<Made>) -> Result<Piece, Want> {
    if eligible(len) {
        if matches!(made, Some(Made::Dedicated(_, room)) if *room >= len)
            && let Some(Made::Dedicated(piece, _)) = made.take()
        {
            return Ok(piece);
        }
        return Err(Want::Dedicated(len));
    }
    if matches!(made, Some(Made::Staging(_)))
        && let Some(Made::Staging(buffer)) = made.take()
    {
        let mut pending = Some(buffer);
        let result = staging.cut_from(len, &mut pending);
        *made = pending.map(Made::Staging);
        return result.map_err(Want::Staging);
    }
    match staging.cut(len) {
        Ok(piece) => Ok(piece),
        Err(want) => {
            if matches!(made, Some(Made::Dedicated(_, room)) if *room >= len)
                && let Some(Made::Dedicated(piece, _)) = made.take()
            {
                return Ok(piece);
            }
            Err(Want::Staging(want))
        }
    }
}

impl Want {
    pub(super) fn make(self) -> Option<Made> {
        let len = match self {
            // The title announces a range once: without memory for a whole
            // arena, make just this piece, as for a close.
            Self::Staging(want) => return want.make_for_close().map(Made::Staging),
            Self::Dedicated(len) => len,
        };
        let hit = POOL
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take(len, crate::host::finished());
        let (buffer, data, room) = if let Some(e) = hit {
            (e.buffer, e.data, e.len)
        } else {
            let host = crate::host::host()?;
            let make = |n| {
                host.upload_buffer(crate::hostmem::Pool::Upload, n)
                    .map(|(b, p)| (b, p, n))
            };
            let room = grown(len);
            let fresh = make(room).or_else(|| (room != len).then(|| make(len)).flatten())?;
            super::uploads_made(false, fresh.2);
            fresh
        };
        Some(Made::Dedicated(
            Piece {
                buffer,
                offset: 0,
                data,
                arena: None,
            },
            room,
        ))
    }
}

fn grown(len: u64) -> u64 {
    if len > ONE_MOST {
        return len;
    }
    (len + len / 8).next_multiple_of(STEP).min(ONE_MOST).max(len)
}

/// Dedicated pieces start at byte zero and own their original persistent
/// mapping. Transfer it with the resource without an extra Map/Unmap pair.
pub(super) fn keep(buffer: ID3D12Resource, data: *mut u8, number: u64) -> Option<ID3D12Resource> {
    if !on() {
        return Some(buffer);
    }
    // SAFETY: live D3D12 buffer.
    let len = unsafe { buffer.GetDesc() }.Width;
    if !eligible(len) {
        return Some(buffer);
    }
    if data.is_null() {
        return Some(buffer);
    }
    let entry = Entry {
        buffer,
        data,
        len,
        sent_in: number,
        idle_sweeps: 0,
    };
    let (gone, back) = POOL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .put(entry, crate::host::finished());
    for e in gone {
        crate::host::retire(e.buffer);
    }
    back.map(|e| e.buffer)
}

pub(super) fn sweep() {
    if !on() {
        return;
    }
    let gone = POOL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .sweep(crate::host::finished());
    for e in gone {
        crate::host::retire(e.buffer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: u32, len: u64, sent_in: u64) -> Entry<u32> {
        Entry {
            buffer: id,
            data: std::ptr::null_mut(),
            len,
            sent_in,
            idle_sweeps: 0,
        }
    }

    const MB: u64 = 1 << 20;

    #[test]
    #[ignore = "requires an isolated D3D12 upload pool"]
    fn large_upload_reuses_the_original_mapping() {
        let Some(Made::Dedicated(piece, room)) = Want::Dedicated(6 << 20).make() else {
            panic!("dedicated upload");
        };
        let (ptr, address) = (piece.data, unsafe { piece.buffer.GetGPUVirtualAddress() });
        assert!(keep(piece.buffer, ptr, crate::host::finished()).is_none());
        let Some(Made::Dedicated(reused, capacity)) = Want::Dedicated(5 << 20).make() else {
            panic!("reusable upload");
        };
        assert_eq!(capacity, room);
        assert_eq!(reused.data, ptr);
        assert_eq!(unsafe { reused.buffer.GetGPUVirtualAddress() }, address);
    }

    #[test]
    fn in_use_buffer_is_never_reused() {
        let mut pool = Pool::new();
        assert!(pool.put(e(1, 13 * MB, 10), 9).1.is_none());
        assert!(pool.take(12 * MB, 9).is_none());
        assert_eq!(pool.take(12 * MB, 10).map(|e| e.buffer), Some(1));
        assert!(pool.kept.is_empty());
    }

    #[test]
    fn smallest_fitting_finished_buffer_is_reused() {
        let mut pool = Pool::new();
        for (id, len) in [(1, 20 * MB), (2, 13 * MB), (3, 11 * MB)] {
            assert!(pool.put(e(id, len, 1), 0).1.is_none());
        }
        assert_eq!(pool.take(12 * MB, 5).map(|e| e.buffer), Some(2));
        assert_eq!(pool.take(12 * MB, 5).map(|e| e.buffer), Some(1));
        assert!(pool.take(12 * MB, 5).is_none());
        assert_eq!(pool.reused, 2);
    }

    #[test]
    fn idle_buffers_evict_after_three_sweeps() {
        let mut pool = Pool::new();
        assert!(pool.put(e(1, 12 * MB, 5), 4).1.is_none());
        assert!(pool.put(e(2, 12 * MB, 50), 4).1.is_none());
        assert!(pool.sweep(10).is_empty());
        assert!(pool.sweep(10).is_empty());
        let gone = pool.sweep(10);
        assert_eq!(gone.iter().map(|g| g.buffer).collect::<Vec<_>>(), vec![1]);
        assert_eq!(pool.kept.len(), 1);
    }

    #[test]
    fn grown_rounds_up_with_headroom_up_to_cap() {
        assert_eq!(grown(12 * MB), 14 * MB);
        assert_eq!(grown(31 * MB), 32 * MB);
        assert_eq!(grown(40 * MB), 40 * MB);
    }

    #[test]
    fn small_flush_cannot_consume_a_dedicated_retry() {
        let mut pending = Reservations::new();
        let big = staging::ARENA_PIECE_MOST + 1;
        *pending.for_range(big) = Some(123);
        assert!(pending.for_flush(64).take().is_none());
        *pending.for_flush(staging::ARENA_PIECE_MOST) = Some(456);
        assert_eq!(pending.for_flush(64).take(), Some(456));
        assert_eq!(pending.for_range(big).take(), Some(123));
        assert!(pending.for_range(big).is_none());
    }

    #[test]
    fn smaller_retry_can_still_take_its_own_buffer() {
        let mut pending = Reservations::new();
        *pending.for_range(8 << 20) = Some(123);
        assert!(pending.for_flush(256 << 10).take().is_none());
        assert_eq!(pending.for_range(2 << 20).take(), Some(123));
    }
}
