//! A deadly hit on somebody who lacks the part that remembers it is left out (`LARP_MISSING_PART`).
//!
//! What the title knows of an object is in parts, each looked up by the object's number. The function that deals a hit
//! nobody survives needs the part that keeps who hit last. It looks for it, asks for it to be made where it is not
//! there, and looks again; the second answer is used without a look. The request can be turned down: the answer is none
//! then, and the title died with `0xc0000005`, reading 0x520, at title+0x2b83478. One of the callers, work that was put
//! off, does the same for itself just before and writes to the part (at 0x14).
//!
//! Both now begin with the title's own question: the part is looked up, asked for the same way where it is missing, and
//! looked up again. Without one the function is left out: the object is not hurt this time. Neither returns anything, and
//! what the callers hand over they have made themselves and take apart themselves.
//!
//! It only acts where the title would end. `LARP_MISSING_PART=0` (or `off`) leaves the title's code.
//!
//! From Mandy (6bbf8219, `apps/leonida/src/missing_part.rs`, GPL-3.0-or-later). The bytes are written out here.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use crate::engine::title_code::{self, Site};

/// The hit (its first six bytes, `push r15; push r14; push r12`, are what the detour takes) up to where it reads the
/// object's number, and the work that was put off (`push r15; push r14; push rsi`, five).
const HIT_AT: Site = Site {
    at: 0x2B8_31E0,
    bytes: &[
        0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x50, 0x02, 0x00, 0x00, 0x44, 0x8B, 0xB1,
        0x9C, 0x00, 0x00, 0x00,
    ],
};
const HIT_TAKES: usize = 6;
const PUT_OFF_AT: Site = Site { at: 0x3BB_31A0, bytes: &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x28, 0x03, 0x00, 0x00] };
const PUT_OFF_TAKES: usize = 5;
/// The look-up, whole, and how the request begins.
const PART_AT: Site = Site {
    at: 0x504_9640,
    bytes: &[
        0xB8, 0x11, 0x05, 0x00, 0x00, 0x48, 0x8D, 0x15, 0x64, 0x5D, 0xB7, 0x05, 0xC4, 0xE2, 0x78, 0xF7, 0xC1, 0x4C, 0x69, 0xC0,
        0x38, 0x02, 0x00, 0x00, 0x41, 0x8B, 0x44, 0x10, 0x14, 0x85, 0xC0, 0x74, 0x41, 0x4C, 0x01, 0xC2, 0x44, 0x0F, 0xB6, 0x42,
        0x4D, 0x41, 0x81, 0xF8, 0xFF, 0x00, 0x00, 0x00, 0x74, 0x30, 0x81, 0xE1, 0xFF, 0xFF, 0x01, 0x00, 0x4C, 0x8B, 0x4A, 0x20,
        0x0F, 0xAF, 0xC1, 0x44, 0x01, 0xC0, 0x41, 0x0F, 0xB7, 0x04, 0x41, 0x48, 0x3D, 0xFF, 0xFF, 0x00, 0x00, 0x74, 0x13, 0x48,
        0x8B, 0x4A, 0x30, 0x41, 0xC1, 0xE0, 0x04, 0x4A, 0x0F, 0xAF, 0x44, 0x01, 0x08, 0x4A, 0x03, 0x04, 0x01, 0xC3, 0x31, 0xC0,
        0xC3,
    ],
};
const ASK_AT: Site = Site { at: 0x52_A0C0, bytes: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x58, 0x0A, 0x00, 0x00] };
/// Where the hit loads what the request is made to, `mov rcx, [rip+..]`, and where that is.
const MAKER_LOAD: Site = Site { at: 0x2B8_364F, bytes: &[0x48, 0x8B, 0x0D, 0xDA, 0x37, 0xFD, 0x07] };
const MAKER_AT: usize = 0xAB5_6E30;
const SITES: [&Site; 5] = [&HIT_AT, &PUT_OFF_AT, &PART_AT, &ASK_AT, &MAKER_LOAD];

/// The two functions as they were.
static HIT: AtomicUsize = AtomicUsize::new(0);
static PUT_OFF: AtomicUsize = AtomicUsize::new(0);
/// The title's look-up and its request, and where it keeps what the request is made to.
static PART: AtomicUsize = AtomicUsize::new(0);
static ASK: AtomicUsize = AtomicUsize::new(0);
static MAKER: AtomicUsize = AtomicUsize::new(0);
/// Calls left out.
static LEFT_OUT: AtomicU64 = AtomicU64::new(0);

/// `(object, flag, hit)`, no result.
type Hit = unsafe extern "system" fn(*const u8, u8, *mut u8);
/// `(what was kept for it)`, no result: the object comes first in it.
type PutOff = unsafe extern "system" fn(*const *const u8);
/// `(number) -> the part`, or null.
type Part = unsafe extern "system" fn(u32) -> *const u8;
/// `(maker, object, kind, part, 1, 1, 1, 1, 5)`, no result.
type Ask = unsafe extern "system" fn(*const u8, *const u8, u32, u32, u8, u8, u8, u8, i32);

/// Offsets in an object: its number, its kind (16 bits).
const NUMBER_AT: usize = 0x9C;
const KIND_AT: usize = 0xC0;
/// The part's own number in a request.
const THE_PART: u32 = 0x15;

/// Whether `object` has the part, which is asked for once if it is not there.
///
/// # Safety
/// `object` is one of the title's, and [`place`] has set what is called here.
unsafe fn has_part(object: *const u8) -> bool {
    // SAFETY: the title's functions with their signatures, called as the title calls them at this very point; the number is
    // read again after the request, as there.
    unsafe {
        let part = std::mem::transmute::<usize, Part>(PART.load(Ordering::Relaxed));
        let there = || !part(object.add(NUMBER_AT).cast::<u32>().read()).is_null();
        if there() {
            return true;
        }
        let ask = std::mem::transmute::<usize, Ask>(ASK.load(Ordering::Relaxed));
        let maker = (MAKER.load(Ordering::Relaxed) as *const *const u8).read_volatile();
        ask(
            maker,
            object,
            u32::from(object.add(KIND_AT).cast::<u16>().read()),
            THE_PART,
            1,
            1,
            1,
            1,
            5,
        );
        there()
    }
}

fn left_out() {
    let n = LEFT_OUT.fetch_add(1, Ordering::Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::warn!(
            "the engine: a deadly hit was left out, on an object without the part that remembers it, which the title dies \
             of; {n} so far (LARP_MISSING_PART)"
        );
    }
}

/// In place of the hit.
///
/// # Safety
/// Called by the title only, with the arguments of the function it stands for.
unsafe extern "system" fn hit(object: *const u8, flag: u8, what: *mut u8) {
    // SAFETY: by the contract.
    if !unsafe { has_part(object) } {
        return left_out();
    }
    // SAFETY: the function as it was, stored before the hook could be reached; its arguments as the title gave them.
    unsafe { std::mem::transmute::<usize, Hit>(HIT.load(Ordering::Acquire))(object, flag, what) }
}

/// In place of the work that was put off.
///
/// # Safety
/// As [`hit`].
unsafe extern "system" fn put_off(kept: *const *const u8) {
    // SAFETY: by the contract.
    if !unsafe { has_part(kept.read()) } {
        return left_out();
    }
    // SAFETY: as in [`hit`].
    unsafe { std::mem::transmute::<usize, PutOff>(PUT_OFF.load(Ordering::Acquire))(kept) }
}

/// # Safety
/// `base` is the mapped program of the build, of which nothing runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: by contract.
    unsafe { title_code::compare(base, &SITES) }?;
    PART.store(base + PART_AT.at, Ordering::Relaxed);
    ASK.store(base + ASK_AT.at, Ordering::Relaxed);
    MAKER.store(base + MAKER_AT, Ordering::Relaxed);
    for (site, takes, hook, original) in [
        (&HIT_AT, HIT_TAKES, hit as *const () as usize, &HIT),
        (&PUT_OFF_AT, PUT_OFF_TAKES, put_off as *const () as usize, &PUT_OFF),
    ] {
        // SAFETY: a function of this image, compared above, with the hook's signature; whole instructions without a relative
        // operand. (Each is good without the other.)
        unsafe { larp_loader::detour(base + site.at, &site.bytes[..takes], &[], hook, original) }.map_err(|e| format!("+{:#x}: {e}", site.at))?;
    }
    Ok(())
}

/// Call before the game runs.
pub(super) fn install(base: usize) {
    title_code::guard(
        "LARP_MISSING_PART",
        "a deadly hit is left out where the part that remembers it is missing",
        "it can end the game at +0x2b83478",
        // SAFETY: the mapped program of the build, before any thread of the game runs.
        || unsafe { place(base) },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// The made-up title: the number that has the part, whether a request makes it, and what was called.
    struct Title {
        has: Option<u32>,
        makes: bool,
        called: Vec<String>,
    }
    static TITLE: Mutex<Title> = Mutex::new(Title {
        has: None,
        makes: false,
        called: Vec::new(),
    });
    static MADE_BY: u64 = 7;

    unsafe extern "system" fn part_s(number: u32) -> *const u8 {
        let mut title = TITLE.lock().unwrap();
        title.called.push(format!("look {number}"));
        if title.has == Some(number) {
            (&raw const MADE_BY).cast()
        } else {
            std::ptr::null()
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe extern "system" fn ask_s(
        maker: *const u8,
        object: *const u8,
        kind: u32,
        part: u32,
        a: u8,
        b: u8,
        c: u8,
        d: u8,
        e: i32,
    ) {
        let mut title = TITLE.lock().unwrap();
        assert_eq!(maker, (&raw const MADE_BY).cast());
        title
            .called
            .push(format!("ask {kind:#x} {part:#x} {a}{b}{c}{d}{e}"));
        if title.makes {
            // SAFETY: the test's object.
            title.has = Some(unsafe { object.add(NUMBER_AT).cast::<u32>().read() });
        }
    }

    unsafe extern "system" fn hit_s(_: *const u8, flag: u8, what: *mut u8) {
        TITLE
            .lock()
            .unwrap()
            .called
            .push(format!("hit {flag} {}", what as usize));
    }

    unsafe extern "system" fn put_off_s(_: *const *const u8) {
        TITLE.lock().unwrap().called.push("put off".into());
    }

    /// Both functions: with the part, with one that is made when asked for, and without one for good.
    #[test]
    fn without_the_part_the_function_is_left_out() {
        let mut object = [0u32; 0x40];
        object[NUMBER_AT / 4] = 42;
        object[KIND_AT / 4] = 0xFFFF_0123; // (only 16 bits of it are the kind)
        let object = object.as_ptr().cast::<u8>();
        let maker = &raw const MADE_BY;
        PART.store(part_s as *const () as usize, Ordering::Relaxed);
        ASK.store(ask_s as *const () as usize, Ordering::Relaxed);
        MAKER.store(&raw const maker as usize, Ordering::Relaxed);
        HIT.store(hit_s as *const () as usize, Ordering::Release);
        PUT_OFF.store(put_off_s as *const () as usize, Ordering::Release);
        let asked = ["look 42", "ask 0x123 0x15 11115", "look 42"];
        for (has, makes, before, goes_on) in [
            (Some(42), false, &asked[..1], true),
            (None, true, &asked[..], true),
            (Some(41), false, &asked[..], false),
        ] {
            for (put_off_too, own) in [(false, "hit 1 99"), (true, "put off")] {
                *TITLE.lock().unwrap() = Title {
                    has,
                    makes,
                    called: Vec::new(),
                };
                let out = LEFT_OUT.load(Ordering::Relaxed);
                // SAFETY: the object above and the functions of this test.
                unsafe {
                    if put_off_too {
                        put_off(&object)
                    } else {
                        hit(object, 1, 99 as *mut u8)
                    }
                }
                let expected: Vec<&str> = before
                    .iter()
                    .copied()
                    .chain(goes_on.then_some(own))
                    .collect();
                assert_eq!(TITLE.lock().unwrap().called, expected);
                assert_eq!(LEFT_OUT.load(Ordering::Relaxed) - out, u64::from(!goes_on));
            }
        }
    }

    #[test]
    fn the_places_name_what_is_called_here() {
        let distance = i32::from_le_bytes(MAKER_LOAD.bytes[3..].try_into().unwrap());
        assert_eq!((MAKER_LOAD.at + 7).wrapping_add_signed(distance as isize), MAKER_AT);
        // mov r14d, [rcx+9Ch]
        assert_eq!(HIT_AT.bytes[17..], [0x44, 0x8B, 0xB1, NUMBER_AT as u8, 0, 0, 0]);
    }

    /// The request in the title's own hit: the kind and the part's number where they are given here.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_question_is_the_titles() {
        let base = crate::engine::program_tests::lay_out().base;
        // SAFETY: the program of this build, only read.
        let read = |at: usize, len: usize| unsafe { std::slice::from_raw_parts((base + at) as *const u8, len) };
        let calls = |at: usize| {
            let code = read(at, 5);
            assert_eq!(code[0], 0xE8, "+{at:#x}");
            (at + 5).wrapping_add_signed(i32::from_le_bytes(code[1..].try_into().unwrap()) as isize)
        };
        // mov r9d, 15h, among the arguments; the call of the request; the number again, and the second look.
        assert_eq!(read(0x2B8_365B, 6), [0x41, 0xB9, THE_PART as u8, 0, 0, 0]);
        assert_eq!(calls(0x2B8_3679), ASK_AT.at);
        assert_eq!(read(0x2B8_367E, 7), [0x44, 0x8B, 0xB7, NUMBER_AT as u8, 0, 0, 0]);
        assert_eq!(calls(0x2B8_3688), PART_AT.at);
        // The work that was put off: mov rsi, [rcx]; mov rdi, rcx; mov ecx, [rsi+9Ch]; the look-up.
        assert_eq!(read(0x3BB_31C1, 12), [0x48, 0x8B, 0x31, 0x48, 0x89, 0xCF, 0x8B, 0x8E, NUMBER_AT as u8, 0, 0, 0]);
        assert_eq!(calls(0x3BB_31CD), PART_AT.at);
    }

    #[test]
    fn other_code_is_left_as_it_is() {
        title_code::image::Image::new(&SITES).refuses_other_code(&SITES, place);
    }
}
