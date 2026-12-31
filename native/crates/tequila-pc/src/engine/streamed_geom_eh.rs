//! Hand the streamer's direct chunks to Native as one list.
//!
//! EngineHook's streamed_chunks::install::chunk_map_alloc identifies the map
//! before the title splits it into single-chunk asks. The existing Native
//! pager accepts that very layout. Keep the real CPU addresses at buffer
//! +0x18, including those used by the geometry readers. EngineHook's tokens
//! and geometry_reads stubs require a different GPU storage and readback path.
//!
//! Map site and layout from EngineHook dfd0ad8 (GPL-3.0-or-later).

use std::sync::atomic::{
    AtomicU64, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};

use super::{image, patch_pair};
use crate::title::get;

const SWITCH: &str = "LARP_STREAMED_GEOM_EH";
const TAKE: (usize, [u8; 5]) = (0x259_131F, [0xE8, 0xBC, 0x2E, 0xA8, 0x02]);
const GIVE: (usize, [u8; 5]) = (0x259_1221, [0xE8, 0x1A, 0xD8, 0x9F, 0x02]);
const TAKE_MAP: usize = 0x501_41E0;
const GIVE_MAP: usize = 0x4F8_EA40;
const TAKE_LIST: usize = 0x501_4370;
const GIVE_LIST: usize = 0x4F8_EBA0;
const TAKE_METHOD: usize = 0x501_43F0;
const GIVE_METHOD: usize = 0x4F8_EC10;
static BASE: AtomicUsize = AtomicUsize::new(0);

// The two original callees, the list wrappers' count and flush tests,
// and their default methods' tail jumps to system::streamed.
#[rustfmt::skip]
const CHECKS: &[(usize, &[u8])] = &[
    (TAKE_MAP, &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54]),
    (GIVE_MAP, &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53]),
    (TAKE_LIST, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x0F, 0xB6, 0x01, 0x0F, 0xB6, 0x79, 0x01, 0x48, 0x89, 0xCE,
        0x8B, 0x0D, 0x2E, 0x9D, 0xC2, 0x04, 0x01, 0xC7, 0x01, 0xF9, 0x3B, 0x0D, 0x28, 0x9D, 0xC2, 0x04, 0x73, 0x3D]),
    (GIVE_LIST, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x0F, 0xB6, 0x01, 0x0F, 0xB6, 0x79, 0x01, 0x48, 0x89, 0xCE,
        0x8B, 0x0D, 0xFE, 0xF4, 0xCA, 0x04, 0x01, 0xC7, 0x01, 0xF9, 0x3B, 0x0D, 0xF8, 0xF4, 0xCA, 0x04, 0x73, 0x37]),
    (TAKE_METHOD, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x4C, 0x89, 0xC6, 0x48, 0x89, 0xD7, 0xE8, 0x3F, 0xA8, 0xF7, 0xFF,
        0x48, 0x83, 0xC7, 0x38, 0x48, 0x89, 0xF2, 0x48, 0x89, 0xF9, 0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xE9, 0x2A, 0x82, 0x13, 0xFB]),
    (GIVE_METHOD, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x4C, 0x89, 0xC6, 0x48, 0x89, 0xD7, 0xE8, 0x1F, 0x00, 0x00, 0x00,
        0x48, 0x83, 0xC7, 0x38, 0x48, 0x89, 0xF2, 0x48, 0x89, 0xF9, 0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xE9, 0x0A, 0x01, 0x00, 0x00]),
];

/// # Safety
/// The title image is mapped at base and no title thread has started.
pub(super) unsafe fn install(hash: &str, base: usize) -> Result<(), String> {
    if !super::enabled(SWITCH) {
        return Ok(());
    }
    if hash != image::BUILD
        || base == 0
        || !CHECKS
            .iter()
            .all(|&(at, code)| image::matches(base, at, code))
    {
        tracing::warn!("streamed chunks: unknown pager, leaving the map calls alone");
        return Ok(());
    }
    BASE.store(base, Release);
    // SAFETY: both direct calls are verified before the first write. The original
    // functions remain available for the slab, split maps and failed asks.
    unsafe {
        patch_pair::apply(
            base,
            "streamed chunks in one list",
            [(TAKE.0, &TAKE.1), (GIVE.0, &GIVE.1)],
            |i, at, _| {
                let (bytes, hook) = if i == 0 {
                    (&TAKE.1, take as *const ())
                } else {
                    (&GIVE.1, give as *const ())
                };
                larp_loader::call_site(at, bytes, hook as usize).map_err(|e| e.to_string())
            },
        )
    }
}

const MAX_CHUNKS: usize = 4;
const PAGE: u64 = 64 << 10;
const USED: usize = 0x98D_26D8;
const BUDGET: usize = 0x9C3_E060;
const CURRENT: usize = 0x9C3_E090;
const ISSUED: usize = 0x9C3_E0B4;
const LIMIT: usize = 0x9C3_E0B8;

/// As in the title's slab test (+F7BD0), one small chunk makes the *whole*
/// map the manager's job. A page count at +2 means a partial return.
unsafe fn direct(map: usize, returning: bool) -> Option<(usize, u64)> {
    // SAFETY: a live resource map from the streaming pass.
    let header = unsafe { get::<u32>(map) };
    let n = (header as u8 as usize) + ((header >> 8) as u8 as usize);
    if header >> 16 != 0 || !(2..=MAX_CHUNKS).contains(&n) {
        return None;
    }
    let mut charge = 0;
    for i in 0..n {
        // SAFETY: size of a listed 24-byte entry after the 16-byte header.
        let bytes = unsafe { get::<u64>(map + 32 + 24 * i) };
        if !(0x801..=u32::MAX as u64).contains(&bytes) {
            return None;
        }
        charge += bytes.next_multiple_of(PAGE);
        if returning {
            // SAFETY: only read a destination when the title is done with it.
            let address = unsafe { get::<u64>(map + 24 + 24 * i) };
            if address == 0 || !address.is_multiple_of(4096) {
                return None;
            }
        }
    }
    Some((n, charge))
}

/// Keep the title's flush point and count. Only group entries on an already
/// open queue using the Native list method. The streaming pass owns this queue.
unsafe fn fits(base: usize, n: usize, slot: usize, method: usize) -> bool {
    // SAFETY: these are the globals and live queue used by the two list
    // wrappers. Neither can rotate the queue until the flush threshold.
    unsafe {
        let queue = get::<usize>(base + CURRENT);
        if queue == 0 || get::<u32>(base + LIMIT).saturating_sub(get(base + ISSUED)) <= n as u32 {
            return false;
        }
        let device = get::<usize>(queue + 0x10);
        if device == 0 {
            return false;
        }
        let table = get::<usize>(device);
        table != 0 && get::<usize>(table + slot) == base + method
    }
}

type TakeMap = unsafe extern "system" fn(usize, usize, usize) -> u8;
type GiveMap = unsafe extern "system" fn(usize, usize);
type TakeList = unsafe extern "system" fn(usize) -> u8;
type GiveList = unsafe extern "system" fn(usize);

unsafe extern "system" fn take(manager: usize, map: usize, slab: usize) -> u8 {
    let base = BASE.load(Acquire);
    // SAFETY: the title passes its private map and slab result to the
    // verified call. Only a slab allocation can modify that result.
    unsafe {
        if let Some((n, charge)) = direct(map, false)
            && fits(base, n, 0x268, TAKE_METHOD)
        {
            // Avoid an extra failed ask under pressure. Allow a whole page
            // even for a shared chunk. The pool checks the real charge.
            let used = AtomicU64::from_ptr((base + USED) as *mut u64).load(Relaxed);
            let budget = AtomicU64::from_ptr((base + BUDGET) as *mut u64).load(Relaxed);
            let list: TakeList = std::mem::transmute(base + TAKE_LIST);
            if charge <= budget.saturating_sub(used) && list(map) != 0 {
                return 1;
            }
            // On failure the pool undid every reservation. The original
            // loop overwrites *all* destinations before it can release any.
        }
        let original: TakeMap = std::mem::transmute(base + TAKE_MAP);
        original(manager, map, slab)
    }
}

unsafe extern "system" fn give(manager: usize, map: usize) {
    let base = BASE.load(Acquire);
    // SAFETY: as in take, with the map still owned by the streamer's release pass.
    unsafe {
        if let Some((n, _)) = direct(map, true)
            && fits(base, n, 0x270, GIVE_METHOD)
        {
            // The title gives them back last first. Preserve that order for
            // renderer notifications and the kept-page FIFO. With no kept
            // prefix, Native only uses the total count, addresses and sizes.
            let mut back = [0u64; 2 + 3 * MAX_CHUNKS];
            back[0] = n as u64;
            for i in 0..n {
                let entry = map + 16 + (n - 1 - i) * 24;
                back[3 + i * 3] = get(entry + 8);
                back[4 + i * 3] = get(entry + 16);
            }
            let list: GiveList = std::mem::transmute(base + GIVE_LIST);
            return list(back.as_mut_ptr() as usize);
        }
        let original: GiveMap = std::mem::transmute(base + GIVE_MAP);
        original(manager, map);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;
    use std::cell::Cell;

    type Map = [u64; 14];

    fn map(a: u8, b: u8) -> Map {
        let mut m = [0; 14];
        m[0] = u64::from(a) | u64::from(b) << 8;
        for i in 0..4 {
            m[2 + 3 * i] = 7 + i as u64;
            m[3 + 3 * i] = 0x10000 * (1 + i as u64);
            m[4 + 3 * i] = [2049, 61441, 61442, 65537][i];
        }
        m
    }

    #[test]
    fn only_complete_direct_maps_are_grouped() {
        for a in 0..=5 {
            for b in 0..=5 {
                let mut m = map(a, b);
                let n = usize::from(a + b);
                // SAFETY: a complete local map. Excess counts must be rejected before reading entries.
                let check = |m: &Map, back| unsafe { direct(m.as_ptr() as usize, back) };
                let expected = (2..=4)
                    .contains(&n)
                    .then_some((n, (n as u64 + u64::from(n == 4)) * PAGE));
                for back in [false, true] {
                    assert_eq!(check(&m, back), expected);
                    for i in 0..n.min(4) {
                        for size in [0, 1, 2048, u64::MAX] {
                            let mut small = m;
                            small[4 + 3 * i] = size;
                            assert_eq!(check(&small, back), None);
                        }
                        for address in [0, 0x10010] {
                            let mut partial = m;
                            partial[3 + 3 * i] = address;
                            assert_eq!(check(&partial, back), if back { None } else { expected });
                        }
                    }
                }
                m[0] |= 1 << 16;
                assert_eq!(check(&m, true), None);
                assert_eq!(check(&m, false), None);
            }
        }
    }

    #[test]
    fn the_calls_and_list_methods_reach_the_expected_functions() {
        let target = |at: usize, bytes: &[u8]| {
            (at + 5)
                .wrapping_add_signed(i32::from_le_bytes(bytes[1..5].try_into().unwrap()) as isize)
        };
        assert_eq!(target(TAKE.0, &TAKE.1), TAKE_MAP);
        assert_eq!(target(GIVE.0, &GIVE.1), GIVE_MAP);
        for (method, pager) in [(TAKE_METHOD, 0x14_C640), (GIVE_METHOD, 0x4F8_ED40)] {
            let &(at, bytes) = CHECKS.iter().find(|(at, _)| *at == method).unwrap();
            assert_eq!(bytes[0x21], 0xE9);
            assert_eq!(target(at + 0x21, &bytes[0x21..]), pager);
        }
    }

    thread_local! {
        static RETURNED: Cell<Map> = const { Cell::new([0; 14]) };
        static REFUSE: Cell<bool> = const { Cell::new(false) };
    }

    unsafe extern "system" fn take_list(map: usize) -> u8 {
        // SAFETY: the four-entry test map. A failed list may have written some destinations.
        unsafe {
            let m = &mut *(map as *mut Map);
            m[3] = 0x50000;
            if REFUSE.get() {
                return 0;
            }
            m[1] = m[3];
            1
        }
    }

    unsafe extern "system" fn take_map(manager: usize, map: usize, slab: usize) -> u8 {
        // SAFETY: this original-call stand-in receives the test's result byte and map.
        unsafe {
            *(slab as *mut u8) = manager as u8;
            (*(map as *mut Map))[3] = 0xA0000;
        }
        0
    }

    unsafe extern "system" fn give_list(list: usize) {
        // SAFETY: the local return list made by give.
        RETURNED.set(unsafe { *(list as *const Map) });
    }

    unsafe extern "system" fn give_map(manager: usize, _: usize) {
        RETURNED.set([manager as u64; 14]);
    }

    #[test]
    fn direct_lists_keep_queue_boundaries_fallback_and_reverse_return_order() {
        let image = Image::new(&[]);
        let base = image.base;
        let mut queue = [0usize; 3];
        let mut methods = [0usize; 79];
        methods[0x268 / 8] = base + TAKE_METHOD;
        methods[0x270 / 8] = base + GIVE_METHOD;
        let device = methods.as_ptr() as usize;
        queue[2] = &raw const device as usize;
        image.write(CURRENT, &(queue.as_ptr() as usize).to_le_bytes());
        image.write(ISSUED, &5u32.to_le_bytes());
        image.write(LIMIT, &10u32.to_le_bytes());
        image.write(USED, &PAGE.to_le_bytes());
        image.write(BUDGET, &(6 * PAGE).to_le_bytes());
        // Only these four stubs run. No title code is needed.
        for (rva, hook) in [
            (TAKE_LIST, take_list as *const ()),
            (TAKE_MAP, take_map as *const ()),
            (GIVE_LIST, give_list as *const ()),
            (GIVE_MAP, give_map as *const ()),
        ] {
            image.write(rva, &[0x90; 5]);
            // SAFETY: private test image and functions with the respective signatures.
            unsafe { larp_loader::replace(base + rva, &[0x90; 5], hook as usize) }.unwrap();
        }
        let saved = BASE.swap(base, Release);
        let mut m = map(2, 2);
        let mut slab = 77u8;
        let ask = |m: &mut Map, slab: &mut u8| {
            // SAFETY: a live test map with a result byte and the test pager installed above.
            unsafe { take(13, m.as_mut_ptr() as usize, slab as *mut u8 as usize) }
        };
        assert_eq!(ask(&mut m, &mut slab), 1);
        assert_eq!((m[1], m[3], slab), (0x50000, 0x50000, 77));
        let before = m;
        // SAFETY: the same private test map.
        unsafe { give(17, m.as_mut_ptr() as usize) };
        let returned = RETURNED.get();
        assert_eq!(returned[0], 4);
        for i in 0..4 {
            assert_eq!(
                returned[3 + 3 * i..5 + 3 * i],
                before[12 - 3 * i..14 - 3 * i]
            );
        }
        assert_eq!(before, m);

        REFUSE.set(true);
        assert_eq!(ask(&mut m, &mut slab), 0);
        assert_eq!((m[3], slab), (0xA0000, 13));
        REFUSE.set(false);
        image.write(BUDGET, &(6 * PAGE - 1).to_le_bytes());
        assert_eq!(ask(&mut m, &mut slab), 0);
        image.write(BUDGET, &(6 * PAGE).to_le_bytes());
        image.write(LIMIT, &9u32.to_le_bytes());
        assert_eq!(ask(&mut m, &mut slab), 0);
        // SAFETY: still the same map. A flush on the last entry must go to the original too.
        unsafe { give(17, m.as_mut_ptr() as usize) };
        assert_eq!(RETURNED.get(), [17; 14]);
        image.write(LIMIT, &10u32.to_le_bytes());
        methods[0x268 / 8] = 0;
        assert_eq!(ask(&mut m, &mut slab), 0);
        methods[0x268 / 8] = base + TAKE_METHOD;
        image.write(CURRENT, &0usize.to_le_bytes());
        assert_eq!(ask(&mut m, &mut slab), 0);
        std::hint::black_box(methods);
        BASE.store(saved, Release);
    }

    #[test]
    #[ignore = "needs TEQUILA_TEST_PROGRAM, only maps the file"]
    fn verified_retail_pair_honors_the_switch_and_refuses_a_partial_match() {
        let image = crate::engine::program_tests::lay_out();
        let base = image.base;
        let same = |(rva, bytes): (usize, [u8; 5])| image::matches(base, rva, &bytes);
        assert!(same(TAKE) && same(GIVE));
        // SAFETY: private, verified image, never run. Change only the test's second site.
        unsafe {
            let byte = (base + GIVE.0) as *mut u8;
            byte.write(0x90);
            install(image::BUILD, base).unwrap();
            assert!(same(TAKE));
            byte.write(GIVE.1[0]);
            install(image::BUILD, base).unwrap();
        }
        for site in [TAKE, GIVE] {
            assert_eq!(same(site), !super::super::enabled(SWITCH));
        }
    }
}
