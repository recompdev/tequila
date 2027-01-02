//! Whether a cutscene plays, asked while the world loads.
//!
//! The title's own function for that (+0x1d7b380) looks up the script that runs and reads through what it finds. While the world loads there is none, and
//! the game ended there, at +0x1d7b3b0. Our trainer looks first; mods ask the title too (one did 32 seconds after the start). Without a script
//! no cutscene plays that anybody could mean, so the answer is no; whoever asks in the title goes on without the cutscene's states then.
//!
//! Adapted from Darner (trustno1-coder, GPL-3.0-or-later), commit 602a3fa7. `LARP_CUTSCENE_QUESTION=0`: as the title has it.
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

const ASKED: usize = 0x01d7_b380;
/// How it begins: what it saves, and its room on the stack.
const ENTRY: [u8; 12] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x68];
/// The number of the script that runs.
const NUMBER: usize = 0x04f6_1f00;
const NUMBER_ENTRY: [u8; 12] = [0x65, 0x48, 0x8B, 0x04, 0x25, 0x58, 0, 0, 0, 0x48, 0x8B, 0x00];
/// What the title keeps of a number.
const OF: usize = 0x04f6_1f30;
const OF_ENTRY: [u8; 15] = [0x56, 0x48, 0x83, 0xEC, 0x20, 0x85, 0xC9, 0x75, 0x08, 0x31, 0xC0, 0x48, 0x83, 0xC4, 0x20];
/// Where the function finds a cutscene without the two, if there is one.
const THERE: usize = 0x0a9e_cae0;
/// What follows `ENTRY`: it looks there, and says yes if there is one.
const LOOKS: [u8; 10] = [0x48, 0x83, 0x3D, 0x4C, 0x17, 0xC7, 0x08, 0, 0xB0, 0x01]; // cmp qword ptr [THERE], 0; mov al, 1

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static BASE: AtomicUsize = AtomicUsize::new(0);
static SAFE: AtomicBool = AtomicBool::new(false);

/// Where the title has a cutscene's states, once the function begins with our jump and no longer says so itself (the trainer reads it there).
pub(crate) fn states_at() -> Option<usize> {
    SAFE.load(Relaxed).then_some(THERE)
}

/// Whether the function finds what it reads through.
fn can_answer(there: bool, script: impl FnOnce() -> usize) -> bool {
    there || script() != 0
}

extern "system" fn asked() -> u8 {
    let base = BASE.load(Relaxed);
    // SAFETY: the title's functions and its pointer, compared as this went in; the thread is the one it asks them on itself.
    unsafe {
        let there = ((base + THERE) as *const usize).read_volatile() != 0;
        let script = || {
            let number: extern "system" fn(*mut u32) = std::mem::transmute(base + NUMBER);
            let of: extern "system" fn(u32) -> usize = std::mem::transmute(base + OF);
            let mut script = 0;
            number(&mut script);
            of(script)
        };
        if !can_answer(there, script) {
            static TOLD: AtomicBool = AtomicBool::new(false);
            if !TOLD.swap(true, Relaxed) {
                tracing::info!("the engine: somebody asked for a cutscene before the world was there; the answer was no");
            }
            return 0;
        }
        let original: extern "system" fn() -> u8 = std::mem::transmute(ORIGINAL.load(Relaxed));
        original()
    }
}

/// Where something, a mod perhaps, has changed one of the places before us, it stays as it is.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    if !super::enabled("LARP_CUTSCENE_QUESTION") {
        return;
    }
    // SAFETY: by contract these are code of the program.
    let is = |at: usize, bytes: &[u8]| unsafe { std::slice::from_raw_parts((base + at) as *const u8, bytes.len()) } == bytes;
    if !is(NUMBER, &NUMBER_ENTRY) || !is(OF, &OF_ENTRY) || !is(ASKED + ENTRY.len(), &LOOKS) {
        tracing::warn!("the engine: the cutscene question: something has changed what it asks; it stays as it is");
        return;
    }
    BASE.store(base, Relaxed);
    // SAFETY: by contract; the bytes are whole instructions, and are compared.
    match unsafe { larp_loader::detour(base + ASKED, &ENTRY, &[], asked as extern "system" fn() -> u8 as usize, &ORIGINAL) } {
        Ok(()) => SAFE.store(true, Relaxed),
        Err(e) => tracing::warn!("the engine: the cutscene question at +{ASKED:#x} stays as it is: {e}"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_is_asked_only_where_there_is_something_to_read() {
        assert!(!super::can_answer(false, || 0));
        assert!(super::can_answer(false, || 0x1000));
        // With a cutscene there the title does not look for the script either.
        assert!(super::can_answer(true, || unreachable!()));
    }
}
