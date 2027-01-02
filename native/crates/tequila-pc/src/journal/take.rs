//! What becomes of the picture without a buffer nobody was heard to use (lab, and only with `TEQUILA_JOURNAL_TAKE=1`): its memory is taken away for some frames,
//! one of them is written down whole as the sheet `c`, and it gets its memory back. While it is gone it reads as noughts, and what is written there is lost.
//!
//! This is the one thing in the journal that can break the picture, or the game. Which buffer it is stands in the file before anything is done.
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

use tequila_journal::kinds::TakenAway;
use tequila_journal::{fact, note, wants};

use crate::render::space::tap::Hole;

/// Frames until the picture has settled, and from asking for a whole frame until that is recorded.
const SETTLES: u32 = 10;
const WRITTEN: u32 = 6;

struct Taken {
    mark: u64,
    buffer: u64,
    bytes: u64,
    pieces: u64,
    holes: Vec<Hole>,
}

static NOW: Mutex<Option<Taken>> = Mutex::new(None);
/// Frames it has been away, and one more. Nought: nothing is.
static GONE: AtomicU32 = AtomicU32::new(0);

pub(super) fn busy() -> bool {
    GONE.load(Relaxed) != 0
}

/// The frames of a mark are written down. `false`: it is not asked for, or there is no such buffer.
pub(super) fn begins(mark: u64) -> bool {
    if busy() || !wants::<TakenAway>() || std::env::var("TEQUILA_JOURNAL_TAKE").as_deref().map(str::trim) != Ok("1") {
        return false;
    }
    let Some((of, _)) = super::bytes::largest(false) else {
        super::not_available("the picture without an unused buffer: there is none that was looked at twice and did not change");
        return false;
    };
    let Some(renderer) = crate::render::figures::renderer() else { return false };
    fact("taken away", &format!("the buffer at {:#x}, {} bytes, after mark {mark}", of.at, of.bytes));
    let (pieces, holes) = renderer.space.takes(of.at, of.bytes);
    if holes.is_empty() {
        super::not_available(&format!("the picture without the buffer at {:#x}: it has no memory of its own", of.at));
        return false;
    }
    *NOW.lock().unwrap_or_else(PoisonError::into_inner) = Some(Taken { mark, buffer: of.at, bytes: of.bytes, pieces, holes });
    GONE.store(1, Relaxed);
    true
}

/// A frame of the engine's is over.
pub(super) fn frame() {
    if !busy() {
        return;
    }
    let frames = GONE.fetch_add(1, Relaxed);
    let mut now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
    if frames == SETTLES {
        if let Some(of) = now.as_ref() {
            super::mark::without(of.mark);
        }
    } else if frames >= SETTLES + WRITTEN {
        if let (Some(of), Some(renderer)) = (now.take(), crate::render::figures::renderer()) {
            let back = renderer.space.gives_back(&of.holes);
            note!(TakenAway { mark: of.mark, buffer: of.buffer, bytes: of.bytes, pieces: of.pieces, frames: frames.into(), back });
        }
        GONE.store(0, Relaxed);
    }
}

/// The journal has ended: what is away comes back.
pub(super) fn nobody_asks() {
    if busy() {
        GONE.store(0, Relaxed);
        if let (Some(of), Some(renderer)) = (NOW.lock().unwrap_or_else(PoisonError::into_inner).take(), crate::render::figures::renderer()) {
            renderer.space.gives_back(&of.holes);
        }
    }
}
