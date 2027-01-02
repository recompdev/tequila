// SPDX-License-Identifier: GPL-3.0-or-later
//! Unpacks for DirectStorage with the processor: what the Fast-Stream Cache keeps as LZ4 (`LARP_PC_FAST_CACHE_CODEC=lz4`).
//!
//! DirectStorage reads a request's packed bytes into memory of its own, asks for them to be unpacked into more of it, and has its copy queue bring
//! that to the texture. Batches, their status and their fence are as for GDeflate, so nothing of [`super::gdeflate_loader`] differs but this. No
//! program runs on the card for it. What cannot be unpacked is a failed request, and what follows from that is the same, too.
//!
//! One thread takes the requests, a few unpack them, a piece at a time: several share a large level, and the small ones go first, so that no small
//! level waits for a large one. The memory they unpack to is the card's upload memory, which is only good to be written to in order
//! ([`lz4::Piece::unpack`]).

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{Builder, JoinHandle};
use std::time::Instant;

use windows::Win32::Foundation::{CloseHandle, E_FAIL, E_NOTIMPL, HANDLE, S_OK, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface};

use super::lz4;

/// `DSTORAGE_CUSTOM_COMPRESSION_0`.
pub(super) const CUSTOM: u8 = 0x80;
/// `IDStorageCustomDecompressionQueue1`, which the factory answers to.
pub(super) const QUEUE: GUID = GUID::from_u128(0x0d47c6c9_e61a_4706_93b4_68bfe3f4aa4a);
/// `DSTORAGE_GET_REQUEST_FLAG_SELECT_CUSTOM`: not those DirectStorage can do by itself.
const SELECT_CUSTOM: u32 = 1;
/// `DSTORAGE_CUSTOM_DECOMPRESSION_FLAG_DEST_IN_UPLOAD_HEAP`.
const WRITE_ONLY: u32 = 1;
/// Requests taken at once.
const TAKEN: usize = 32;

/// `DSTORAGE_CUSTOM_DECOMPRESSION_REQUEST`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Request {
    id: u64,
    format: u8,
    _reserved: [u8; 3],
    flags: u32,
    packed_len: u64,
    packed: *const u8,
    len: u64,
    to: *mut u8,
}
const _: () = assert!(size_of::<Request>() == 48 && std::mem::offset_of!(Request, packed) == 24);

// SAFETY: memory of DirectStorage's that is the request's alone until its result is given, on whatever thread.
unsafe impl Send for Request {}

/// `DSTORAGE_CUSTOM_DECOMPRESSION_RESULT`.
#[repr(C)]
struct Outcome {
    id: u64,
    result: HRESULT,
}

/// `IDStorageCustomDecompressionQueue1`'s functions.
#[repr(C)]
struct Methods {
    base: IUnknown_Vtbl,
    event: unsafe extern "system" fn(*mut c_void) -> HANDLE,
    _requests: usize,
    done: unsafe extern "system" fn(*mut c_void, u32, *const Outcome) -> HRESULT,
    requests: unsafe extern "system" fn(*mut c_void, u32, u32, *mut Request, *mut u32) -> HRESULT,
}

#[derive(Default)]
struct Counts {
    levels: AtomicU64,
    failed: AtomicU64,
    packed: AtomicU64,
    raw: AtomicU64,
    /// Nanoseconds of all threads, and the microseconds of the level that took longest from when it was taken to when it was done.
    busy: AtomicU64,
    longest: AtomicU64,
    write_only: AtomicU64,
}

/// A request some of whose pieces are not unpacked yet.
struct Level {
    request: Request,
    since: Instant,
    left: AtomicUsize,
    damaged: AtomicBool,
}

// SAFETY: see `Request`. No two pieces have a byte in common.
unsafe impl Sync for Level {}

/// (The piece's bytes are the request's, which are there until the last piece is done.)
type Piece = (Arc<Level>, lz4::Piece<'static>);

/// Pieces of levels of one piece, and of larger ones.
#[derive(Default)]
struct Waiting {
    small: VecDeque<Piece>,
    large: VecDeque<Piece>,
}

struct Shared {
    queue: IUnknown,
    waiting: Mutex<Waiting>,
    some: Condvar,
    stop: AtomicBool,
    counts: Counts,
}

// SAFETY: DirectStorage's queue of requests may be used from any thread.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Sync for Shared {}

/// An event of ours.
struct Event(HANDLE);
// SAFETY: a handle belongs to no thread.
unsafe impl Send for Event {}
// SAFETY: as above.
unsafe impl Sync for Event {}
impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: our handle, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The threads. They end when this goes, with everything they took done.
pub(super) struct Unpackers {
    shared: Arc<Shared>,
    end: Arc<Event>,
    taker: Option<JoinHandle<()>>,
    threads: Vec<JoinHandle<()>>,
}

/// How many unpack: 2 to 4 by the processor's threads, or `LARP_PC_FAST_CACHE_THREADS` (1 to 16).
pub(super) fn threads(logical: usize, said: Option<&str>) -> usize {
    let said = said.and_then(|v| v.trim().parse::<usize>().ok()).filter(|n| (1..=16).contains(n));
    said.unwrap_or_else(|| (logical / 4).clamp(2, 4))
}

impl Unpackers {
    /// `queue`: the factory's [`QUEUE`].
    pub(super) fn start(queue: IUnknown, threads: usize) -> Result<Unpackers, String> {
        let shared = Arc::new(Shared { queue, waiting: Mutex::default(), some: Condvar::new(), stop: AtomicBool::new(false), counts: Counts::default() });
        // SAFETY: a plain creation: stays set once it is.
        let end = unsafe { CreateEventW(None, true, false, None) }.map_err(|e| format!("an event: {e}"))?;
        let mut all = Unpackers { shared, end: Arc::new(Event(end)), taker: None, threads: Vec::new() };
        let (shared, end) = (all.shared.clone(), all.end.clone());
        let failed = |e: std::io::Error| format!("a thread that unpacks: {e}");
        for n in 0..threads {
            let shared = shared.clone();
            all.threads.push(Builder::new().name(format!("pc-unlz4-{n}")).spawn(move || shared.work()).map_err(failed)?);
        }
        all.taker = Some(Builder::new().name("pc-unlz4-take".into()).spawn(move || shared.take(&end)).map_err(failed)?);
        Ok(all)
    }

    pub(super) fn line(&self) -> String {
        let n = |c: &AtomicU64| c.load(Relaxed);
        let c = &self.shared.counts;
        let busy = n(&c.busy);
        format!(
            "; LZ4 by the processor: {} levels, {} MiB from {} MiB in {} ms of its threads ({} MB/s each), the longest {} us, {} to write-only memory, {} failed",
            n(&c.levels),
            n(&c.raw) >> 20,
            n(&c.packed) >> 20,
            busy / 1_000_000,
            n(&c.raw) * 1000 / busy.max(1),
            n(&c.longest),
            n(&c.write_only),
            n(&c.failed),
        )
    }
}

impl Drop for Unpackers {
    fn drop(&mut self) {
        // SAFETY: our event.
        let _ = unsafe { SetEvent(self.end.0) };
        // (The others go on until the one that takes them has ended: nothing it took is left.)
        if let Some(taker) = self.taker.take() {
            let _ = taker.join();
        }
        self.shared.stop();
        self.threads.drain(..).for_each(|t| drop(t.join()));
    }
}

impl Shared {
    fn methods(&self) -> &Methods {
        // SAFETY: an object of this interface, which begins with the address of its functions.
        unsafe { &**self.queue.as_raw().cast::<*const Methods>() }
    }

    fn stop(&self) {
        let _waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        self.stop.store(true, Release);
        self.some.notify_all();
    }

    fn take(&self, end: &Event) {
        // SAFETY: the object's function. The event is DirectStorage's: it is set when there are requests, and stays ours to wait for.
        let event = unsafe { (self.methods().event)(self.queue.as_raw()) };
        loop {
            // SAFETY: two live events. Where both are set the answer is the first, so what there is is taken before this ends.
            let woken = unsafe { WaitForMultipleObjects(&[event, end.0], false, INFINITE) };
            loop {
                let (mut some, mut n) = ([const { std::mem::MaybeUninit::<Request>::uninit() }; TAKEN], 0u32);
                // SAFETY: room for as many requests as are asked for, of which `n` are written.
                let some = unsafe {
                    let ok = (self.methods().requests)(self.queue.as_raw(), SELECT_CUSTOM, TAKEN as u32, some.as_mut_ptr().cast(), &mut n);
                    if ok.is_err() || n == 0 {
                        break;
                    }
                    std::slice::from_raw_parts(some.as_ptr().cast::<Request>(), (n as usize).min(TAKEN))
                };
                some.iter().for_each(|r| self.cut(*r));
            }
            if woken != WAIT_OBJECT_0 {
                return;
            }
        }
    }

    /// Puts a request's pieces where the others take them from.
    fn cut(&self, request: Request) {
        let (c, bytes) = (&self.counts, request.len as usize);
        c.levels.fetch_add(1, Relaxed);
        c.packed.fetch_add(request.packed_len, Relaxed);
        c.raw.fetch_add(request.len, Relaxed);
        c.write_only.fetch_add(u64::from(request.flags & WRITE_ONLY != 0), Relaxed);
        let pieces = if request.format != CUSTOM {
            Err(E_NOTIMPL)
        } else if request.packed.is_null() || request.to.is_null() {
            Err(E_FAIL)
        } else {
            // SAFETY: DirectStorage's memory, as long as it says, and there until the result is given: that is after the last piece.
            let packed: &'static [u8] = unsafe { std::slice::from_raw_parts(request.packed, request.packed_len as usize) };
            lz4::pieces(packed, bytes).map_err(|_| E_FAIL)
        };
        let pieces = match pieces {
            Ok(pieces) if !pieces.is_empty() => pieces,
            other => return self.tell(request.id, other.err().unwrap_or(E_FAIL)),
        };
        let level = Arc::new(Level { request, since: Instant::now(), left: pieces.len().into(), damaged: false.into() });
        let one = pieces.len() == 1;
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        if one { &mut waiting.small } else { &mut waiting.large }.extend(pieces.into_iter().map(|p| (level.clone(), p)));
        drop(waiting);
        if one { self.some.notify_one() } else { self.some.notify_all() }
    }

    fn work(&self) {
        let mut room = Vec::new();
        loop {
            let (level, piece) = {
                let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
                loop {
                    if let Some(one) = waiting.small.pop_front().or_else(|| waiting.large.pop_front()) {
                        break one;
                    }
                    if self.stop.load(Acquire) {
                        return;
                    }
                    waiting = self.some.wait(waiting).unwrap_or_else(PoisonError::into_inner);
                }
            };
            // (One that is damaged is so as a whole.)
            if !level.damaged.load(Relaxed) {
                let began = Instant::now();
                // SAFETY: the piece's own part of the memory the request names, which has as many bytes as all pieces together.
                if unsafe { piece.unpack(level.request.to.add(piece.at), &mut room) }.is_err() {
                    level.damaged.store(true, Relaxed);
                }
                self.counts.busy.fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
            }
            if level.left.fetch_sub(1, AcqRel) == 1 {
                self.counts.longest.fetch_max(level.since.elapsed().as_micros() as u64, Relaxed);
                self.tell(level.request.id, if level.damaged.load(Relaxed) { E_FAIL } else { S_OK });
            }
        }
    }

    /// Gives a request back.
    fn tell(&self, id: u64, result: HRESULT) {
        if result.is_err() {
            self.counts.failed.fetch_add(1, Relaxed);
        }
        // SAFETY: the object's function, and one result. After this the request's memory is DirectStorage's again.
        let told = unsafe { (self.methods().done)(self.queue.as_raw(), 1, &Outcome { id, result }) };
        if let Err(why) = told.ok() {
            tracing::error!("PC renderer: DirectStorage did not take what was unpacked for it: {why}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_threads_by_the_processor_or_as_many_as_are_asked_for() {
        assert_eq!([4, 8, 12, 16, 24].map(|n| threads(n, None)), [2, 2, 3, 4, 4]);
        assert_eq!([Some("1"), Some(" 6 "), Some("0"), Some("99"), Some("x")].map(|v| threads(24, v)), [1, 6, 4, 4, 4]);
    }
}
