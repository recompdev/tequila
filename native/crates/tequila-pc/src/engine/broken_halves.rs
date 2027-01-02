//! A bone that is not there is not read (`LARP_BROKEN_HALVES`, `LARP_MISSING_BONES`).
//!
//! A skeleton is made of up to 48 pieces, each with some of the bones, and is put together anew when its object breaks, often of fewer pieces. The
//! pieces left out are given back, but their addresses stay in the skeleton, and the engine's question for a bone by its number (+0x4DA1090) looks
//! neither at how many pieces nor at how many bones there are: a number from before walks on into a piece that is gone, and the game ends reading
//! at +0x4DA10D5. Most callers compare the number first. Those here do not.
//!
//! `LARP_BROKEN_HALVES`, the paths players' games ended on:
//! - What was fixed to an object that breaks in two goes over to its other half: the engine asks the first half for the name of the bone, and the
//!   other half for the bone of that name. A number without a bone gets the name the engine itself takes for a thing that is fixed to none; a half
//!   without a skeleton has no bone of any name. Where one of the halves is gone altogether, the handler of crashes goes on to the next thing
//!   (`larp_loader::enable_title_faults`, "halves").
//! - What moves one part of an object (a door, a wheel) is not made if the skeleton has no such bone any more, as for a part the object's kind does
//!   not have.
//!
//! `LARP_MISSING_BONES`, as a precaution: 68 other calls with a number nobody compared. Where the caller has a word for "none" (a bone without a name,
//! or with nothing below it) it gets that, and everywhere else the first bone; a skeleton without even that gives an empty one. Not there: the poses
//! of people and cars, whose skeletons do not shrink and which ask thousands of times a frame, and one function that counts from the answer to its
//! neighbours.
//!
//! A bone that is there is asked for as before. Both are on; `0` leaves the engine's code. All of the code is compared before any of it changes.
//!
//! From Mandy (73db5649a, 576fd47bd, 14efea407, `apps/leonida/src/broken_halves.rs`, GPL-3.0-or-later). The bytes are written out here.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use super::title_code::{self, Site};

const HALVES: &str = "LARP_BROKEN_HALVES";
const OTHERS: &str = "LARP_MISSING_BONES";

/// The four functions, whole: the question for a bone by its number, the one by its name, what makes a part's, and whose skeleton that takes.
const BONE_AT: Site = Site {
    at: 0x4DA_1090,
    bytes: &[
        0x41, 0xC7, 0x00, 0x00, 0x00, 0x00, 0x00, 0x45, 0x31, 0xC9, 0x4C, 0x8B, 0x59, 0x18, 0x41, 0x0F, 0xB7, 0x43, 0x6C, 0x39,
        0xD0, 0x7F, 0x1B, 0x41, 0xBA, 0x04, 0x00, 0x00, 0x00, 0x4E, 0x8B, 0x1C, 0xD1, 0x41, 0x01, 0xC1, 0x29, 0xC2, 0x49, 0xFF,
        0xC2, 0x41, 0x0F, 0xB7, 0x43, 0x6C, 0x39, 0xC2, 0x7D, 0xEB, 0x49, 0x8B, 0x4B, 0x28, 0x48, 0x63, 0xC2, 0x48, 0x8D, 0x14,
        0x80, 0x48, 0xC1, 0xE2, 0x04, 0x48, 0x8D, 0x04, 0x11, 0x0F, 0xB7, 0x4C, 0x11, 0x4E, 0x44, 0x01, 0xC9, 0x41, 0x89, 0x08,
        0xC3,
    ],
};
const NAMED_AT: Site = Site {
    at: 0x6_E840,
    bytes: &[
        0x56, 0x48, 0x83, 0xEC, 0x30, 0x44, 0x89, 0xC0, 0x48, 0x89, 0xD6, 0x4C, 0x8D, 0x44, 0x24, 0x2C, 0x89, 0xC2, 0xE8, 0x89,
        0x5E, 0x00, 0x00, 0x84, 0xC0, 0x74, 0x0B, 0x8B, 0x44, 0x24, 0x2C, 0x89, 0x46, 0x04, 0xB0, 0x01, 0xEB, 0x06, 0x31, 0xC0,
        0xC6, 0x46, 0x04, 0x00, 0x88, 0x06, 0x48, 0x83, 0xC4, 0x30, 0x5E, 0xC3,
    ],
};
const PART_AT: Site = Site {
    at: 0x269_1D80,
    bytes: &[
        0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x45, 0x85, 0xC0, 0x0F, 0x88, 0xA1, 0x00, 0x00, 0x00, 0x49, 0x8B, 0x41,
        0x78, 0x44, 0x0F, 0xB7, 0x50, 0x28, 0x45, 0x39, 0xC2, 0x0F, 0x86, 0x8F, 0x00, 0x00, 0x00, 0x4C, 0x8B, 0x50, 0x20, 0x45,
        0x89, 0xC3, 0x4F, 0x8D, 0x1C, 0x5B, 0x49, 0xC1, 0xE3, 0x04, 0x66, 0x43, 0x83, 0x7C, 0x1A, 0x06, 0xFF, 0x74, 0x72, 0xFF,
        0x41, 0x20, 0x48, 0x89, 0x41, 0x10, 0x48, 0x89, 0x41, 0x18, 0x66, 0x44, 0x89, 0x41, 0x24, 0x48, 0x89, 0xCE, 0x48, 0x89,
        0xD7, 0x4C, 0x89, 0xCB, 0x44, 0x89, 0xC5, 0x48, 0x8B, 0x82, 0x70, 0x01, 0x00, 0x00, 0x4C, 0x8B, 0x92, 0xA0, 0x01, 0x00,
        0x00, 0x48, 0x89, 0xC1, 0x4C, 0x89, 0xD2, 0xE8, 0x50, 0x3B, 0x79, 0x02, 0x4C, 0x8D, 0x44, 0x24, 0x24, 0x48, 0x89, 0xC1,
        0x89, 0xEA, 0xE8, 0x91, 0xF2, 0x70, 0x02, 0x0F, 0xB7, 0x50, 0x4E, 0x0F, 0xB7, 0xC5, 0x48, 0x89, 0xF1, 0x29, 0xC2, 0xE8,
        0x10, 0x58, 0x90, 0xFF, 0x48, 0x89, 0xF1, 0x48, 0x89, 0xFA, 0xE8, 0x25, 0x00, 0x00, 0x00, 0x48, 0x89, 0xF1, 0x48, 0x89,
        0xFA, 0x49, 0x89, 0xD8, 0xE8, 0x97, 0xFE, 0x72, 0xFF, 0xB0, 0x01, 0xEB, 0x07, 0x48, 0x8B, 0x01, 0xFF, 0x10, 0x31, 0xC0,
        0x48, 0x83, 0xC4, 0x28, 0x5B, 0x5D, 0x5F, 0x5E, 0xC3,
    ],
};
const SKELETON_AT: Site = Site {
    at: 0x4E2_5940,
    bytes: &[
        0x48, 0x89, 0xD0, 0x48, 0x85, 0xC9, 0x74, 0x13, 0x48, 0x8B, 0x81, 0x00, 0x01, 0x00, 0x00, 0x48, 0x8B, 0x80, 0xA0, 0x01,
        0x00, 0x00, 0x48, 0x85, 0xC0, 0x74, 0x01, 0xC3, 0x48, 0x8B, 0x81, 0x68, 0x04, 0x00, 0x00, 0x48, 0x85, 0xC0, 0x75, 0x0C,
        0x48, 0x8B, 0x81, 0xA0, 0x04, 0x00, 0x00, 0x48, 0x85, 0xC0, 0x74, 0x0F, 0x48, 0x8B, 0x80, 0x00, 0x01, 0x00, 0x00, 0x48,
        0x8B, 0x80, 0xA0, 0x01, 0x00, 0x00, 0xC3, 0x31, 0xC0, 0xC3,
    ],
};
const FUNCTIONS: [&Site; 4] = [&BONE_AT, &NAMED_AT, &PART_AT, &SKELETON_AT];

/// The calls as a thing goes over to the other half (of [`BONE_AT`] and [`NAMED_AT`]), and the one call of [`PART_AT`].
const BONE_CALL: usize = 0x131_A8FA;
const NAMED_CALL: usize = 0x131_A940;
const PART_CALL: usize = 0x269_1D0D;
/// Other calls of [`BONE_AT`] whose callers have no word for "none".
pub(super) const OR_FIRST: [usize; 63] = [
    0x6_E9B0, 0x6_EB00, 0x10_A8B3, 0x17_1691, 0x19_3BB7, 0x19_FF44, 0x1A_0030, 0x1A_03BA, 0x1A_04A5, 0x37_2679, 0x9D_6E10, 0xA8_AF92, 0xC3_2CC9,
    0xC3_3833, 0xC3_3954, 0xE4_3205, 0xFB_0351, 0x143_A528, 0x152_737A, 0x167_9098, 0x16D_0AD1, 0x17A_6B5E, 0x17A_6B6F, 0x19D_03E0, 0x1C3_1866,
    0x1C3_1942, 0x1C3_1DBF, 0x1C3_2300, 0x1C3_2637, 0x1C3_281D, 0x245_4140, 0x245_43D8, 0x250_6DF5, 0x250_6F26, 0x250_7208, 0x2C8_704D, 0x300_B09C,
    0x30D_E410, 0x31B_6D5A, 0x33F_9E34, 0x350_D3A9, 0x3A0_69FD, 0x3A0_6DB6, 0x3D0_2694, 0x3D0_2BBA, 0x40A_8FD2, 0x40A_92DF, 0x42E_2626, 0x436_FD24,
    0x4E3_5039, 0x4E3_519C, 0x4F5_2893, 0x506_6282, 0x512_6362, 0x518_EB7D, 0x518_F931, 0x528_AB64, 0x532_C6DC, 0x532_F385, 0x532_F66A, 0x542_B9F3,
    0x5BE_7405, 0x5D8_9B1D,
];
/// Those whose callers have one.
pub(super) const OR_NONE: [usize; 5] = [0x40A_EDF2, 0x43C_02BF, 0x43C_034D, 0x522_919C, 0x528_A96E];

/// The engine's functions.
static BONE: AtomicUsize = AtomicUsize::new(0);
static NAMED: AtomicUsize = AtomicUsize::new(0);
static PART: AtomicUsize = AtomicUsize::new(0);
static SKELETON: AtomicUsize = AtomicUsize::new(0);
/// Bones that were not there: on the paths of [`HALVES`], and in the other calls.
static GONE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// `(skeleton, number, out) -> the bone's record`; `out` gets its number in the whole skeleton.
type Bone = unsafe extern "system" fn(*const u8, i32, *mut u32) -> *const u8;
/// `(skeleton, out, name) -> found`: `out` gets whether, then the bone's number.
type Named = unsafe extern "system" fn(*const u8, *mut u8, u32) -> u8;
/// `(part, object, number, kind) -> made`.
type Part = unsafe extern "system" fn(*mut u8, *const u8, u32, *const u8) -> u8;
/// `(the object's, its own) -> skeleton`.
type Skeleton = unsafe extern "system" fn(usize, usize) -> *const u8;

/// In a skeleton: how many pieces it has, their addresses, how many bones. In a piece: how many bones, their records.
const PIECES_AT: usize = 0x14;
const PIECE_AT: usize = 0x18;
const BONES_AT: usize = 0x1D4;
const PIECE_BONES_AT: usize = 0x6C;
const PIECE_RECORDS_AT: usize = 0x28;
/// In an object: the two its skeleton is looked for with.
const OBJECTS_AT: usize = 0x170;
const OWN_AT: usize = 0x1A0;
const MOST_PIECES: u32 = 48;

/// A bone's record is 80 bytes, its name 1Ch in it. This one's name is 0, the engine's for no bone.
#[repr(C, align(16))]
struct Record([u8; 80]);
static NO_BONE: Record = Record([0; 80]);

/// Whether the skeleton has a bone of this number.
///
/// # Safety
/// `skeleton` is null or one of the engine's, and its pieces up to its count are there.
unsafe fn has(skeleton: *const u8, number: i32) -> bool {
    if skeleton.is_null() {
        return false;
    }
    // SAFETY: by the contract.
    unsafe {
        let (pieces, bones) = (skeleton.add(PIECES_AT).cast::<u32>().read(), skeleton.add(BONES_AT).cast::<i32>().read());
        if !(1..=MOST_PIECES).contains(&pieces) || !(0..bones).contains(&number) {
            return false;
        }
        let mut left = number as u32;
        for n in 0..pieces as usize {
            let piece = skeleton.add(PIECE_AT + 8 * n).cast::<*const u8>().read();
            if piece.is_null() {
                return false;
            }
            let bones = u32::from(piece.add(PIECE_BONES_AT).cast::<u16>().read());
            if left < bones {
                return !piece.add(PIECE_RECORDS_AT).cast::<*const u8>().read().is_null();
            }
            left -= bones;
        }
    }
    false
}

fn gone(which: usize) {
    let n = GONE[which].fetch_add(1, Ordering::Relaxed) + 1;
    if title_code::to_say(n) {
        tracing::warn!(
            "the engine: a bone was asked for that the skeleton does not have (any more), which can end the game at +0x4da10d5; {n} so far ({})",
            [HALVES, OTHERS][which]
        );
    }
}

/// # Safety
/// `skeleton` has a bone of this number, and [`place`] has set the function.
unsafe fn ask(skeleton: *const u8, number: i32, out: *mut u32) -> *const u8 {
    // SAFETY: the engine's function with its signature.
    unsafe { std::mem::transmute::<usize, Bone>(BONE.load(Ordering::Relaxed))(skeleton, number, out) }
}

/// The question, with the engine's "no bone" where there is none.
///
/// # Safety
/// As [`has`]; `out` can be written.
unsafe fn bone_or_none(skeleton: *const u8, number: i32, out: *mut u32, which: usize) -> *const u8 {
    // SAFETY: by the contract.
    unsafe {
        if has(skeleton, number) {
            return ask(skeleton, number, out);
        }
        gone(which);
        out.write(0);
    }
    NO_BONE.0.as_ptr()
}

/// In place of the question to the first half.
///
/// # Safety
/// Called by the engine only, with the arguments of the function it stands for.
unsafe extern "system" fn halves_bone(skeleton: *const u8, number: i32, out: *mut u32) -> *const u8 {
    // SAFETY: by the contract.
    unsafe { bone_or_none(skeleton, number, out, 0) }
}

/// In place of the question elsewhere, where the caller has a word for "none".
///
/// # Safety
/// As [`halves_bone`].
unsafe extern "system" fn other_bone(skeleton: *const u8, number: i32, out: *mut u32) -> *const u8 {
    // SAFETY: by the contract.
    unsafe { bone_or_none(skeleton, number, out, 1) }
}

/// And where it has not: then it is the first bone.
///
/// # Safety
/// As [`halves_bone`].
unsafe extern "system" fn bone_or_first(skeleton: *const u8, number: i32, out: *mut u32) -> *const u8 {
    // SAFETY: by the contract; the first bone is asked for where there is one.
    unsafe {
        if has(skeleton, number) {
            return ask(skeleton, number, out);
        }
        if !has(skeleton, 0) {
            return bone_or_none(skeleton, number, out, 1);
        }
        gone(1);
        ask(skeleton, 0, out)
    }
}

/// In place of the question to the other half.
///
/// # Safety
/// As [`halves_bone`].
unsafe extern "system" fn named(skeleton: *const u8, out: *mut u8, name: u32) -> u8 {
    if !skeleton.is_null() {
        // SAFETY: the engine's function with its signature, set before the hook was placed.
        return unsafe { std::mem::transmute::<usize, Named>(NAMED.load(Ordering::Relaxed))(skeleton, out, name) };
    }
    gone(0);
    // SAFETY: by the contract: not found, as the engine's function says it.
    unsafe {
        out.write(0);
        out.add(4).write(0);
    }
    0
}

/// In place of what makes a part's: not made if the skeleton has no such bone.
///
/// # Safety
/// As [`halves_bone`].
unsafe extern "system" fn part(made: *mut u8, object: *const u8, number: u32, kind: *const u8) -> u8 {
    // SAFETY: the engine's functions, set before the hook was placed; `object` is one of its objects, which it reads these two of itself.
    unsafe {
        let of = std::mem::transmute::<usize, Skeleton>(SKELETON.load(Ordering::Relaxed));
        let skeleton = of(object.add(OBJECTS_AT).cast::<usize>().read(), object.add(OWN_AT).cast::<usize>().read());
        if i32::try_from(number).is_ok_and(|number| has(skeleton, number)) {
            return std::mem::transmute::<usize, Part>(PART.load(Ordering::Relaxed))(made, object, number, kind);
        }
    }
    gone(0);
    0
}

/// `call to`, as it stands at `at`.
fn call(at: usize, to: usize) -> [u8; 5] {
    let [a, b, c, d] = (to as i32 - at as i32 - 5).to_le_bytes();
    [0xE8, a, b, c, d]
}

/// Each call that goes to one of ours: where, the function it is of, and ours.
fn calls(halves: bool, others: bool) -> Vec<(usize, usize, usize)> {
    let mut calls = Vec::new();
    if halves {
        calls.extend([
            (BONE_CALL, BONE_AT.at, halves_bone as *const () as usize),
            (NAMED_CALL, NAMED_AT.at, named as *const () as usize),
            (PART_CALL, PART_AT.at, part as *const () as usize),
        ]);
    }
    if others {
        calls.extend(OR_FIRST.map(|at| (at, BONE_AT.at, bone_or_first as *const () as usize)));
        calls.extend(OR_NONE.map(|at| (at, BONE_AT.at, other_bone as *const () as usize)));
    }
    calls
}

/// Places what is asked for, or changes nothing.
///
/// # Safety
/// `base` is the mapped program of the build, of which nothing runs yet.
unsafe fn place(base: usize, halves: bool, others: bool) -> Result<(), String> {
    // SAFETY: by contract; all 71 calls are compared, also those that stay.
    unsafe {
        title_code::compare(base, &FUNCTIONS)?;
        for (at, to, _) in calls(true, true) {
            if ((base + at) as *const [u8; 5]).read() != call(at, to) {
                return Err(format!("+{at:#x} is not the code this was written for"));
            }
        }
    }
    // (It compares the code of its two places, and changes none.)
    if halves && !larp_loader::enable_title_faults("halves", crate::title::BUILD, base) {
        return Err("where a half that is gone is read is not the code this was written for".into());
    }
    for (of, site) in [(&BONE, &BONE_AT), (&NAMED, &NAMED_AT), (&PART, &PART_AT), (&SKELETON, &SKELETON_AT)] {
        of.store(base + site.at, Ordering::Relaxed);
    }
    let calls = calls(halves, others);
    for (n, &(at, to, ours)) in calls.iter().enumerate() {
        // SAFETY: a direct call, compared above, of the function ours stands in for; nothing runs yet.
        let Err(why) = (unsafe { larp_loader::call_site(base + at, &call(at, to), ours) }) else { continue };
        for &(at, to, _) in &calls[..n] {
            // SAFETY: a call changed just now, given its own bytes back.
            unsafe {
                let now = ((base + at) as *const [u8; 5]).read();
                larp_loader::patch(base + at, &now, &call(at, to)).map_err(|e| format!("+{at:#x}: {e}, and it could not be put back"))?;
            }
        }
        return Err(format!("+{at:#x}: {why}"));
    }
    Ok(())
}

/// Call before the game runs.
pub(super) fn install(base: usize) {
    let (halves, others) = (super::enabled(HALVES), super::enabled(OTHERS));
    for (on, name) in [(halves, HALVES), (others, OTHERS)] {
        if !on {
            tracing::info!("the engine: bones that are not there: as the game has it ({name})");
        }
    }
    if !halves && !others {
        return;
    }
    // SAFETY: the mapped program of the build, before any thread of the game runs.
    match unsafe { place(base, halves, others) } {
        Ok(()) => tracing::info!("the engine: bones that are not there are not read: {} calls in place", calls(halves, others).len()),
        Err(why) => tracing::warn!("the engine: bones that are not there: left out: {why}; the game can end at +0x4da10d5"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;
    use std::sync::Mutex;

    /// The tests set the functions, which are the process's.
    static ONE: Mutex<()> = Mutex::new(());

    #[repr(C, align(16))]
    struct Room([u8; 0x200]);

    impl Room {
        fn new() -> Self {
            Self([0; 0x200])
        }

        fn set(&mut self, at: usize, bytes: &[u8]) {
            self.0[at..at + bytes.len()].copy_from_slice(bytes);
        }
    }

    /// A piece with `bones` bones whose names begin at `first`; the caller keeps their records.
    fn piece(bones: u16, first: u32) -> (Room, Vec<Record>) {
        let records: Vec<Record> = (0..u32::from(bones))
            .map(|n| {
                let mut record = Record([0; 80]);
                record.0[0x1C..0x20].copy_from_slice(&(first + n).to_le_bytes());
                record
            })
            .collect();
        let mut room = Room::new();
        room.set(PIECE_BONES_AT, &bones.to_le_bytes());
        room.set(PIECE_RECORDS_AT, &(records.as_ptr() as usize).to_le_bytes());
        (room, records)
    }

    /// The engine's walk as it is: past the last piece it goes on to whatever address is behind.
    unsafe extern "system" fn walk(skeleton: *const u8, number: i32, out: *mut u32) -> *const u8 {
        // SAFETY: the test's skeleton, asked for bones it has.
        unsafe {
            let (mut left, mut at) = (number as usize, PIECE_AT);
            loop {
                let piece = skeleton.add(at).cast::<*const u8>().read();
                let bones = usize::from(piece.add(PIECE_BONES_AT).cast::<u16>().read());
                if left < bones {
                    out.write(1);
                    return piece.add(PIECE_RECORDS_AT).cast::<*const u8>().read().add(left * 80);
                }
                (left, at) = (left - bones, at + 8);
            }
        }
    }

    /// Two pieces are left of three. The third one's address is still there, and what it leads to is not a piece any more.
    #[test]
    fn a_bone_of_a_piece_that_is_gone_is_no_bone() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (first, _kept) = piece(3, 100);
        let (second, _kept_too) = piece(2, 200);
        let mut skeleton = Room::new();
        skeleton.set(PIECES_AT, &2u32.to_le_bytes());
        for (n, address) in [first.0.as_ptr() as usize, second.0.as_ptr() as usize, 0x10].into_iter().enumerate() {
            skeleton.set(PIECE_AT + 8 * n, &address.to_le_bytes());
        }
        skeleton.set(BONES_AT, &5i32.to_le_bytes());
        BONE.store(walk as *const () as usize, Ordering::Relaxed);
        let asks = |question: Bone, skeleton: *const u8, number: i32| {
            let mut out = 9;
            // SAFETY: the skeleton above, or none; the record is one of the test's or `NO_BONE`.
            let name = unsafe { question(skeleton, number, &mut out).add(0x1C).cast::<u32>().read() };
            (name, out)
        };
        let all = skeleton.0.as_ptr();
        for question in [halves_bone as Bone, other_bone, bone_or_first] {
            assert_eq!([0, 2, 3, 4].map(|n| asks(question, all, n)), [(100, 1), (102, 1), (200, 1), (201, 1)]);
            assert_eq!(asks(question, std::ptr::null(), 0), (0, 0));
        }
        let before = [0, 1].map(|n: usize| GONE[n].load(Ordering::Relaxed));
        assert_eq!([5, 7, -1].map(|n| asks(halves_bone, all, n)), [(0, 0); 3]);
        assert_eq!([5, -1].map(|n| asks(other_bone, all, n)), [(0, 0); 2]);
        assert_eq!([5, 7, -1].map(|n| asks(bone_or_first, all, n)), [(100, 1); 3]);
        assert_eq!([0, 1].map(|n: usize| GONE[n].load(Ordering::Relaxed) - before[n]), [3, 5]);
        // A count that is none, and a piece that is not there: not even a first bone.
        for (at, bytes) in [(PIECES_AT, &49u32.to_le_bytes()[..]), (PIECES_AT, &0u32.to_le_bytes()), (PIECE_AT, &0usize.to_le_bytes())] {
            skeleton.set(PIECES_AT, &2u32.to_le_bytes());
            skeleton.set(at, bytes);
            for question in [halves_bone as Bone, bone_or_first] {
                assert_eq!(asks(question, skeleton.0.as_ptr(), 0), (0, 0));
            }
        }
    }

    unsafe extern "system" fn makes(_: *mut u8, _: *const u8, number: u32, _: *const u8) -> u8 {
        assert!(number < 3, "asked for a bone that is gone");
        1
    }

    unsafe extern "system" fn its_own(_: usize, own: usize) -> *const u8 {
        own as *const u8
    }

    #[test]
    fn a_part_whose_bone_is_gone_is_not_made() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let (first, _kept) = piece(3, 100);
        let mut skeleton = Room::new();
        skeleton.set(PIECES_AT, &1u32.to_le_bytes());
        skeleton.set(PIECE_AT, &(first.0.as_ptr() as usize).to_le_bytes());
        skeleton.set(PIECE_AT + 8, &0x10usize.to_le_bytes());
        skeleton.set(BONES_AT, &3i32.to_le_bytes());
        let mut object = Room::new();
        object.set(OWN_AT, &(skeleton.0.as_ptr() as usize).to_le_bytes());
        PART.store(makes as *const () as usize, Ordering::Relaxed);
        SKELETON.store(its_own as *const () as usize, Ordering::Relaxed);
        let null = std::ptr::null_mut();
        // SAFETY: the object above; neither function of the test's reads the other two.
        let made = |object: &Room, number: u32| unsafe { part(null, object.0.as_ptr(), number, null) };
        assert_eq!([0, 2, 3, 14, u32::MAX].map(|n| made(&object, n)), [1, 1, 0, 0, 0]);
        object.set(OWN_AT, &0usize.to_le_bytes());
        assert_eq!(made(&object, 0), 0, "an object without a skeleton");
    }

    #[test]
    fn a_half_without_a_skeleton_knows_no_name() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = [0xFFu8; 8];
        // SAFETY: room for the answer; without a skeleton the engine's function is not called.
        assert_eq!(unsafe { named(std::ptr::null(), out.as_mut_ptr(), 100) }, 0);
        assert_eq!((out[0], out[4]), (0, 0), "not found");
    }

    unsafe fn place_all(base: usize) -> Result<(), String> {
        // SAFETY: by contract.
        unsafe { place(base, true, true) }
    }

    /// The last call of the list differs, or a function, or where a half is read: nothing is changed anywhere. Each switch is for its own calls.
    #[test]
    fn all_is_compared_before_anything_changes() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let image = Image::new(&FUNCTIONS);
        for (at, code) in larp_loader::title_fault_code("halves") {
            image.write(at, code);
        }
        for (at, to, _) in calls(true, true) {
            image.write(at, &call(at, to));
        }
        let now = || calls(true, true).iter().map(|&(at, to, _)| image.read(at, 5) == call(at, to)).collect::<Vec<_>>();
        assert_eq!(now(), [true; 71]);
        image.refuses_other_code(&FUNCTIONS, place_all);
        for at in [BONE_CALL + 1, *OR_FIRST.last().unwrap(), OR_NONE[4] + 4, 0x131_A8C5, 0x131_AB2A] {
            let was = image.read(at, 1)[0];
            image.write(at, &[was ^ 1]);
            let before = now();
            // SAFETY: memory of this test, whose code does not run.
            let why = unsafe { place_all(image.base) }.expect_err("another build's code");
            assert!(why.contains("not the code"), "+{at:#x}: {why}");
            assert_eq!(now(), before, "+{at:#x}");
            image.write(at, &[was]);
        }
        // SAFETY: as above.
        unsafe { place(image.base, false, true) }.unwrap();
        assert_eq!(now(), [&[true; 3][..], &[false; 68]].concat());
        for (at, to, _) in calls(false, true) {
            image.write(at, &call(at, to));
        }
        // SAFETY: as above.
        unsafe { place(image.base, true, false) }.unwrap();
        assert_eq!(now(), [&[false; 3][..], &[true; 68]].concat());
    }

    /// The offsets are those the engine's own functions read, and every call is of the function it is listed for.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_questions_are_the_engines() {
        let base = crate::engine::program_tests::lay_out().base;
        // SAFETY: the program of this build, only read.
        let read = |at: usize, len: usize| unsafe { std::slice::from_raw_parts((base + at) as *const u8, len) };
        for (at, to, _) in calls(true, true) {
            assert_eq!(read(at, 5), call(at, to), "+{at:#x}");
        }
        // SAFETY: as above.
        unsafe { title_code::compare(base, &FUNCTIONS) }.unwrap();
        // mov r11, [rcx+18h]; movzx eax, word [r11+6Ch]: the first piece and its count. mov rcx, [r11+28h]: its records.
        assert_eq!(BONE_AT.bytes[10..19], [0x4C, 0x8B, 0x59, PIECE_AT as u8, 0x41, 0x0F, 0xB7, 0x43, PIECE_BONES_AT as u8]);
        assert_eq!(BONE_AT.bytes[50..54], [0x49, 0x8B, 0x4B, PIECE_RECORDS_AT as u8]);
        // movsxd r13, [rcx+14h]: the count of pieces, in the question by a name.
        assert_eq!(read(0x7_46F0, 4), [0x4C, 0x63, 0x69, PIECES_AT as u8]);
        // mov ecx, [rax+1Ch]: the name of the first half's bone.
        assert_eq!(read(BONE_CALL + 5, 3), [0x8B, 0x48, 0x1C]);
        // mov rax, [rdx+170h]; mov r10, [rdx+1A0h], and the calls for the skeleton and the bone.
        assert_eq!(read(0x269_1DD7, 7)[3..5], (OBJECTS_AT as u16).to_le_bytes());
        assert_eq!(read(0x269_1DDE, 7)[3..5], (OWN_AT as u16).to_le_bytes());
        assert_eq!(read(0x269_1DEB, 5), call(0x269_1DEB, SKELETON_AT.at));
        assert_eq!(read(0x269_1DFA, 5), call(0x269_1DFA, BONE_AT.at));
    }
}
