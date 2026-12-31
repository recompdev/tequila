// Adapted from LarpSandwich Native by MochaMishu (GPL-3.0-or-later).
use super::super::program_tests::lay_out;
use super::*;

#[test]
fn defaults_on_and_respects_rollback() {
    assert_eq!(
        [None, Some("1"), Some("on"), Some("0"), Some(" Engine "), Some("off")].map(wanted),
        [true, true, true, false, false, false]
    );
}

#[test]
fn only_near_things_and_props_are_in_the_mask() {
    assert_eq!(MASK.2[6..], [0b10_0001, 0, 0, 0]);
    assert_eq!((MASK.1.len(), &MASK.1[..6]), (MASK.2.len(), &MASK.2[..6]));
}

#[test]
fn only_the_immediates_change_and_both_instructions_must_match() {
    assert_eq!(
        MASK.0 + MASK.1.len() + u32::from_le_bytes(MASK.1[2..6].try_into().unwrap()) as usize,
        0x9DF_7330
    );
    assert_eq!(STEP.1[..2], STEP.2[..2]);
    assert_eq!((STEP.1[2] * 5, STEP.2[2] * 15), (255, 255));
    let mut image = vec![0u8; MASK.0 + MASK.1.len()];
    let base = image.as_mut_ptr() as usize;
    for (rva, old, _) in [STEP, MASK] {
        image[rva..rva + old.len()].copy_from_slice(old);
    }
    for (rva, _, _) in [STEP, MASK] {
        image[rva] ^= 1;
        // SAFETY: an idle test image containing both sites.
        unsafe { put_in(base) }.unwrap();
        image[rva] ^= 1;
        for (at, old, _) in [STEP, MASK] {
            assert_eq!(&image[at..at + old.len()], old);
        }
    }
    // SAFETY: same image with both original instructions.
    unsafe { install("unknown", base) }.unwrap();
    assert!(image::matches(base, MASK.0, MASK.1) && image::matches(base, STEP.0, STEP.1));
    // SAFETY: both instructions were restored above.
    unsafe { put_in(base) }.unwrap();
    for (at, _, new) in [STEP, MASK] {
        assert_eq!(&image[at..at + new.len()], new);
    }
}

const SIZE: usize = 0x200;
const FAR_ONE: usize = 0x80;
const OPACITY: usize = 0x90;
const LOADED: usize = 0x94;
const LEVEL: usize = 0x96;
type First = extern "system" fn(*mut u8, *const u64, u64, u64, u8, u8, u8);
type Second = extern "system" fn(*mut u8, *const u64, u64, u32, u8);

/// A thing with what the engine's two functions read. (Things lie at multiples of 16.)
struct Thing([u128; SIZE / 16]);

impl Thing {
    fn at(&mut self) -> *mut u8 {
        self.0.as_mut_ptr().cast()
    }

    fn put<T: Copy>(&mut self, at: usize, value: T) {
        assert!(at + size_of::<T>() <= SIZE);
        // SAFETY: within the thing.
        unsafe { self.at().add(at).cast::<T>().write_unaligned(value) };
    }

    fn opacity(&mut self) -> u8 {
        // SAFETY: as above.
        unsafe { self.at().add(OPACITY).read() }
    }
}

/// Step the retail visibility and opacity functions on one newly loaded near/far pair.
fn film(base: usize) -> Vec<(u8, u8)> {
    let drawing = Box::new([0u128; 0x20]);
    let mut pair = [Thing([0; SIZE / 16]), Thing([0; SIZE / 16])];
    let far_one = pair[1].at() as usize;
    for thing in &mut pair {
        thing.put(0x30, 1u8);
        thing.put(0x92, 0xFFFFu16);
        thing.put(0x28, drawing.as_ptr() as usize);
    }
    pair[0].put(FAR_ONE, far_one);
    pair[0].put(LOADED, 0x40u8);
    [(0x8C, 1u16), (0x8E, 1), (LEVEL, 1)]
        .into_iter()
        .for_each(|(at, value)| pair[1].put(at, value));
    // SAFETY: a copy of the program.
    let (one, two): (First, Second) = unsafe { (std::mem::transmute(base + 0x262_8250), std::mem::transmute(base + 0x4E6_9E70)) };
    // All there by distance, and in sight, in the frame before too.
    let seen = [255u64 | 1 << 8, 4];
    (0..24)
        .map(|_| {
            // SAFETY: the program's word for this frame, as the code that is changed writes it.
            unsafe { ((base + 0x9DF_7330) as *mut u32).write(((base + MASK.0 + 6) as *const u32).read_unaligned()) };
            for thing in pair.iter_mut().rev() {
                let it = thing.at();
                one(it, seen.as_ptr(), 1, 0, 0, 1, 0);
            }
            for thing in &mut pair {
                let it = thing.at();
                two(it, seen.as_ptr(), 0, 0, 0);
            }
            (pair[0].opacity(), pair[1].opacity())
        })
        .collect()
}

/// With the engine's own functions, as they are and with the two numbers changed.
#[test]
#[ignore = "needs the retail image (TEQUILA_TEST_PROGRAM)"]
fn retail_house_fades_in_over_its_coarse_model_without_a_gap() {
    let base = lay_out().base;
    // The camera has not jumped.
    // SAFETY: the camera continuity flag in the test copy.
    unsafe { ((base + 0x9DF_7334) as *mut u8).write(1) };
    let engines = film(base);
    assert_eq!(engines[0].0, 255, "the engine by itself: at once: {engines:?}");
    // SAFETY: the program's copy, of which nothing runs.
    unsafe { install(image::BUILD, base) }.unwrap();
    let ours = film(base);
    if !wanted(std::env::var("LARP_FADE_IN").ok().as_deref()) {
        assert_eq!(ours, engines);
        assert!(image::matches(base, MASK.0, MASK.1) && image::matches(base, STEP.0, STEP.1));
        return;
    }
    let near: Vec<u8> = ours.iter().map(|f| f.0).collect();
    assert_eq!(near[..15], std::array::from_fn::<u8, 15, _>(|i| (i as u8 + 1) * 17), "{ours:?}");
    assert!(near[15..].iter().all(|&n| n == 255), "{ours:?}");
    assert!(
        ours[..14].iter().all(|f| f.1 == 255 || f.0.saturating_add(f.1) == 255),
        "nothing is missing while it comes: {ours:?}"
    );
    assert_eq!(ours[23], (255, 0), "then the house alone");
}
