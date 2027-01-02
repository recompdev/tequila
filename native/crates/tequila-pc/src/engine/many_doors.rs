//! The doors in sight, however many (`LARP_MANY_DOORS`).
//!
//! For each picture the title goes through the doors and windows it sees, takes up to 350 of them, and counts those it went through in a byte: with
//! more than 255 in sight the count is back at 0 before it reaches the last. Unless 350 are taken first, which the same ones over and over can
//! also bring about, the loop has no end and the picture stands still for good. It counts in the whole register now.
//!
//! On by default: with 255 or fewer nothing is another. `LARP_MANY_DOORS=0` leaves the title's code.
//!
//! From Mandy (`apps/leonida/src/many_doors.rs`, OreoFR, commit 0632053, GPL-3.0-or-later), which names Coroq 1.6.0 as where it was found.
use super::title_code::{self, Site};

const SWITCH: &str = "LARP_MANY_DOORS";

/// What it goes by, left as it is: how many there are, the count at nought (all of its register), and where it is kept meanwhile (all of it).
const KNOWN: [Site; 3] = [
    Site { at: 0x4D_B3BC, bytes: &[0x44, 0x8B, 0x25, 0xF5, 0x74, 0x05, 0x07] },
    Site { at: 0x4D_B448, bytes: &[0x45, 0x31, 0xF6] },
    Site { at: 0x4D_B549, bytes: &[0x44, 0x89, 0x74, 0x24, 0x58] },
];
/// Where the byte of the count is read.
const PLACES: [Site; 2] = [
    // movzx eax, r14b
    Site { at: 0x4D_B4E2, bytes: &[0x41, 0x0F, 0xB6, 0xC6] },
    // inc r14b; movzx eax, r14b
    Site { at: 0x4D_BD4E, bytes: &[0x41, 0xFE, 0xC6, 0x41, 0x0F, 0xB6, 0xC6] },
];
/// What stands there now: the count, whole.
const NEW: [&[u8]; 2] = [
    // mov eax, r14d; nop
    &[0x44, 0x89, 0xF0, 0x90],
    // inc r14d; mov eax, r14d; nop
    &[0x41, 0xFF, 0xC6, 0x44, 0x89, 0xF0, 0x90],
];
/// What goes on from them: `cmp rsi, 350; je out` before the first, `cmp [rsp+0xAC], eax; jg again` behind the second.
const AROUND: [Site; 2] = [
    Site { at: 0x4D_B4D5, bytes: &[0x48, 0x81, 0xFE, 0x5E, 0x01, 0x00, 0x00, 0x0F, 0x84, 0x89, 0x09, 0x00, 0x00] },
    Site { at: 0x4D_BD55, bytes: &[0x39, 0x84, 0x24, 0xAC, 0x00, 0x00, 0x00, 0x0F, 0x8F, 0x6C, 0xF7, 0xFF, 0xFF] },
];

fn sites() -> Vec<&'static Site> {
    KNOWN.iter().chain(&PLACES).chain(&AROUND).collect()
}

/// # Safety
/// `base` is where the program of this build is mapped, and nothing of it runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: by contract.
    unsafe { title_code::compare(base, &sites()) }?;
    // (The first alone changes nothing the title does: where the second is refused, all is as it was.)
    for (site, new) in PLACES.iter().zip(NEW) {
        // SAFETY: whole instructions of the same length, compared above; the register's upper part is nought where the count begins, and nothing
        // else in the loop writes it.
        unsafe { larp_loader::patch(base + site.at, site.bytes, new) }.map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    // SAFETY: by contract.
    title_code::guard(SWITCH, "more than 255 doors in sight", "with so many the picture can stand still for good", || unsafe { place(base) });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;
    use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};

    #[test]
    fn other_code_changes_nothing() {
        Image::new(&sites()).refuses_other_code(&sites(), place);
    }

    /// The most steps a loop of the test may take.
    const MOST: u32 = 5_000;

    /// The loop as the title has it, with a door's own work made short: `(how many, which are taken, how often each was met, steps left) -> taken`.
    fn title() -> Image {
        let image = Image::new(&sites());
        let jump = |from: usize, to: usize| {
            let mut code = vec![0xE9];
            code.extend(((to as i64 - (from + 5) as i64) as i32).to_le_bytes());
            code
        };
        // push rsi; push rdi; push r14; sub rsp, 0B0h; mov [rsp+0ACh], ecx; mov rdi, rdx; xor esi, esi; jmp to where the count is nought
        let mut code = vec![0x56, 0x57, 0x41, 0x56, 0x48, 0x81, 0xEC, 0xB0, 0, 0, 0, 0x89, 0x8C, 0x24, 0xAC, 0, 0, 0, 0x48, 0x89, 0xD7, 0x31, 0xF6];
        code.extend(jump(0x4D_B220 + code.len(), 0x4D_B448));
        image.write(0x4D_B220, &code);
        image.write(0x4D_B44B, &jump(0x4D_B44B, 0x4D_B4CE));
        // (the title reads the number taken again here) nop
        image.write(0x4D_B4CE, &[0x0F, 0x1F, 0x80, 0, 0, 0, 0]);
        // inc word [r8+rax*2]; movzx ecx, byte [rdi+rax]; add rsi, rcx; dec r9d; jz out; jmp to the count
        let mut code = vec![0x66, 0x41, 0xFF, 0x04, 0x40, 0x0F, 0xB6, 0x0C, 0x07, 0x48, 0x01, 0xCE, 0x41, 0xFF, 0xC9, 0x0F, 0x84];
        code.extend(((0x4D_BE6B - (0x4D_B4E6 + code.len() as i64 + 4)) as i32).to_le_bytes());
        code.extend(jump(0x4D_B4E6 + code.len(), 0x4D_BD4E));
        image.write(0x4D_B4E6, &code);
        image.write(0x4D_BD62, &jump(0x4D_BD62, 0x4D_BE6B));
        // mov eax, esi; add rsp, 0B0h; pop r14; pop rdi; pop rsi; ret
        image.write(0x4D_BE6B, &[0x89, 0xF0, 0x48, 0x81, 0xC4, 0xB0, 0, 0, 0, 0x41, 0x5E, 0x5F, 0x5E, 0xC3]);
        image
    }

    /// Goes through `doors`, of which every `nth` is taken: how many were, and how often each door was met.
    fn go(image: &Image, doors: usize, nth: usize) -> (u32, Vec<u16>) {
        let takes: Vec<u8> = (0..doors.max(256)).map(|n| u8::from(n % nth == 0)).collect();
        let mut met = vec![0u16; doors.max(256)];
        // SAFETY: the code above, with the signature it is written for; both lists are as long as a count can get.
        let taken = unsafe {
            let run: extern "system" fn(u32, *const u8, *mut u16, u32) -> u32 = std::mem::transmute(image.base + 0x4D_B220);
            run(doors as u32, takes.as_ptr(), met.as_mut_ptr(), MOST)
        };
        (taken, met)
    }

    #[test]
    fn each_door_is_met_once_however_many_there_are() {
        let image = title();
        // The title's own: right up to 255, and without an end from there on.
        assert_eq!(go(&image, 255, 3), (85, [vec![1; 255], vec![0]].concat()));
        for doors in [256, 350] {
            let (_, met) = go(&image, doors, 100);
            assert_eq!(met.iter().map(|&n| u32::from(n)).sum::<u32>(), MOST, "{doors}: it goes on");
            assert!(met[256..].iter().all(|&n| n == 0));
        }
        // SAFETY: the test's own image, which nothing runs now.
        unsafe { place(image.base) }.unwrap();
        for doors in [1, 255, 256, 350, 700] {
            let (taken, met) = go(&image, doors, 3);
            assert_eq!(taken as usize, doors.div_ceil(3));
            assert!(met[..doors].iter().all(|&n| n == 1) && met[doors..].iter().all(|&n| n == 0), "{doors}");
        }
        // The other way out is as it was: no more than 350 are taken.
        let (taken, met) = go(&image, 700, 1);
        assert_eq!((taken, met.iter().filter(|&&n| n == 1).count()), (350, 350));
    }

    /// In the program itself nothing else counts in the byte, and the register is whole again wherever it was another's.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_count_is_a_byte_in_the_title_and_whole_here() {
        const FUNCTION: std::ops::Range<usize> = 0x4D_B220..0x4D_C2DB;
        let base = crate::engine::program_tests::lay_out().base;
        // SAFETY: the program laid out in the test's memory, which nothing writes while this reads.
        let bytes = || unsafe { std::slice::from_raw_parts((base + FUNCTION.start) as *const u8, FUNCTION.len()) }.to_vec();
        let decoded = |code: &[u8]| Decoder::with_ip(64, code, FUNCTION.start as u64, DecoderOptions::NONE).iter().collect::<Vec<Instruction>>();
        let of_a_byte = |code: &[Instruction]| -> Vec<u64> {
            let byte = |i: &Instruction| (0..i.op_count()).any(|o| i.op_kind(o) == OpKind::Register && i.op_register(o) == Register::R14L);
            code.iter().filter(|i| byte(i)).map(|i| i.ip()).collect()
        };
        let before = decoded(&bytes());
        let (count, lent): (Vec<_>, Vec<_>) = of_a_byte(&before).into_iter().partition(|&ip| ip < 0x4D_BD55);
        assert_eq!(count, [0x4D_B4E2, 0x4D_BD4E, 0x4D_BD51]);
        let kept = |i: &Instruction, o: u32| i.op_kind(o) == OpKind::Memory && i.memory_base() == Register::RSP && i.memory_displacement64() == 0x58;
        let moves = |to: u32| before.iter().filter(move |i| i.mnemonic() == Mnemonic::Mov && kept(i, to)).collect::<Vec<_>>();
        assert_eq!(moves(0).iter().map(|i| (i.ip(), i.op1_register())).collect::<Vec<_>>(), [(0x4D_B549, Register::R14D)]);
        let back = moves(1);
        assert!(back.len() == 3 && back.iter().all(|i| i.op0_register() == Register::R14D));
        assert!(lent.iter().all(|&ip| back.iter().any(|i| i.ip() > ip)), "{lent:x?}");
        // SAFETY: as above; nothing of it runs.
        unsafe { place(base) }.unwrap();
        let after = decoded(&bytes());
        assert_eq!(of_a_byte(&after), lent);
        let behind = |code: &[Instruction]| code.iter().filter(|i| i.ip() >= 0x4D_BD55).copied().collect::<Vec<_>>();
        assert_eq!(behind(&before), behind(&after));
    }
}
