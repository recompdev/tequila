//! Every place against the title itself, and the title's own functions with ours
//! in them. (`TEQUILA_TEST_PROGRAM=<its exe>`, `--include-ignored`.)

use std::sync::atomic::AtomicUsize;

use super::super::program_tests::lay_out;
use super::*;

const ALL: [(&str, &[Place]); 5] = [
    ("water", water_step::PLACES),
    ("ropes", rope_step::PLACES),
    ("drops", drop_fade::PLACES),
    ("fades", fade_time::PLACES),
    ("photo", photo_flash::PLACES),
];

#[test]
fn places_do_not_overlap() {
    let mut all: Vec<_> = ALL.iter().flat_map(|(what, places)| places.iter().map(move |p| (p.at, p.at + p.bytes.len(), *what))).collect();
    all.sort_unstable();
    for pair in all.windows(2) {
        assert!(pair[0].1 <= pair[1].0, "{pair:x?}");
    }
    assert!(all.iter().all(|&(_, end, _)| end <= image::BYTES));
}

/// A few pages of the test's that code may be put into.
fn page(code: &[u8]) -> usize {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
    // SAFETY: fresh memory, kept for good, as what is put in stays reachable.
    unsafe {
        let base = VirtualAlloc(std::ptr::null(), 0x1000, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE) as *mut u8;
        assert!(!base.is_null());
        base.copy_from_nonoverlapping(code.as_ptr(), code.len());
        base as usize
    }
}

#[test]
fn all_places_go_in_or_none() {
    static TITLE: AtomicUsize = AtomicUsize::new(0);
    extern "system" fn ours() {}
    const CODE: [u8; 24] = [
        0xE8, 0x10, 0, 0, 0, 0x90, 0x90, 0x90, // a call
        0xC4, 0xE2, 0x79, 0x18, 0xBE, 0xCC, 0, 0, 0, 0xC3, // an instruction
        0x56, 0x57, 0x55, 0x53, 0x50, 0xC3, // a function
    ];
    let first = place(0, &[0xE8, 0x10, 0, 0, 0]);
    let second = place(8, &[0xC4, 0xE2, 0x79, 0x18, 0xBE, 0xCC, 0, 0, 0]);
    let third = place(18, &[0x56, 0x57, 0x55, 0x53, 0x50]);
    let ours = ours as *const () as usize;
    let base = page(&CODE);
    // SAFETY: the test's page.
    let code = || unsafe { std::slice::from_raw_parts(base as *const u8, CODE.len()) };
    let good = [(first, Change::Call(ours)), (second, Change::Inline(ours)), (third, Change::Entry(ours, &TITLE))];
    // A place that is only read may be the one that differs.
    // SAFETY: nothing runs the page.
    unsafe {
        assert!(put_in(base, &[place(17, &[0xC2])], &good).is_err());
        assert_eq!(code(), CODE);
        for byte in 0..CODE.len() {
            if (5..8).contains(&byte) || byte == 17 || byte == 23 {
                continue;
            }
            let at = (base + byte) as *mut u8;
            at.write(CODE[byte] ^ 1);
            assert!(put_in(base, &[], &good).is_err(), "{byte}");
            at.write(CODE[byte]);
            assert_eq!(code(), CODE);
        }
        // The last is refused only as it is written (two bytes are no room for a jump).
        let refused = [good[0], good[1], (place(22, &[0x50]), Change::Entry(ours, &TITLE))];
        assert!(put_in(base, &[], &refused).is_err());
        assert_eq!(code(), CODE);
        put_in(base, &[place(17, &[0xC3])], &good).unwrap();
    }
    for (place, _) in good {
        assert_ne!(code()[place.at..][..place.bytes.len()], *place.bytes);
    }
}

#[test]
#[ignore = "needs the retail image (TEQUILA_TEST_PROGRAM)"]
fn retail_has_every_place_and_each_fix_goes_in() {
    let base = lay_out().base;
    for (what, places) in ALL {
        for place in places {
            assert!(image::matches(base, place.at, place.bytes), "{what}: title+{:#x}", place.at);
        }
    }
    // SAFETY: a copy of the title, of which nothing runs.
    unsafe {
        // The two fixes of ours that were there before, in the order of startup.
        super::super::water_step::install(base);
        super::super::fade_in::install(image::BUILD, base).unwrap();
        water_step::install(base).unwrap();
        rope_step::install(base).unwrap();
        drop_fade::install(base).unwrap();
        fade_time::install(base).unwrap();
        photo_flash::install(base).unwrap();
        assert!(fade_time::install(base).is_err(), "only once");
    }
}

/// The title's function for the water's numbers, with our hand-over in it.
#[test]
#[ignore = "needs the retail image (TEQUILA_TEST_PROGRAM)"]
fn retail_builds_the_waters_numbers_where_ours_looks_for_them() {
    let base = lay_out().base;
    let mut recorder = water_step::tests::Recorder::new();
    // (As much as the function reads of a water, with its two lists left out.)
    let mut water = vec![0u128; 0xA_0000 / 16];
    let at = water.as_mut_ptr() as usize;
    let build = |step: f32, recorder: &mut water_step::tests::Recorder| {
        // SAFETY: the title's function in a copy of it, with a water and a recorder
        // that have all it asks for.
        unsafe {
            std::mem::transmute::<usize, extern "system" fn(usize, usize, u32, f32)>(base + 0x88_D4F0)(at, recorder as *mut _ as usize, 0, step)
        };
        recorder.taken.pop().unwrap()
    };
    // SAFETY: within the water.
    unsafe { ((at + 0x1C) as *mut f32).write(0.25) };
    // SAFETY: the function asks a variable of the title for the running list.
    let title = build(0.0125, &mut recorder);
    for (offset, value) in [(0x20, 0.0125), (0x28, 0.8), (0x38, 17.5), (0x40, 0.25)] {
        assert_eq!(title.read(offset), value, "+{offset:#x}");
    }
    // SAFETY: a copy of the title, of which nothing runs now.
    unsafe { water_step::install(base) }.unwrap();
    let ours = build(0.0125, &mut recorder);
    for offset in (0..0x70).step_by(4) {
        // (+24h is the title's count of frames or its clock.)
        assert_eq!(ours.read(offset).to_bits(), title.read(offset).to_bits(), "+{offset:#x}");
    }
}
