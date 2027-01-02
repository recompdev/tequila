//! The title makes a save in steps, one in each of its updates, and hands it over when it is whole. Its own shutdown
//! waits while one is being made. The routine that puts it aside does not: it stops the thread the steps go on in,
//! and the save is lost. A player who leaves the game is told of in just that way (`system::ending`), and may do so
//! while the game saves.
//!
//! So that routine waits for the save first. It runs on a thread of its own and the title's updates go on, so the
//! save gets done meanwhile. Who asked gives the routine a second for all of it; most of that is for the save, and
//! the rest for what the title does then. Nothing waits if no save is being made. `LARP_FIX_SAVE_BEFORE_SUSPEND=0`
//! turns it off.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::edits::{Edit, How, apply, branches, keep, names};
use crate::engine::title_code::Site;

/// What Windows tells of a game put aside (`cl`) or going on: `test rdx, rdx; je; test cl, cl; je; mov rcx, rdx; jmp
/// aside`.
const TOLD: Site = Site {
    at: 0x221_7C70,
    bytes: &[0x48, 0x85, 0xD2, 0x74, 0x0C, 0x84, 0xC9, 0x74, 0x09, 0x48, 0x89, 0xD1, 0xE9, 0xFF, 0x04, 0, 0],
};
/// The question the title's shutdown waits with: `mov eax, [state]; add eax, -5; cmp eax, 2; setb al; ret`.
const SAVING: Site = Site {
    at: 0x28B_7E40,
    bytes: &[0x8B, 0x05, 0x7E, 0xF9, 0x53, 0x07, 0x83, 0xC0, 0xFB, 0x83, 0xF8, 0x02, 0x0F, 0x92, 0xC0, 0xC3],
};
/// The beginning of "has the queue of saves work?": `cmp dword [waiting], 0`.
const QUEUE: Site = Site { at: 0x57_3670, bytes: &[0x83, 0x3D, 0xF1, 0x96, 0x35, 0x07, 0x00] };

const ASIDE: usize = branches(&TOLD);
const STATE: usize = names(SAVING.at, SAVING.bytes, 2, 0);
const WAITING: usize = names(QUEUE.at, QUEUE.bytes, 2, 1);

/// How long the save may take (the end gives all of it a second), and how often to look.
const PATIENCE: Duration = Duration::from_millis(750);
const LOOK: Duration = Duration::from_millis(5);

static BASE: AtomicUsize = AtomicUsize::new(0);

/// Whether a save is being made, or one waits for its turn.
fn saving(state: u32, waiting: u32) -> bool {
    matches!(state, 5 | 6) || waiting != 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Waited {
    /// There was none.
    None,
    Done,
    /// It was not done in time.
    Late,
}

fn wait(saving: impl Fn() -> bool, patience: Duration) -> Waited {
    if !saving() {
        return Waited::None;
    }
    let began = Instant::now();
    while began.elapsed() < patience {
        std::thread::sleep(LOOK);
        if !saving() {
            return Waited::Done;
        }
    }
    Waited::Late
}

/// In place of the jump to the routine that puts the title aside.
extern "system" fn aside(context: usize) {
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: two aligned numbers of the title's, which the code compared before reads in the same way and without a
    // lock.
    let now = |at: usize| unsafe { &*((base + at) as *const AtomicU32) }.load(Ordering::Acquire);
    let began = Instant::now();
    let waited = wait(|| saving(now(STATE), now(WAITING)), PATIENCE);
    let ms = began.elapsed().as_millis() as u64;
    match waited {
        Waited::None => {}
        Waited::Done => tracing::info!(ms, "save first: the game finished its save before it was put aside"),
        Waited::Late => {
            tracing::warn!(ms, state = now(STATE), waiting = now(WAITING), "save first: still not done; the save before it stays");
        }
    }
    // SAFETY: where the jump went, with what it went there with.
    unsafe { std::mem::transmute::<usize, extern "system" fn(usize)>(base + ASIDE)(context) }
}

pub(super) fn sites() -> Vec<&'static Site> {
    vec![&TOLD, &SAVING, &QUEUE]
}

/// # Safety
/// As [`super::install`].
pub(super) unsafe fn place(base: usize) -> Result<(), String> {
    BASE.store(base, Ordering::Relaxed);
    let told = Edit { site: &TOLD, how: How::Jump(aside as *const () as usize) };
    // SAFETY: by contract; a tail jump to a function of one argument, which `aside` has too.
    unsafe { apply(base, &[keep(&SAVING), keep(&QUEUE), told]) }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;

    #[test]
    fn a_save_is_being_made_in_two_states_or_while_one_waits() {
        for state in 0..20 {
            assert_eq!(saving(state, 0), (5..7).contains(&state), "{state}");
            assert!(saving(state, 1));
        }
    }

    #[test]
    fn it_waits_only_for_a_save_and_not_for_ever() {
        let long = Duration::from_secs(60);
        assert_eq!(wait(|| false, long), Waited::None);
        let left = std::cell::Cell::new(4);
        assert_eq!(wait(|| left.replace(left.get() - 1) > 1, long), Waited::Done);
        let began = Instant::now();
        assert_eq!(wait(|| true, LOOK * 3), Waited::Late);
        assert!(began.elapsed() >= LOOK * 3);
        assert!(PATIENCE < Duration::from_secs(1), "the title needs some of the second too");
    }

    /// Tells the title at `base` that it is put aside while it saves, and that the save is done a little later: what
    /// its state was when its routine ran, and with what it was called.
    ///
    /// # Safety
    /// An image of a test's own with the fix in it, and `write` to write there.
    pub unsafe fn told_while_saving(base: usize, write: &dyn Fn(usize, &[u8])) -> (u32, usize) {
        static THEN: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
        extern "system" fn put_aside(context: usize) {
            // SAFETY: the test's image.
            let state = unsafe { ((BASE.load(Ordering::Relaxed) + STATE) as *const u32).read_volatile() };
            THEN[0].store(state as usize, Ordering::Release);
            THEN[1].store(context, Ordering::Release);
        }
        let mut go = vec![0xFF, 0x25, 0, 0, 0, 0];
        go.extend((put_aside as *const () as usize).to_le_bytes());
        write(ASIDE, &go);
        write(STATE, &6u32.to_le_bytes());
        write(WAITING, &0u32.to_le_bytes());
        // SAFETY: by contract.
        unsafe {
            let told: extern "system" fn(u8, usize) = std::mem::transmute(base + TOLD.at);
            std::thread::scope(|threads| {
                threads.spawn(|| {
                    std::thread::sleep(Duration::from_millis(60));
                    (*((base + STATE) as *const AtomicU32)).store(10, Ordering::Release);
                });
                told(1, 0x1234);
            });
        }
        (THEN[0].load(Ordering::Acquire) as u32, THEN[1].load(Ordering::Acquire))
    }

    #[test]
    fn the_title_is_put_aside_once_its_save_is_done() {
        let image = Image::new(&sites());
        // (Where its two jumps over the call lead.)
        image.write(TOLD.at + TOLD.bytes.len(), &[0xC3, 0xC3]);
        // SAFETY: the test's own image.
        unsafe {
            place(image.base).unwrap();
            assert_eq!(told_while_saving(image.base, &|at, bytes| image.write(at, bytes)), (10, 0x1234));
        }
    }
}
