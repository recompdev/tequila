//! Who writes a buffer (lab): some of its places are copied before and after each draw and dispatch of one frame, and those are told behind which other bytes
//! were there. This DISTURBS, as all of the lab does: the card has to be through with everything before each of them.
//!
//! Which buffer: `TEQUILA_JOURNAL_BUFFER=0x<address>`, or the largest nobody was heard to use whose bytes change ([`super::bytes`]), or else the largest
//! nobody was heard to use. The places are such as were seen to change, if any were; else they lie evenly over it.
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::{Mutex, PoisonError, RwLock};

use tequila_journal::{note, wants};
use tequila_journal::kinds::WroteThere;
use windows::Win32::Graphics::Direct3D12::*;

use super::lab::{Drawn, alone};

/// Places, and the bytes of each: a piece [`super::bytes`] tells apart.
const SPOTS: usize = 8;
const EACH: u64 = super::bytes::FINE;
const SIDE: u64 = SPOTS as u64 * EACH;
/// Draws there is room for.
const DRAWS: u32 = 24 << 10;
/// Frames until the card is through with one for certain. (These take long.)
const READ: u32 = 20;
/// The most that are told of.
const TOLD: usize = 4000;

struct Watched {
    mark: u64,
    buffer: u64,
    bytes: u64,
    /// The places in the buffer, and where each lies for the card.
    spots: Vec<(u64, ID3D12Resource, u64)>,
    back: ID3D12Resource,
    seen: usize,
}

// SAFETY: D3D12 objects are free-threaded; each draw has places of its own in what is read back.
unsafe impl Send for Watched {}
// SAFETY: as above.
unsafe impl Sync for Watched {}

static NOW: RwLock<Option<Watched>> = RwLock::new(None);
static ON: AtomicBool = AtomicBool::new(false);
/// Frames until it is on, for as long as it stays, and until it is read.
static LEFT: AtomicU32 = AtomicU32::new(0);
static BUSY: AtomicBool = AtomicBool::new(false);
static NEXT: AtomicU32 = AtomicU32::new(0);
static DRAWN: Mutex<Vec<(u32, Drawn)>> = Mutex::new(Vec::new());

thread_local! { static AT: Cell<Option<u32>> = const { Cell::new(None) } }

#[inline]
pub(super) fn on() -> bool {
    ON.load(Relaxed)
}

pub(super) fn busy() -> bool {
    BUSY.load(Acquire)
}

/// `0x2e9220000` or `2e9220000`.
fn address(said: &str) -> Option<u64> {
    u64::from_str_radix(said.trim().trim_start_matches("0x"), 16).ok().filter(|at| *at != 0)
}

/// Some of these places, or evenly over so many bytes if there are none.
fn spots(changed: &[u64], bytes: u64) -> Vec<u64> {
    let mut all: Vec<u64> = if changed.is_empty() {
        (0..SPOTS as u64).map(|n| (bytes / SPOTS as u64 * n) / EACH * EACH).collect()
    } else {
        (0..SPOTS.min(changed.len())).map(|n| changed[n * changed.len() / SPOTS.min(changed.len())]).collect()
    };
    all.retain(|at| at + EACH <= bytes);
    all.dedup();
    all
}

/// The lab has timed its draws. `false`: there is nothing to watch.
pub(super) fn begins(mark: u64) -> bool {
    if !wants::<WroteThere>() || busy() {
        return false;
    }
    let Some(renderer) = crate::render::figures::renderer() else { return false };
    let asked = std::env::var("TEQUILA_JOURNAL_BUFFER").ok().and_then(|said| address(&said));
    let (buffer, bytes, changed) = match asked {
        Some(at) => {
            let mut found = None;
            renderer.buffers.each(|from, len, _, _| {
                if from == at {
                    found = found.max(Some(len));
                }
            });
            let Some(bytes) = found else {
                super::not_available(&format!("who writes the buffer at {at:#x}: there is none"));
                return false;
            };
            (at, bytes, super::bytes::changed(at))
        }
        None => match super::bytes::largest(true).or_else(|| super::bytes::largest(false)) {
            Some((of, changed)) => (of.at, of.bytes, changed),
            None => return false,
        },
    };
    let there = |at: u64| renderer.space.backed(buffer + at, EACH) && renderer.space.room(buffer + at) >= EACH;
    let place = |at: u64| renderer.space.place(buffer + at).map(|(from, place)| (at, from.clone(), place));
    let places: Vec<_> = spots(&changed, bytes).into_iter().filter(|&at| there(at)).filter_map(place).collect();
    if places.is_empty() {
        return false;
    }
    match super::bytes::back(&renderer.device, u64::from(DRAWS) * 2 * SIDE) {
        Ok((back, seen)) => *NOW.write().unwrap_or_else(PoisonError::into_inner) = Some(Watched { mark, buffer, bytes, spots: places, back, seen }),
        Err(why) => {
            super::not_available(&format!("who writes a buffer: {why}"));
            return false;
        }
    }
    NEXT.store(0, Relaxed);
    DRAWN.lock().unwrap_or_else(PoisonError::into_inner).clear();
    BUSY.store(true, Release);
    LEFT.store(READ + 1, Relaxed);
    ON.store(true, Release);
    true
}

/// # Safety
/// `list` is open and draws or dispatches; `to` is a place of its own.
unsafe fn copy(list: &ID3D12GraphicsCommandList7, of: &Watched, to: u64) {
    alone(list);
    for (n, (_, from, at)) in of.spots.iter().enumerate() {
        // SAFETY: the caller's; both buffers stay until the card is through ([`READ`]).
        unsafe { list.CopyBufferRegion(&of.back, to + n as u64 * EACH, from, *at, EACH) };
    }
    alone(list);
}

/// The next thing this thread records into `list` is a draw or a dispatch.
#[cold]
pub(super) fn before(list: &ID3D12GraphicsCommandList7) {
    let now = NOW.read().unwrap_or_else(PoisonError::into_inner);
    let Some(of) = now.as_ref() else { return };
    let place = NEXT.fetch_add(1, Relaxed);
    AT.set((place < DRAWS).then_some(place));
    if place < DRAWS {
        // SAFETY: a list that is open; the place is its own.
        unsafe { copy(list, of, u64::from(place) * 2 * SIDE) };
    }
}

/// It is recorded.
#[cold]
pub(super) fn after(list: &ID3D12GraphicsCommandList7, what: impl FnOnce() -> Drawn) {
    let now = NOW.read().unwrap_or_else(PoisonError::into_inner);
    let (Some(of), Some(place)) = (now.as_ref(), AT.take()) else { return };
    // SAFETY: as in `before`.
    unsafe { copy(list, of, (u64::from(place) * 2 + 1) * SIDE) };
    DRAWN.lock().unwrap_or_else(PoisonError::into_inner).push((place, what()));
}

/// A frame of the engine's is over.
pub(super) fn frame() {
    if LEFT.load(Relaxed) == 0 {
        return;
    }
    ON.store(false, Relaxed);
    if LEFT.fetch_sub(1, Relaxed) == 1 {
        let of = NOW.write().unwrap_or_else(PoisonError::into_inner).take();
        let drawn = std::mem::take(&mut *DRAWN.lock().unwrap_or_else(PoisonError::into_inner));
        let work = move || {
            if let Some(of) = of {
                tell(&of, drawn);
            }
            BUSY.store(false, Release);
        };
        if std::thread::Builder::new().name("journal watch".into()).spawn(work).is_err() {
            BUSY.store(false, Release);
        }
    }
}

/// What is other behind a draw: in how many places, and of the first the place in the buffer and its four bytes before and after.
fn other(before: &[u8], after: &[u8], spots: &[u64]) -> Option<(u64, u64, u32, u32)> {
    let word = |of: &[u8], at: usize| u32::from_le_bytes(of[at..at + 4].try_into().expect("four bytes"));
    let each = EACH as usize;
    let mut found = None;
    let mut many = 0;
    for (n, spot) in spots.iter().enumerate() {
        let own = (n * each..(n + 1) * each).step_by(4).find(|&at| word(before, at) != word(after, at));
        if let Some(at) = own {
            many += 1;
            found.get_or_insert((spot + (at - n * each) as u64, word(before, at), word(after, at)));
        }
    }
    found.map(|(at, was, is)| (many, at, was, is))
}

fn tell(of: &Watched, mut drawn: Vec<(u32, Drawn)>) {
    // SAFETY: a readback buffer of that size, mapped as long as it lives; the card is through with it.
    let all = unsafe { std::slice::from_raw_parts(of.seen as *const u8, (u64::from(DRAWS) * 2 * SIDE) as usize) };
    let spots: Vec<u64> = of.spots.iter().map(|s| s.0).collect();
    drawn.sort_unstable_by_key(|d| d.0);
    let side = |n: u64| &all[(n * SIDE) as usize..][..SIDE as usize];
    let mut changed = 0;
    for (place, d) in &drawn {
        let place = u64::from(*place);
        let Some((many, at, was, is)) = other(side(place * 2), side(place * 2 + 1), &spots) else { continue };
        changed += 1;
        if changed <= TOLD {
            note!(WroteThere {
                mark: of.mark,
                buffer: of.buffer,
                list: d.list,
                work: d.work,
                program: d.program,
                into: d.into,
                order: place,
                spots: many,
                at,
                was: was.into(),
                is: is.into()
            });
            if changed % 500 == 0 {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
    }
    let asked = NEXT.load(Relaxed);
    note!(Watched {
        mark: of.mark,
        buffer: of.buffer,
        bytes: of.bytes,
        spots: spots.len() as u64,
        draws: drawn.len() as u64,
        changed: changed as u64,
        without: asked.saturating_sub(DRAWS).into()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;
    use windows::core::Interface;

    #[test]
    fn places_are_those_that_changed_or_lie_evenly() {
        assert_eq!(spots(&[], 8 << 20), (0..8).map(|n| n << 20).collect::<Vec<u64>>());
        assert_eq!(spots(&[256, 1024], 1 << 20), [256, 1024]);
        let many: Vec<u64> = (0..80).map(|n| n * 256).collect();
        assert_eq!(spots(&many, 1 << 20), (0..8).map(|n| n * 2560).collect::<Vec<u64>>());
        assert_eq!((address("0x2e9220000"), address("2E9220000"), address("x")), (Some(0x2_e922_0000), Some(0x2_e922_0000), None));
    }

    #[test]
    fn a_draw_that_writes_is_found_and_another_is_not() {
        let Some(gpu) = Gpu::get() else { return };
        let made = |bytes| crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let (buffer, other_one) = (made(1 << 16), made(1 << 16));
        let from = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_UPLOAD, 1 << 16, D3D12_RESOURCE_FLAG_NONE);
        let mut p = std::ptr::null_mut();
        // SAFETY: an upload buffer of that size.
        unsafe {
            from.Map(0, None, Some(&mut p)).unwrap();
            std::ptr::write_bytes(p.cast::<u8>(), 7, 1 << 16);
        }
        let (back, seen) = super::super::bytes::back(&gpu.device, 8 * SIDE).unwrap();
        let of = Watched { mark: 1, buffer: 0, bytes: 1 << 16, spots: vec![(0, buffer.clone(), 0), (4096, buffer.clone(), 4096)], back, seen };
        gpu.run(|list| {
            let list: ID3D12GraphicsCommandList7 = list.cast().unwrap();
            // SAFETY: buffers of that size, which only this list uses.
            unsafe {
                list.CopyBufferRegion(&buffer, 0, &other_one, 0, 1 << 16);
                copy(&list, &of, 0);
                list.CopyBufferRegion(&other_one, 0, &from, 0, 256);
                copy(&list, &of, SIDE);
                copy(&list, &of, 2 * SIDE);
                list.CopyBufferRegion(&buffer, 4096 + 16, &from, 0, 4);
                copy(&list, &of, 3 * SIDE);
            }
        });
        // SAFETY: the card is through.
        let all = unsafe { std::slice::from_raw_parts(of.seen as *const u8, 4 * SIDE as usize) };
        let side = |n: usize| &all[n * SIDE as usize..][..SIDE as usize];
        assert_eq!(other(side(0), side(1), &[0, 4096]), None);
        assert_eq!(other(side(2), side(3), &[0, 4096]).map(|o| (o.0, o.1, o.3)), Some((1, 4096 + 16, 0x0707_0707)));
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }
}
