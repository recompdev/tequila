//! The walk through an animated object's tree of motion nodes (`+0x110ED0`), with the same result and with what it reads next already on its way.
//! `LARP_ANIM_WALK=0` leaves it as the game has it.
//!
//! In a city flight (1080p, i9-12900K) no other function of the game had as much time of its own in the update tick: 0.127 ms, 39 % of it at one
//! load that misses the caches, the first look at the next node. A tree's nodes are blocks of their own on a heap (0xC0 to 0xF8 bytes, and 0x28
//! bytes more behind +0x28). A node names its first child (+0x18) and its next brother (+0x1C) by 31 bits of offset and one bit for which of two heaps.
//!
//! Lines of the cache are asked for in two ways:
//! - [`walk`] asks around each node as it gets there: for the node's block, its first listener, its first child, its next brother, and the other child
//!   that a node of kind 0x11 has. So they are on their way while the node itself is begun.
//! - [`trail`] keeps the order of a tree's last walk, as where a node lies is else only known when the one before it has arrived. It is asked for eight
//!   steps ahead.
//!
//! The short functions the walk calls for every node (begin, list the inputs, blend, close) are part of the loop as far as they only fill in
//! fields, and are called as before where they do more. Each virtual function of a node and each listener stays a call of the game's, in the same
//! order and with the same arguments. A walk that was paused goes on in the game's own function.
//!
//! Which lines are asked for around a node is from EngineHook (GPL-3.0-or-later, `anim_walk`). The walk and the kept order are Tequila's own.
//!
//! The tests run it beside the game's own code, on made-up trees, and compare all that both leave behind and call; `how_long_it_takes` measures them.
use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::title_code;

mod trail;
mod walk;

#[cfg(test)]
mod tests;

const SWITCH: &str = "LARP_ANIM_WALK";

/// Where the program is mapped.
static BASE: AtomicUsize = AtomicUsize::new(0);
/// The game's own walk. It goes on with those that were paused.
static OWN_WALK: AtomicUsize = AtomicUsize::new(0);

/// `push r15; push r14; push r13`, the beginning of the walk.
const ENTRY: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55];

/// Call before the game runs.
pub(super) fn install(base: usize) {
    title_code::guard(SWITCH, "motion trees walked with the next nodes asked for", "they are walked as before", || place(base));
}

fn place(base: usize) -> Result<(), String> {
    same_code(base, &walk::CODE, walk::HASH)?;
    BASE.store(base, Ordering::Release);
    // SAFETY: the function was just compared, nothing of the program runs yet, and `tree_walk` has its signature.
    unsafe { larp_loader::detour(base + walk::WALK, &ENTRY, &[], tree_walk as *const () as usize, &OWN_WALK) }.map_err(|e| e.to_string())
}

/// Compares everything that a function of ours stands in for: `code` has the offsets and lengths, `hash` is the BLAKE3 of all of it in a row.
pub(super) fn same_code(base: usize, code: &[(usize, usize)], hash: &str) -> Result<(), String> {
    let mut all = blake3::Hasher::new();
    for &(at, len) in code {
        let mut bytes = vec![0; len];
        if !super::image::read(base + at, &mut bytes) {
            return Err(format!("+{at:#x} cannot be read"));
        }
        all.update(&bytes);
    }
    if all.finalize().to_hex().as_str() == hash { Ok(()) } else { Err(format!("+{:#x} or what it calls is not the code this was written for", code[0].0)) }
}

/// In place of `+0x110ED0`: `(iterator, where the walk is, whether it reached everything)`. Nought: done; 1 or 2: paused by a node.
extern "win64" fn tree_walk(iterator: usize, state: usize, whole: usize) -> u32 {
    // SAFETY: the game's own arguments. A state other than nought is a walk to go on with, which its own function does.
    unsafe {
        if get::<u32>(state + 4) != 0 {
            let own: extern "win64" fn(usize, usize, usize) -> u32 = std::mem::transmute(OWN_WALK.load(Ordering::Acquire));
            return own(iterator, state, whole);
        }
        walk::walk(BASE.load(Ordering::Relaxed), iterator, state, whole)
    }
}

/// # Safety
/// `at` can be read.
#[inline(always)]
unsafe fn get<T: Copy>(at: usize) -> T {
    // SAFETY: by contract.
    unsafe { (at as *const T).read_unaligned() }
}

/// # Safety
/// `at` can be written.
#[inline(always)]
unsafe fn put<T>(at: usize, value: T) {
    // SAFETY: by contract.
    unsafe { (at as *mut T).write_unaligned(value) }
}

/// Any address will do: a prefetch does not fault.
#[inline(always)]
fn ask_for(at: usize) {
    // SAFETY: a hint.
    unsafe { _mm_prefetch::<_MM_HINT_T0>(at as *const i8) }
}
