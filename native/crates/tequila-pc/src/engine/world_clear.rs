//! The world is cleared after the people of a frame are placed in it, not meanwhile (`LARP_WORLD_CLEAR`).
//!
//! The title makes the steps of a frame's simulation into a graph once: each step names those it waits for. One places people in the world, one
//! clears the world where a teleport or a script asked for that, and two later ones wait for both. But neither of the two waits for the other, so
//! they run at once on two threads. The clearing then gives back entries of a pool that the other is filling, and meets some that are half made.
//! `LARP_FIX_HALF_PLACED` ([`super::stability_fixes`]) keeps it from the half-made ones; this keeps the two apart.
//!
//! The clearing now waits for the placing: the graph gets that one line more as it is made, by the title's own function. It goes where the title,
//! with the clearing's step just made and on top of its stack, asks for the step on top; the placing's step lies in the frame of the function that
//! makes the graph.
//!
//! On by default: both steps run in every frame as they did, in the order the later ones take them to have. `LARP_WORLD_CLEAR=0` leaves the title's
//! graph.
//!
//! From Mandy (`apps/leonida/src/world_clear.rs`, OreoFR, commit 55f211f, GPL-3.0-or-later), after PengVIn (`crates/pengvin-game/src/world_clear_sync.rs`,
//! joshdude, GPL-3.0-or-later).
use super::title_code::{self, Site};

const SWITCH: &str = "LARP_WORLD_CLEAR";

/// `mov [rsp+50h],r12; call waits_for`: the placing's step is kept in the frame, at [`KEPT`].
const PLACING: Site = Site { at: 0x2E1_DB5F, bytes: &[0x4C, 0x89, 0x64, 0x24, 0x50, 0xE8, 0x67, 0x54, 0xAE, 0xFE] };
const KEPT: u32 = 0x50;
/// The clearing's step is made, and the step on top is asked for ([`ASKS`]).
const CLEARING: Site = Site {
    at: 0x2E1_DCFB,
    bytes: &[
        0x48, 0x8D, 0x05, 0x7E, 0x21, 0x00, 0x00, 0xBA, 0x33, 0xAB, 0x70, 0xC4, 0x45, 0x31, 0xC0, 0x4C, 0x89, 0x35, 0x07, 0x89, 0xE1, 0x04, 0x4C, 0x89, 0x29,
        0x48, 0x89, 0x41, 0x08, 0x48, 0x8D, 0x05, 0x61, 0x66, 0x1E, 0xFD, 0x48, 0x89, 0x41, 0x10, 0x48, 0x8D, 0x05, 0x56, 0x66, 0x1E, 0xFD, 0x48, 0x89, 0x41,
        0x18, 0xE8, 0x5D, 0x88, 0xE6, 0xFE, 0x48, 0x89, 0x44, 0x24, 0x30, 0xE8, 0xB3, 0xE4, 0x4C, 0xFE, 0x4C, 0x8B, 0xB0,
    ],
};
const ASKS: usize = 0x2E1_DD38;
const ASKS_IS: [u8; 5] = [0xE8, 0xB3, 0xE4, 0x4C, 0xFE];
/// `(step, how)`: the step on top waits for `step`.
const WAITS_FOR: Site = Site { at: 0x190_2FD0, bytes: &[0x56, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x85, 0xC9, 0x74, 0x28, 0x89, 0xD3, 0x48, 0x89, 0xCE] };
/// `() -> step`: the step on top.
const CURRENT: Site = Site { at: 0x12E_C1F0, bytes: &[0x48, 0x83, 0xEC, 0x28, 0xE8, 0x17, 0x00, 0x00, 0x00, 0x8B, 0x48, 0x3C, 0x48, 0x8B, 0x40, 0x40] };

const SITES: [&Site; 4] = [&PLACING, &CLEARING, &WAITS_FOR, &CURRENT];

/// Bytes between the frame of the function that makes the graph and the stub's: its return address, and room for a call.
const DEEPER: u32 = 8 + 0x28;

/// What stands for the call of `current`, "the step on top": `waits_for(the step at [frame + KEPT], 1)` for that step first. (46 bytes, of the 48
/// `call_stub` has room for.)
fn stub(waits_for: usize, current: usize) -> Vec<u8> {
    let mut code = vec![0x48, 0x83, 0xEC, 0x28]; // sub rsp, 28h
    code.extend([0x48, 0x8B, 0x8C, 0x24]); // mov rcx, [rsp + KEPT + DEEPER]
    code.extend((KEPT + DEEPER).to_le_bytes());
    code.extend([0xBA, 1, 0, 0, 0]); // mov edx, 1
    for of in [waits_for, current] {
        code.extend([0x48, 0xB8]); // mov rax, of
        code.extend((of as u64).to_le_bytes());
        code.extend([0xFF, 0xD0]); // call rax
    }
    code.extend([0x48, 0x83, 0xC4, 0x28, 0xC3]); // add rsp, 28h; ret (the answer is that of the last call)
    code
}

/// # Safety
/// `base` is where the program of this build is mapped, and nothing of it runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: a direct call, compared first; what stands for it does the same after a call of the title's that the same function makes in the same way
    // elsewhere; both leave the registers a call must leave.
    unsafe {
        title_code::compare(base, &SITES)?;
        larp_loader::call_stub(base + ASKS, &ASKS_IS, &stub(base + WAITS_FOR.at, base + CURRENT.at)).map_err(|e| e.to_string())
    }
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    let without = "the two can run at once, as in the game";
    // SAFETY: by contract.
    title_code::guard(SWITCH, "the world cleared after people are placed in it", without, || unsafe { place(base) });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;

    #[test]
    fn the_places_name_each_other() {
        let to = |at: usize, code: &[u8]| (at + 5).wrapping_add_signed(i32::from_le_bytes(code[1..5].try_into().unwrap()) as isize);
        assert_eq!(to(ASKS, &ASKS_IS), CURRENT.at);
        assert_eq!(CLEARING.bytes[ASKS - CLEARING.at..][..5], ASKS_IS);
        assert_eq!(to(PLACING.at + 5, &PLACING.bytes[5..]), WAITS_FOR.at);
        assert_eq!(PLACING.bytes[4], KEPT as u8);
        assert_eq!(stub(0, 0).len(), 46);
    }

    #[test]
    fn other_code_changes_nothing() {
        Image::new(&SITES).refuses_other_code(&SITES, place);
    }

    /// The call as it is after the change, made as the title makes it: the step kept in the caller's frame is named first, then the step on top is
    /// asked for.
    #[test]
    fn the_kept_step_is_waited_for_and_the_answer_is_the_step_on_top() {
        use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
        static NAMED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
        extern "system" fn waits_for(step: u64, how: u32) {
            NAMED[0].store(step, Relaxed);
            NAMED[1].store(u64::from(how), Relaxed);
        }
        extern "system" fn current() -> u64 {
            assert_eq!(NAMED[0].load(Relaxed), 0x1234, "asked for behind it");
            0x5678
        }
        let image = Image::new(&SITES);
        // SAFETY: the test's own image.
        unsafe { place(image.base) }.unwrap();
        // The two functions jump to the test's, and behind the call the image returns.
        for (site, ours) in [(&WAITS_FOR, waits_for as *const () as usize), (&CURRENT, current as *const () as usize)] {
            image.write(site.at, &[&[0xFF, 0x25, 0, 0, 0, 0][..], &ours.to_le_bytes()].concat());
        }
        // sub rsp, 88h; mov qword [rsp+50h], 1234h; jmp to the call .. add rsp, 88h; ret
        let mut code = vec![0x48, 0x81, 0xEC, 0x88, 0, 0, 0, 0x48, 0xC7, 0x44, 0x24, 0x50, 0x34, 0x12, 0, 0, 0xE9];
        let from = ASKS - 0x100;
        code.extend(((ASKS - (from + code.len() + 4)) as i32).to_le_bytes());
        image.write(from, &code);
        image.write(ASKS + 5, &[0x48, 0x81, 0xC4, 0x88, 0, 0, 0, 0xC3]);
        // SAFETY: the code above, which takes nothing and answers what the call did.
        let answer = unsafe { std::mem::transmute::<usize, extern "system" fn() -> u64>(image.base + from)() };
        assert_eq!((answer, NAMED[1].load(Relaxed)), (0x5678, 1));
    }

    /// In the program the placing's step is put in the frame, and nothing changes that place or the stack until the clearing's is made and asked for.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_placings_step_is_still_in_the_frame() {
        use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};
        let base = crate::engine::program_tests::lay_out().base;
        // SAFETY: the program laid out in the test's memory, which nothing writes.
        let code = unsafe { std::slice::from_raw_parts((base + PLACING.at) as *const u8, ASKS - PLACING.at) };
        let between: Vec<Instruction> = Decoder::with_ip(64, code, PLACING.at as u64, DecoderOptions::NONE).iter().collect();
        let in_frame =
            |i: &Instruction| i.op0_kind() == OpKind::Memory && i.memory_base() == Register::RSP && i.memory_displacement64() == u64::from(KEPT);
        assert_eq!(between[0].mnemonic(), Mnemonic::Mov);
        assert!(in_frame(&between[0]));
        for i in &between[1..] {
            assert!(!(in_frame(i) && i.mnemonic() != Mnemonic::Cmp), "+{:#x} writes there", i.ip());
            assert!(!(i.op_count() > 0 && i.op0_kind() == OpKind::Register && i.op0_register() == Register::RSP), "+{:#x} moves the stack", i.ip());
            assert!(!matches!(i.mnemonic(), Mnemonic::Push | Mnemonic::Pop | Mnemonic::Ret | Mnemonic::INVALID), "+{:#x}", i.ip());
        }
        assert_eq!(between.last().expect("some").next_ip(), ASKS as u64);
    }
}
