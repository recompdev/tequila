//! Whether somebody writes a buffer of which nobody heard a use (level 3). The ear of [`super::buffers`] does not hear a program that takes the number of a view out of
//! the game's own data, so "unused" proves nothing by itself. Here all bytes of such a buffer are read now and then and held against the time before.
//!
//! The card copies them, a few megabytes a frame, for much of it lies where the processor has no memory. What only reads a buffer leaves no trace: this
//! finds who writes, and no more.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use tequila_journal::kinds::BytesChange;
use tequila_journal::{UNKNOWN, note, wants};
use windows::Win32::Graphics::Direct3D12::*;

use crate::d3d::err;
use crate::render::recorder::Recorder;

/// What is told apart in a buffer, and what is read of one in a frame.
const PART: u64 = 64 << 10;
/// Which bytes of a part changed is known to so many: the lab looks at such pieces ([`super::watch`]).
pub(super) const FINE: u64 = 256;
const SLICE: u64 = 4 << 20;
/// Copies that can be on their way, and frames until the card is through with one for certain.
const SLOTS: usize = 10;
const FRAMES: u32 = 8;
/// So long between two looks at all of them.
const EVERY: Duration = Duration::from_secs(10);

/// A buffer to look at. `since`: when it came, for another one may be at its address later.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Wanted {
    pub(super) at: u64,
    pub(super) bytes: u64,
    pub(super) since: Instant,
}

#[derive(Clone, Copy)]
struct Slice {
    of: Wanted,
    from: u64,
    bytes: u64,
    last: bool,
}

struct Slot {
    copy: ID3D12Resource,
    /// The copy, for the processor.
    seen: usize,
    waits: Option<(u32, Slice)>,
}

#[derive(Default)]
struct Reads {
    slots: Vec<Slot>,
    /// What is still to be read in this round, the last first.
    round: Vec<Slice>,
    began: Option<Instant>,
    broken: bool,
}

// SAFETY: D3D12 objects are free-threaded; a slot's bytes are looked at by one thread at a time ([`FREE`]).
unsafe impl Send for Reads {}

static WANTED: Mutex<Vec<Wanted>> = Mutex::new(Vec::new());
static READS: Mutex<Option<Reads>> = Mutex::new(None);
/// Whether a slot is not being looked at.
static FREE: [AtomicBool; SLOTS] = [const { AtomicBool::new(true) }; SLOTS];
static KNOWN: Mutex<Option<HashMap<Wanted, Known>>> = Mutex::new(None);

/// What is known of a buffer's bytes.
#[derive(Default)]
struct Known {
    /// A sum of each part, and whether it ever became another one.
    sums: Vec<Option<u64>>,
    ever: Vec<bool>,
    /// The same of each piece of [`FINE`], in short, and a bit for each that ever became another one.
    fine: Vec<u32>,
    pieces: Vec<u64>,
    looks: u64,
    now: u64,
    empty: u64,
    first: Option<Instant>,
    last: Option<Instant>,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// These are to be looked at from now on, and no others.
pub(super) fn wanted(all: Vec<Wanted>) {
    if let Some(known) = lock(&KNOWN).as_mut() {
        known.retain(|of, _| all.contains(of));
    }
    *lock(&WANTED) = all;
}

/// Of all that were looked at twice: the largest that somebody writes (`written`), or that nobody does as far as is known. With the places that changed.
pub(super) fn largest(written: bool) -> Option<(Wanted, Vec<u64>)> {
    let known = lock(&KNOWN);
    let all = known.as_ref()?.iter().filter(|(_, k)| k.looks >= 2 && k.ever.contains(&true) == written);
    let (of, known) = all.max_by_key(|(of, _)| (of.bytes, of.at))?;
    Some((*of, known.places()))
}

/// The places that changed in the buffer at this address, as far as is known.
pub(super) fn changed(at: u64) -> Vec<u64> {
    lock(&KNOWN).as_ref().and_then(|all| all.iter().find(|(of, _)| of.at == at)).map_or_else(Vec::new, |(_, known)| known.places())
}

/// A sum of bytes that becomes another one with any of them, and whether all are noughts.
fn sum(bytes: &[u8]) -> (u64, bool) {
    let mut lanes = [0x9e37_79b9_7f4a_7c15u64, 0xc2b2_ae3d_27d4_eb4f, 0x1656_67b1_9e37_79f9, 0x85eb_ca77_c2b2_ae63];
    let mut any = 0;
    for four in bytes.chunks_exact(32) {
        for (lane, word) in lanes.iter_mut().zip(four.chunks_exact(8)) {
            let word = u64::from_le_bytes(word.try_into().expect("eight bytes"));
            any |= word;
            *lane = (*lane ^ word).wrapping_mul(0x9fb2_1c65_1e98_df25).rotate_left(29);
        }
    }
    for &byte in bytes.chunks_exact(32).remainder() {
        any |= u64::from(byte);
        lanes[0] = (lanes[0] ^ u64::from(byte)).wrapping_mul(0x9fb2_1c65_1e98_df25).rotate_left(29);
    }
    (lanes.into_iter().fold(0, |all, lane| (all ^ lane).wrapping_mul(0x9fb2_1c65_1e98_df25).rotate_left(31)), any == 0)
}

impl Known {
    fn places(&self) -> Vec<u64> {
        let bits = |(n, word): (usize, &u64)| (0..64u64).filter(move |bit| word >> bit & 1 != 0).map(move |bit| (n as u64 * 64 + bit) * FINE).collect::<Vec<_>>();
        self.pieces.iter().enumerate().filter(|(_, word)| **word != 0).flat_map(bits).collect()
    }

    fn take(&mut self, of: &Slice, bytes: &[u8]) {
        let parts = of.of.bytes.div_ceil(PART) as usize;
        self.sums.resize(parts, None);
        self.ever.resize(parts, false);
        self.fine.resize(of.of.bytes.div_ceil(FINE) as usize, 0);
        self.pieces.resize(self.fine.len().div_ceil(64), 0);
        if of.from == of.of.at {
            (self.now, self.empty) = (0, 0);
        }
        for (part, own) in ((of.from - of.of.at) / PART..).zip(bytes.chunks(PART as usize)) {
            let known = self.sums[part as usize].is_some();
            let (mut new, mut empty) = (0u64, true);
            for (n, piece) in own.chunks(FINE as usize).enumerate() {
                let (of_piece, nothing) = sum(piece);
                (new, empty) = ((new.rotate_left(23) ^ of_piece).wrapping_mul(0x9fb2_1c65_1e98_df25), empty && nothing);
                let n = part as usize * (PART / FINE) as usize + n;
                if std::mem::replace(&mut self.fine[n], of_piece as u32) != of_piece as u32 && known {
                    self.pieces[n / 64] |= 1 << (n % 64);
                }
            }
            let before = self.sums[part as usize].replace(new);
            self.empty += u64::from(empty);
            if before.is_some_and(|before| before != new) {
                self.ever[part as usize] = true;
                self.now += 1;
            }
        }
        if of.last {
            self.looks += 1;
            let now = Instant::now();
            self.first.get_or_insert(now);
            self.last = Some(now);
        }
    }

    fn tell(&self, of: &Wanted) {
        let place = |part: Option<usize>| part.map_or(UNKNOWN, |part| part as u64 * PART);
        note!(BytesChange {
            buffer: of.at,
            bytes: of.bytes,
            looks: self.looks,
            parts: self.ever.len() as u64,
            ever: self.ever.iter().filter(|ever| **ever).count() as u64,
            now: self.now,
            empty: self.empty,
            first: place(self.ever.iter().position(|ever| *ever)),
            last: place(self.ever.iter().rposition(|ever| *ever)),
            between: self.first.zip(self.last).map_or(0, |(first, last)| (last - first).as_nanos() as u64)
        });
    }
}

/// The thread that looks at what came.
fn looker() -> Option<&'static Sender<(usize, usize, Slice)>> {
    static TO: OnceLock<Option<Sender<(usize, usize, Slice)>>> = OnceLock::new();
    TO.get_or_init(|| {
        let (to, from) = channel::<(usize, usize, Slice)>();
        let work = move || {
            for (slot, seen, of) in from {
                // SAFETY: a mapped readback buffer the card is through with; nobody has it copied into until it is free again.
                let bytes = unsafe { std::slice::from_raw_parts(seen as *const u8, of.bytes as usize) };
                let mut known = lock(&KNOWN);
                let one = known.get_or_insert_default().entry(of.of).or_default();
                one.take(&of, bytes);
                if of.last {
                    one.tell(&of.of);
                }
                drop(known);
                FREE[slot].store(true, Release);
            }
        };
        std::thread::Builder::new().name("journal bytes".into()).spawn(work).map(|_| to).ok()
    })
    .as_ref()
}

fn slices(all: &[Wanted]) -> Vec<Slice> {
    let mut round: Vec<Slice> = all.iter().flat_map(|&of| {
        (0..of.bytes.div_ceil(SLICE)).map(move |n| Slice { of, from: of.at + n * SLICE, bytes: SLICE.min(of.bytes - n * SLICE), last: (n + 1) * SLICE >= of.bytes })
    }).collect();
    round.reverse();
    round
}

/// Memory the processor reads back from the card, and where it has it.
pub(super) fn back(device: &ID3D12Device, bytes: u64) -> Result<(ID3D12Resource, usize), String> {
    let desc = crate::render::clock::tap::room(bytes);
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
    let (mut made, mut seen) = (None::<ID3D12Resource>, std::ptr::null_mut());
    // SAFETY: plain creations; the buffer stays mapped as long as it lives.
    unsafe {
        device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut made).map_err(err("room to read back"))?;
        let made = made.ok_or("no room to read back")?;
        made.Map(0, None, Some(&mut seen)).map_err(err("what was read back"))?;
        Ok((made, seen as usize))
    }
}

/// A frame of the engine's is over.
///
/// # Safety
/// As [`Recorder::begin`].
pub(super) unsafe fn frame(rec: &mut Recorder) {
    if !wants::<BytesChange>() || super::burst::card() || super::stages::busy() {
        return;
    }
    let mut reads = lock(&READS);
    let reads = reads.get_or_insert_default();
    for (n, slot) in reads.slots.iter_mut().enumerate() {
        let Some((left, of)) = &mut slot.waits else { continue };
        *left = left.saturating_sub(1);
        if *left == 0 {
            let of = *of;
            slot.waits = None;
            if looker().is_none_or(|to| to.send((n, slot.seen, of)).is_err()) {
                FREE[n].store(true, Release);
            }
        }
    }
    if reads.round.is_empty() {
        if reads.broken || reads.began.is_some_and(|began| began.elapsed() < EVERY) {
            return;
        }
        reads.began = Some(Instant::now());
        reads.round = slices(&lock(&WANTED));
    }
    let Some(&of) = reads.round.last() else { return };
    let renderer = rec.renderer();
    let slot = match (0..reads.slots.len()).find(|&n| reads.slots[n].waits.is_none() && FREE[n].load(Acquire)) {
        Some(n) => n,
        None if reads.slots.len() == SLOTS => return,
        None => match back(&renderer.device, SLICE) {
            Ok((copy, seen)) => {
                reads.slots.push(Slot { copy, seen, waits: None });
                reads.slots.len() - 1
            }
            Err(why) => {
                super::not_available(&format!("whether unused buffers change: {why}"));
                (reads.broken, _) = (true, reads.round.clear());
                return;
            }
        },
    };
    reads.round.pop();
    // (It may have gone since it was asked for. Then nothing is known of the whole buffer in this round.)
    let there = renderer.space.backed(of.from, of.bytes) && renderer.space.room(of.from) >= of.bytes;
    let Some((from, at)) = renderer.space.place(of.from).filter(|_| there) else {
        reads.round.retain(|other| other.of != of.of);
        return;
    };
    let to = &reads.slots[slot].copy;
    // SAFETY: the caller's; both buffers live longer than the card is at them ([`FRAMES`]).
    let done = unsafe {
        rec.aside(&[], |list| {
            super::lab::alone(list);
            list.CopyBufferRegion(to, 0, from, at, of.bytes);
            super::lab::alone(list);
        })
    };
    if done {
        FREE[slot].store(false, Release);
        reads.slots[slot].waits = Some((FRAMES, of));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_byte_makes_another_sum() {
        let mut bytes = vec![0u8; PART as usize];
        let (before, empty) = sum(&bytes);
        assert!(empty);
        for at in [0, 31, 40_000, PART as usize - 1] {
            bytes[at] = 1;
            let (after, empty) = sum(&bytes);
            assert!(!empty && after != before, "{at}");
            bytes[at] = 0;
        }
        assert_eq!(sum(&bytes[..33]).1, true);
    }

    #[test]
    fn a_buffer_is_read_in_slices_and_its_changes_stay() {
        let of = Wanted { at: 1 << 30, bytes: SLICE + PART + 5, since: Instant::now() };
        let round = slices(&[of]);
        assert_eq!(round.iter().rev().map(|s| (s.from - of.at, s.bytes, s.last)).collect::<Vec<_>>(), [(0, SLICE, false), (SLICE, PART + 5, true)]);
        let (mut known, mut bytes) = (Known::default(), vec![0u8; of.bytes as usize]);
        let look = |known: &mut Known, bytes: &[u8]| {
            round.iter().rev().for_each(|s| known.take(s, &bytes[(s.from - of.at) as usize..][..s.bytes as usize]));
        };
        look(&mut known, &bytes);
        assert_eq!((known.looks, known.now, known.empty, known.ever.len()), (1, 0, 66, 66));
        bytes[SLICE as usize + 7] = 9;
        look(&mut known, &bytes);
        assert_eq!((known.looks, known.now, known.empty), (2, 1, 65));
        assert_eq!(known.places(), [SLICE]);
        look(&mut known, &bytes);
        assert_eq!((known.now, known.ever.iter().position(|e| *e)), (0, Some(64)));
    }
}
