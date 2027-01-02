//! What follows a mark, one after the other, and that it is over: the burst ([`super::burst`]), and in the lab each draw alone ([`super::lab`]), one buffer
//! before and after each draw ([`super::watch`]), whole frames written down ([`super::mark::sheets`]), and a buffer without its memory ([`super::take`]).
//! Then the screen says so, for until then whoever pressed the key stands still.
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use tequila_journal::note;

const NOTHING: u8 = 0;
const BURST: u8 = 1;
const ALONE: u8 = 2;
const WATCH: u8 = 3;
const REST: u8 = 4;
const LISTS: u8 = 5;
const TAKEN: u8 = 6;
const LAST: u8 = 7;

/// Frames between what was timed and the frames that are written down whole.
const RESTS: u32 = 20;

static STAGE: AtomicU8 = AtomicU8::new(NOTHING);
static MARK: AtomicU64 = AtomicU64::new(0);
static LEFT: AtomicU32 = AtomicU32::new(0);
static PRESSED: Mutex<Option<Instant>> = Mutex::new(None);

/// Something still follows a mark.
#[inline]
pub(super) fn busy() -> bool {
    STAGE.load(Relaxed) != NOTHING
}

/// A burst was asked for.
pub(super) fn begins(mark: u64) {
    MARK.store(mark, Relaxed);
    *PRESSED.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
    STAGE.store(BURST, Relaxed);
}

/// The burst is over.
pub(super) fn burst_over(mark: u64) {
    STAGE.store(if super::lab::follows(mark) { ALONE } else { LAST }, Relaxed);
}

/// A frame of the engine's is over.
pub(super) fn frame() {
    let mark = MARK.load(Relaxed);
    let next = match STAGE.load(Relaxed) {
        ALONE if !super::lab::busy() => {
            if super::watch::begins(mark) {
                WATCH
            } else {
                rests()
            }
        }
        WATCH if !super::watch::busy() => rests(),
        REST if LEFT.fetch_sub(1, Relaxed) <= 1 => {
            super::mark::sheets(mark);
            LISTS
        }
        LISTS if !super::mark::sheets_open() => {
            if super::take::begins(mark) {
                TAKEN
            } else {
                LAST
            }
        }
        TAKEN if !super::take::busy() && !super::mark::sheets_open() => LAST,
        LAST if !super::kept::writing() => {
            let lasted = PRESSED.lock().unwrap_or_else(PoisonError::into_inner).take().map_or(0, |at| at.elapsed().as_nanos() as u64);
            note!(MarkDone { mark, lasted });
            crate::panels::brief(&format!("Mark {mark}: done"));
            NOTHING
        }
        _ => return,
    };
    STAGE.store(next, Relaxed);
}

fn rests() -> u8 {
    LEFT.store(RESTS, Relaxed);
    REST
}

/// The journal has ended.
pub(super) fn nobody_asks() {
    STAGE.store(NOTHING, Relaxed);
}
