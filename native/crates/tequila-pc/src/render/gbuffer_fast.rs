//! What a draw's own table names is asked of memory before it is looked at (`LARP_PC_GBUFFER_FAST=0`: it is not).
//!
//! In the scene's dense passes nearly every draw has other objects bound than the one before. The title only compares and stores their addresses, so at the
//! draw none of it is in the processor's caches: not the object, nor the record it points at, nor what [`Views`] keeps of a persistent view, which lies in
//! five arrays of millions of bytes and in the heap copies are made from. [`super::recorder`] came to these one after the other, with a branch on each, and
//! stood still for each: together that was more than the driver's part of such a draw.
//!
//! All the addresses are known as soon as the table is put together. So here the objects of all its lines are asked for first, then each record is taken the
//! way it always was, in the same order, and what will be read of it is asked for too. Asking reads nothing the program sees and decides nothing: a table
//! comes out the same whichever way it was made.
//!
//! After EngineHook's walk of the scene for rays (dfd0ad8, `enginehook-rt-gather`: `Memory::ask` in `mem.rs`, `ask_ahead` in `commit.rs`;
//! GPL-3.0-or-later), which asks for the lines of the records some places ahead of the one it is at.
use super::engine::{CONSTANT_RECORD, Engine, Pipe, TableLayout, VIEW_RECORD, at};
use super::views::{TITLE, Views};
use crate::title::get;

/// The kinds of a layout's lines: where the context has the objects bound to its slots, and where in an object the address of its record is.
const KINDS: [(usize, usize); 3] = [(at::SHADER, VIEW_RECORD), (at::UNORDERED, VIEW_RECORD), (at::CONSTANT, CONSTANT_RECORD)];
/// The last of them. (Nobody waits for constants to come from the files.)
const CONSTANTS: usize = 2;

pub(super) fn on() -> bool {
    super::dlss_inputs::says("LARP_PC_GBUFFER_FAST")
}

/// What lies there is read soon. Any address will do: nothing comes of one without memory behind it.
#[inline(always)]
pub(super) fn soon<T>(at: *const T) {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: a prefetch is a hint. It faults on no address and changes nothing but caches.
    unsafe {
        std::arch::x86_64::_mm_prefetch::<{ std::arch::x86_64::_MM_HINT_T0 }>(at.cast());
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = at;
}

/// Hands `put` the entry and the record of each line of a draw's own table, in the layout's order.
///
/// # Safety
/// As [`Engine::record`], for all lines of a layout of the engine's that belongs to the context's programs.
#[inline]
pub(super) unsafe fn gather(engine: &Engine, views: &Views, ctx: usize, pipe: Pipe, layout: TableLayout, mut put: impl FnMut(u32, u64)) {
    // SAFETY: the caller's: the context's slots, the layout, a variable of the engine's.
    unsafe {
        let (counts, mut lines) = layout.lines();
        for (count, (slots, field)) in counts.into_iter().zip(KINDS) {
            for line in lines.by_ref().take(count) {
                // (A line whose bytes still go to the card may get another object below: then this asked in vain.)
                soon(get::<usize>(ctx + slots + 8 * line.slot).wrapping_add(field) as *const u64);
            }
        }
        let first = get::<u64>(engine.views);
        let (counts, mut lines) = layout.lines();
        for (kind, count) in counts.into_iter().enumerate() {
            for line in lines.by_ref().take(count) {
                let record = engine.record(ctx, pipe, kind, line);
                let place = record.wrapping_sub(first) / 32;
                if place < u64::from(TITLE) {
                    views.soon(place as u32, kind != CONSTANTS);
                } else {
                    soon(record as *const u64);
                }
                put(line.entry, record);
            }
        }
    }
}
