//! The game's own interface (radar, weapon, money, hints) out of the picture while Photo Mode is open, in two ways that both go back
//! the moment it closes:
//! - the title's second picture, the interface's, is not laid over the world's ([`crate::render::screen`] asks [`hidden`]), as for
//!   the trainer's "hide interface";
//! - where the title draws its interface into the world's own picture there is no second one to leave out: the title's function that
//!   runs its list of interface draws returns at once while [`hidden`] says so. It is the function the Replay Editor leaves out for
//!   the same end (its `vodka_world.cpp`, `S_UI_EXEC_DRAW_LIST`), for build 1.0.2.1; its first sixteen bytes are compared before the
//!   detour goes in, before the title runs. While nothing is hidden the function runs as it was. The Replay Editor takes a jump of
//!   ours at that place for what it is and puts its own before it.
//!
//! Ported from Xiaohu 4.3.0 (`larpxiaohu/xiaohu-launcher`, GPL-3.0-or-later), `native/crates/xiaohu-native-pc/src/scene/hud.rs`.
//!
//! Nothing of the title's is written while the game runs: the flag is ours.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

/// `fn(filter)`: runs the title's list of interface draws. Eight pushes and the frame: whole instructions that name nothing by place.
const DRAW_LIST: usize = 0x4FC_67A0;
const DRAW_LIST_HEAD: [u8; 16] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28];

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static HIDDEN: AtomicBool = AtomicBool::new(false);
/// How often the list was left out since the start.
static LEFT_OUT: AtomicU64 = AtomicU64::new(0);

extern "C" fn draw_list(filter: usize) {
    if HIDDEN.load(Relaxed) {
        LEFT_OUT.fetch_add(1, Relaxed);
        return;
    }
    // SAFETY: the function as it was, kept by the detour before it went in.
    let original: extern "C" fn(usize) = unsafe { std::mem::transmute(ORIGINAL.load(Relaxed)) };
    original(filter);
}

/// Whether the title's function begins as known.
fn is_known(head: Option<&[u8]>) -> bool {
    head == Some(&DRAW_LIST_HEAD[..])
}

/// Takes over the title's interface draws in the image at `base` (`size` bytes), if they begin as known. Without it only the second
/// picture can be left out. Call before the title runs.
pub(super) fn install(base: usize, size: usize) -> Result<(), String> {
    // SAFETY: inside the mapped image.
    let head = (DRAW_LIST + DRAW_LIST_HEAD.len() <= size).then(|| unsafe { std::slice::from_raw_parts((base + DRAW_LIST) as *const u8, DRAW_LIST_HEAD.len()) });
    if !is_known(head) {
        return Err(format!("the interface's draws (+{DRAW_LIST:#x}) begin {head:02x?}, not {DRAW_LIST_HEAD:02x?}"));
    }
    // SAFETY: whole instructions, compared above, that name nothing by place; no title code runs yet.
    unsafe { larp_loader::detour(base + DRAW_LIST, &DRAW_LIST_HEAD, &[], draw_list as *const () as usize, &ORIGINAL) }
        .map_err(|e| format!("the interface's draws: title+{DRAW_LIST:#x}: {e}"))
}

/// The game's interface is out of the picture from now on, or in it again.
pub(super) fn hide(on: bool) {
    if HIDDEN.swap(on, Relaxed) != on {
        tracing::info!("photo mode: the game's interface is {} ({} lists left out so far)", if on { "hidden" } else { "shown again" }, LEFT_OUT.load(Relaxed));
    }
}

/// Whether the game's interface is out of the picture now.
pub(crate) fn hidden() -> bool {
    HIDDEN.load(Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interfaces_draws_are_taken_over_only_where_they_begin_as_known() {
        // Eight pushes (r15, r14, r13, r12, rsi, rdi, rbp, rbx) and `sub rsp, 28h`: room for the jump, and whole.
        assert_eq!((DRAW_LIST_HEAD.len(), &DRAW_LIST_HEAD[12..]), (16, &[0x48, 0x83, 0xEC, 0x28][..]));
        assert!(DRAW_LIST % 16 == 0 && is_known(Some(&DRAW_LIST_HEAD)));
        let mut other = DRAW_LIST_HEAD;
        other[0] = 0xFF;
        assert!(!is_known(Some(&other)) && !is_known(None) && !is_known(Some(&DRAW_LIST_HEAD[..14])));
        // An image too small for it is refused.
        assert!(install(0x1000, 0x100).is_err());
    }

    #[test]
    fn while_nothing_is_hidden_the_function_runs_as_it_was() {
        use std::sync::atomic::AtomicUsize;
        static SEEN: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn was(filter: usize) {
            SEEN.fetch_add(filter, Relaxed);
        }
        ORIGINAL.store(was as *const () as usize, Relaxed);
        draw_list(5);
        assert_eq!(SEEN.load(Relaxed), 5);
        HIDDEN.store(true, Relaxed);
        draw_list(7);
        HIDDEN.store(false, Relaxed);
        assert_eq!((SEEN.load(Relaxed), LEFT_OUT.load(Relaxed)), (5, 1));
        draw_list(2);
        assert_eq!(SEEN.load(Relaxed), 7);
    }
}
