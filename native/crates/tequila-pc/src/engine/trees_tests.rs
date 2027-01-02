use super::*;

#[test]
fn primary_tree_keys_only() {
    let keys = &tree_keys::TREES;
    assert_eq!(keys.len(), 403);
    assert!(keys.windows(2).all(|a| a[0] < a[1]));
    for key in [0xd54aaff52fb779d4, 0x180d045c67d3186b, 0x864a2d1a6219793f] {
        assert!(keys.binary_search(&key).is_ok());
    }
    for proxy in [0xa8d4a1bce1a05953, 0x2d44c0310b64cae6, 0x654053d6ee2187c9] {
        assert!(keys.binary_search(&proxy).is_err());
    }
}

#[test]
fn finite_ends_preserve_high_when_doubling_would_fail() {
    for (end, high, ultra) in [
        (9998.0, 1.5, 2.0),
        (91.0, 1.5, 2.0),
        (90.0, 1.5, 1.5),
        (80.0, 1.5, 1.5),
        (67.5, 1.0, 1.0),
        (40.0, 1.0, 1.0),
        (f32::NAN, 1.0, 1.0),
        (f32::INFINITY, 1.0, 1.0),
    ] {
        let d = [18.0, 30.0, 45.0, end];
        assert_eq!(best_fit(&d, 3, 1.0), 1.0);
        assert_eq!(best_fit(&d, 3, 1.5), high);
        assert_eq!(best_fit(&d, 3, 2.0), ultra);
    }
    assert_eq!(best_fit(&[10.0, 17.0, 0.0, 0.0], 1, 2.0), 1.5);
    assert_eq!(best_fit(&[10.0, 20.0, 30.0, 0.0], 2, 2.0), 1.0);
}

#[test]
fn invalid_inputs_keep_stock() {
    let royal = [18.0, 30.0, 45.0, 9998.0];
    assert_eq!(best_fit(&royal, 0, 2.0), 1.0);
    assert_eq!(best_fit(&royal, 4, 2.0), 1.0);
    assert_eq!(best_fit(&royal, 3, f32::NAN), 1.0);
    assert_eq!(best_fit(&[0.0, 15.0, 30.0, 9998.0], 3, 2.0), 1.0);
    assert_eq!(best_fit(&royal, 3, 1.0), 1.0);
    assert_eq!(best_fit(&royal, 3, 3.0), 1.0);
    assert_eq!(best_fit(&[18.0, 18.0, 45.0, 9998.0], 3, 2.0), 1.0);
    assert_eq!(best_fit(&[18.0, 30.0, 25.0, 9998.0], 3, 2.0), 1.0);
}

#[test]
fn a_lookup_without_a_selector_slot_or_object_keeps_stock() {
    let mesh = [0u8; 0x100];
    let obj = [0u8; 0x200];
    for last in [0, 4, 9] {
        assert_eq!(
            unsafe { factor::<CURRENT>(0, obj.as_ptr(), mesh.as_ptr(), last) },
            1.0
        );
    }
    assert_eq!(
        unsafe { factor::<CURRENT>(0, std::ptr::null(), mesh.as_ptr(), 2) },
        1.0
    );
    assert_eq!(
        unsafe { factor::<CURRENT>(0, obj.as_ptr(), std::ptr::null(), 2) },
        1.0
    );
}

#[test]
fn only_the_retail_build_is_supported() {
    assert!(supported(BUILD));
    assert!(supported(&BUILD.to_ascii_uppercase()));
    assert!(!supported(&"0".repeat(64)));
    assert!(!supported(""));
    assert!(!supported(&BUILD[1..]));
}

#[test]
fn an_image_that_is_not_the_retail_one_is_left_untouched_and_the_hook_stays_inactive() {
    let image = vec![0u8; 0x0770_0000];
    assert!(!unsafe { install_at(image.as_ptr() as usize, 2.0, None, Gap::NotRaised) }.unwrap());
    assert!(image.iter().all(|&b| b == 0));
}

#[test]
fn only_high_and_ultra_extend_reach_by_default() {
    for (quality, expected) in [
        (None, 1.0),
        (Some(0.0), 1.0),
        (Some(1.0), 1.0),
        (Some(2.0), 1.5),
        (Some(3.0), 2.0),
        (Some(4.0), 1.0),
        (Some(f64::NAN), 1.0),
    ] {
        for raw in [None, Some("auto"), Some("3x"), Some("NaN"), Some("")] {
            assert_eq!(initial_reach(quality, raw), expected);
            assert_eq!(multiplier(raw), None);
        }
        for raw in ["0", " off ", "1", "1X", "game", "stock", "false"] {
            assert_eq!(initial_reach(quality, Some(raw)), 1.0);
        }
        for (raw, times) in [(" 1.5x ", 1.5), ("1.5", 1.5), ("2X", 2.0), ("2", 2.0)] {
            assert_eq!(initial_reach(quality, Some(raw)), times);
        }
    }
}

#[test]
fn handoff_uses_the_verified_constants_and_only_extended_reach_hooks_the_map() {
    let target =
        |code: [u8; 8]| HANDOFF + 8 + u32::from_le_bytes(code[4..].try_into().unwrap()) as usize;
    assert_eq!(target(STOCK), CURRENT);
    for (times, at) in [(1.0, ONE), (1.5, QUALITIES + 8), (2.0, QUALITIES + 12)] {
        assert_eq!(&handoff(times)[..4], &STOCK[..4]);
        assert_eq!(target(handoff(times)), at);
        let plan = edits(0, times, None);
        assert_eq!(plan.len(), if times == 1.0 { 9 } else { 15 });
        for rva in [
            0x0529_0a8d,
            0x00a5_de36,
            0x0620_8230,
            0x023d_0d35,
            0x0556_436d,
            0x035a_4132,
        ] {
            assert_eq!(plan.iter().any(|e| e.original().0 == rva), times > 1.0);
        }
    }
}

#[test]
fn truncated_map_distances_round_outward_and_never_wrap() {
    let at = |m, k| extended(m, k, 0.0, 0.0);
    assert_eq!(
        [
            at(112, 1.0),
            at(112, 1.5),
            at(80, 1.5),
            at(80, 2.0),
            at(0, 1.5)
        ],
        [112, 170, 122, 162, 2]
    );
    for end in 20..700 {
        for times in [1.5, 2.0] {
            assert!(at(end, times) as f32 >= (end as f32 + 0.999) * times);
        }
    }
    assert_eq!(extended(u32::MAX, 2.0, 60.0, 15.0), u32::MAX);
    assert_eq!(extended(60, 1.5, f32::NAN, 15.0), 92);
    assert_eq!(extended(60, 1.5, 60.0, f32::INFINITY), 92);
    assert_eq!(extended(42, 1.0, 60.0, 30.0), 42);
    assert_eq!(extended(42, 1.5, 60.0, 30.0), 112);
}

#[test]
fn no_gap_from_a_small_palm_to_a_large_tree_at_any_fade_width() {
    // Sample the near fade and the far batch's per-tree and sphere thresholds
    // every 25 cm, including instances smaller than the species' nominal size.
    let part = |v: f32| v.clamp(0.0, 1.0);
    for times in [1.5f32, 2.0] {
        for start in (20..=200).step_by(5) {
            let begins = start as f32;
            for size in [0.7f32, 1.0, 1.04, 1.11, 1.2, 1.25, 1.35, 1.43] {
                let written = begins * size;
                let far = written * times;
                for radius in [1.0f32, 5.0, 8.0, 10.0, 13.0, 16.0, 22.0, 30.0] {
                    let end = extended(written as u32, times, begins, radius) as f32;
                    assert!(end >= far);
                    for width in [5.0, 10.0, 15.0] {
                        let threshold = size.max(1.0) * (begins * times - width);
                        // Outside this interval one side is already whole.
                        for quarter in 0..=80 {
                            let d = end + quarter as f32 * 0.25;
                            let mesh = part((end + 20.0 - d) / 20.0);
                            let photo = part((d - far) / 20.0) * part((d - threshold) / width);
                            assert!(mesh + photo >= 0.9999);
                            let sphere = part((d - radius - threshold) / width);
                            assert!(mesh.max(sphere) >= 0.4999);
                        }
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "needs retail 1.0.2.1 in TEQUILA_TEST_PROGRAM"]
fn retail_preflight_rollback_and_install() {
    let laid = super::super::program_tests::lay_out();
    let base = laid.base;
    assert_eq!(laid.info.size_of_image as usize, image::BYTES);
    let plan = edits(base, 2.0, None);
    let pristine = || assert_eq!(mismatch(base, 2.0, &plan), None);
    pristine();
    // SAFETY: this relocated copy is private to the test. No title thread runs.
    unsafe {
        for at in GUARDS
            .iter()
            .chain(REACH_GUARDS)
            .map(|g| g.0)
            .chain(NEIGHBORS.iter().map(|g| g.0))
            .chain(plan.iter().map(|e| e.original().0))
        {
            let byte = (base + at) as *mut u8;
            *byte ^= 1;
            assert_eq!(mismatch(base, 2.0, &plan), Some(at));
            assert!(!apply_all(base, 2.0, &plan, |_| panic!("write after mismatch")).unwrap());
            *byte ^= 1;
        }
        for failed in &plan {
            let mut hit = false;
            let ok = apply_all(base, 2.0, &plan, |edit| {
                edit.apply(base)?;
                if edit.original().0 == failed.original().0 {
                    hit = true;
                    return Err("injected failure after write".into());
                }
                Ok(())
            })
            .unwrap();
            assert!(hit && !ok);
            pristine();
        }
        assert!(!apply_all(base, 2.0, &plan, |_| Ok(())).unwrap());
        pristine();
        // A call can change yet still point to the wrong hook.
        assert!(
            !apply_all(base, 2.0, &plan, |edit| {
                let Edit::Call(at, old, _) = *edit else {
                    panic!("wrong call passed readback")
                };
                larp_loader::call_site(base + at, &old, base + GROUP).unwrap();
                Ok(())
            })
            .unwrap()
        );
        pristine();
        // Check the stock and High plans with the same relocated retail bytes.
        for (times, detail) in [(1.0, Some(1.0)), (1.0, None), (1.5, Some(2.0))] {
            let changes = edits(base, times, detail);
            assert!(install_at(base, times, detail, Gap::NotRaised).unwrap());
            assert!(changes.iter().all(|edit| edit.installed(base)));
            if times == 1.0 {
                assert!(image::matches(
                    base,
                    0x035a_4132,
                    &[0xff, 0x90, 0x78, 1, 0, 0]
                ));
                assert!(image::matches(
                    base,
                    0x0556_436d,
                    &[0xe8, 0xde, 0x2e, 0x90, 0xff]
                ));
            }
            for edit in changes.iter().rev() {
                let (at, bytes) = edit.original();
                SavedPatch {
                    addr: base + at,
                    orig: bytes.to_vec(),
                }
                .restore()
                .unwrap();
            }
            pristine();
        }
        assert!(install_at(base, 2.0, None, Gap::NotRaised).unwrap());
        assert!(plan.iter().all(|e| e.installed(base)));
        assert!(image::matches(base, HANDOFF, &handoff(2.0)));
        assert!(!install_at(base, 1.5, None, Gap::NotRaised).unwrap());
        assert!(plan.iter().all(|e| e.installed(base)));
        // The separate Tequila fade patch must still match after the batch call changes.
        assert!(
            super::super::tree_fade::install(BUILD, base)
                || std::env::var_os("LARP_TREE_FADE").is_some()
        );
        callbacks(base);
    }
}

// Stand-ins for the retail callees. Only the installed relays and Rust code
// run, with the same argument locations and record layouts as in the image.
const PALM: u32 = 0x1234;
const ENDS: [f32; 4] = [18.0, 30.0, 45.0, 9998.0];

extern "win64" fn lookup(model: u32) -> u32 {
    if model & MODEL_MASK == PALM {
        0
    } else {
        u32::MAX
    }
}

unsafe extern "win64" fn register(entity: *mut u8) {
    // Record which per-tree distance registration sees.
    unsafe {
        entity
            .add(0xec)
            .cast::<u32>()
            .write_unaligned(field(entity, EACH))
    };
}

unsafe extern "win64" fn init(entity: *mut u8, _: Ptr, _: Ptr, level: u32, end: usize) {
    unsafe {
        entity
            .add(LEVEL)
            .cast::<u16>()
            .write_unaligned(level as u16);
        entity.add(END).cast::<u16>().write_unaligned(end as u16);
    }
}

unsafe extern "win64" fn bind(entity: *mut u8, distance: f32, parent: *mut u8, number: u16) {
    if !entity.is_null() {
        unsafe {
            entity
                .add(END)
                .cast::<u16>()
                .write_unaligned(distance as u16);
            entity.add(0x92).cast::<u16>().write_unaligned(number);
            if !parent.is_null() {
                parent
                    .add(0x8a)
                    .cast::<u16>()
                    .write_unaligned(distance as u16);
            }
        }
    }
}

unsafe extern "win64" fn fill(_: Ptr, out: *mut f32) -> *mut f32 {
    unsafe {
        out.cast::<[f32; 4]>()
            .write_unaligned([275.0, 295.0, 20.0, 1.25])
    };
    out
}

extern "win64" fn frame_factor() -> f32 {
    2.5
}

unsafe extern "win64" fn steps(_: Ptr, out: *mut f32, _: *mut f32) -> u32 {
    unsafe { out.cast::<[f32; 4]>().write_unaligned(ENDS) };
    3
}

#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn choose(
    index: *mut u32,
    _: *mut i32,
    _: Ptr,
    _: u32,
    _: u32,
    last: u32,
    distance: f32,
    _: u32,
    _: u8,
    scale: f32,
) {
    let i = ENDS[..last as usize].partition_point(|&end| end * scale <= distance);
    unsafe { index.write(i as u32) };
}

// All models intersected by a broad tree from 20 to 50 metres.
unsafe extern "win64" fn span(_: Ptr, _: Ptr, _: Ptr, scale: f32, bits: *mut u16) {
    let mut mask = 0;
    let mut start = 0.0;
    for (i, end) in ENDS.into_iter().enumerate() {
        if start <= 50.0 && end * scale > 20.0 {
            mask |= 1 << i;
        }
        start = end * scale;
    }
    unsafe { bits.write(mask) };
}

unsafe fn callbacks(base: usize) {
    use crate::title::{get, put};
    // SAFETY: each replacement is tested against the original prologue, after
    // installation. All pointers below refer to local, live fixture records.
    unsafe {
        for (rva, target) in [
            (LOOKUP, lookup as *const () as usize),
            (GROUP, register as *const () as usize),
            (SINGLE, init as *const () as usize),
            (LINK_WITH_DISTANCE, bind as *const () as usize),
            (IMPOSTER_FACTOR, frame_factor as *const () as usize),
            (BATCH, fill as *const () as usize),
            (SCALAR, choose as *const () as usize),
            (BOUNDS, span as *const () as usize),
            (DRAW, steps as *const () as usize),
            (DRAW_ALT, steps as *const () as usize),
        ] {
            let (_, head) = GUARDS
                .iter()
                .chain(REACH_GUARDS)
                .find(|g| g.0 == rva)
                .unwrap();
            larp_loader::replace(base + rva, head, target).unwrap();
        }
        let branch =
            |at: usize| (base + at + 5).wrapping_add_signed(get::<i32>(base + at + 1) as isize);
        let group: unsafe extern "win64" fn(*mut u8) = std::mem::transmute(branch(0x0529_0a8d));
        type Single = unsafe extern "win64" fn(*mut u8, Ptr, Ptr, u32, usize);
        let direct: Single = std::mem::transmute(branch(0x00a5_de36));
        let slot: Single = get(base + 0x0620_8230);
        let link: unsafe extern "win64" fn(*mut u8, Ptr, *mut u8, u8) =
            std::mem::transmute(branch(0x023d_0d35));
        let batch: unsafe extern "win64" fn(Ptr, *mut f32) -> *mut f32 =
            std::mem::transmute(branch(0x035a_4132));
        let loading: unsafe extern "win64" fn() -> f32 = std::mem::transmute(branch(0x0556_436d));

        let mut row = [0u8; ROW_SIZE];
        let mut archetype = [0u8; 0x80];
        let mut entity = [0u8; 0x200];
        let (row, of, child) = (
            row.as_mut_ptr() as usize,
            archetype.as_mut_ptr() as usize,
            entity.as_mut_ptr() as usize,
        );
        put(base + COUNT, 1u32);
        put(base + ROWS, row);
        put(base + GROUPS, 1u32);
        put(base + MAP, row);
        put(row, PALM);
        put(row + HAS_IMPOSTER, 5u8);
        put(row + BEGINS, 60.0f32);
        put(child + ARCHETYPE, of);
        put(of + MODEL, PALM);

        let grouped = |level: u16, far: u16, each: u32| {
            put(child + LEVEL, level);
            put(child + END, far);
            put(child + EACH, each);
            group(child as *mut u8);
            assert_eq!(get::<u32>(child + 0xec), get::<u32>(child + EACH));
            (get::<u16>(child + END), get::<u32>(child + EACH))
        };
        assert_eq!(grouped(0, 85, 60), (147, 122));
        assert_eq!(grouped(1, 85, 60), (85, 60));
        assert_eq!(grouped(0, 20, u32::MAX), (20, u32::MAX));
        assert_eq!(grouped(0, 60025, 60000), (65535, 65510));
        put(of + 0x40, [0.0f32, 0.0, 44.0]);
        assert_eq!(grouped(0, 85, 60), (161, 136));
        put(of + 0x40, [0.0f32; 3]);
        put(row + HAS_IMPOSTER, 0u8);
        assert_eq!(grouped(0, 85, 60), (85, 60));
        put(row + HAS_IMPOSTER, 5u8);
        put(of + MODEL, PALM + 1);
        assert_eq!(grouped(0, 85, 60), (85, 60));
        put(of + MODEL, PALM);
        put(base + GROUPS, 3u32);
        assert_eq!(grouped(0, 85, 60), (85, 60));
        put(base + GROUPS, 1u32);

        let mut file = [0u8; 0x80];
        let mut parent = [0u8; 0x100];
        let (file, parent) = (file.as_mut_ptr() as usize, parent.as_mut_ptr() as usize);
        put(file + 0x5e, 7u16);
        put(file + 0x60, 140.0f32);
        for make in [direct, slot] {
            for keep in [0, 1] {
                for (level, expected) in [(0, 282u16), (1, 140), (5, 140)] {
                    make(
                        child as *mut u8,
                        std::ptr::null(),
                        std::ptr::null(),
                        level,
                        140,
                    );
                    assert_eq!(get::<u16>(child + END), expected);
                    link(child as *mut u8, file as Ptr, parent as *mut u8, keep);
                    assert_eq!(get::<u16>(child + END), expected);
                    assert_eq!(get::<u16>(parent + 0x8a), expected);
                    assert_eq!(get::<u16>(child + 0x92), 7);
                }
                put(child + LEVEL, 0u16);
                put(child + END, 90u16);
                link(child as *mut u8, file as Ptr, parent as *mut u8, keep);
                assert_eq!(get::<u16>(child + END), if keep == 0 { 140 } else { 90 });
            }
        }
        put(child + END, 282u16);
        put(file + 0x60, 0.0f32);
        put(of + 0x3c, 140.0f32);
        link(child as *mut u8, file as Ptr, parent as *mut u8, 1);
        assert_eq!(get::<u16>(child + END), 282, "archetype fallback");
        put(file + 0x60, 140.0f32);
        link(child as *mut u8, file as Ptr, std::ptr::null_mut(), 0);
        assert_eq!(get::<u16>(child + END), 140);
        link(std::ptr::null_mut(), file as Ptr, std::ptr::null_mut(), 1);

        let mut object = [0u8; 0x400];
        let mut table = [0u8; 0x200];
        let (obj, table) = (object.as_mut_ptr() as usize, table.as_mut_ptr() as usize);
        put(obj, table);
        let four = |method, marks: u8| {
            put(table + BATCH_SLOT, method);
            put(obj + MARKS, marks);
            let mut out = [0.0; 4];
            assert_eq!(batch(obj as Ptr, out.as_mut_ptr()), out.as_mut_ptr());
            out
        };
        assert_eq!(four(base + BATCH, FAR_BATCH), [275.0, 295.0, 20.0, 2.5]);
        assert_eq!(four(base + BATCH, 0), [275.0, 295.0, 20.0, 1.25]);
        assert_eq!(four(fill as *const () as usize, FAR_BATCH)[3], 1.25);
        assert_eq!(
            loading(),
            1.25,
            "late-loaded tree still requests its picture at 1x"
        );

        let mut mesh = [0u8; 0x100];
        let mesh = mesh.as_mut_ptr() as usize;
        put(obj + 8, mesh);
        put(obj + 0x100, PALM);
        put(obj + 0x127, 3u8);
        put(mesh + 0x50, [1usize; 4]);
        put(mesh + 0x70, ENDS);
        put(row + 0x10, 0x180d_045c_67d3_186bu64);
        for (value, which, mask) in [(1.0f32, 3, 0b1110), (1.5, 2, 0b0111), (2.0, 1, 0b0011)] {
            put(base + CURRENT, value);
            let mut index = 4;
            scalar::<CURRENT>(
                &mut index,
                std::ptr::null_mut(),
                mesh as Ptr,
                0,
                0,
                3,
                50.0,
                0,
                0,
                obj as Ptr,
            );
            assert_eq!(index, which);
            for site in [0x04ec_70d1, 0x0557_9b17] {
                let bounds: Bounds = std::mem::transmute(branch(site));
                let mut bits = 0;
                bounds(
                    obj as Ptr,
                    std::ptr::null(),
                    std::ptr::null(),
                    1.0,
                    &mut bits,
                );
                assert_eq!(bits, mask);
            }
        }
        let drawn = |slot: usize| {
            let draw: Draw = get(base + slot);
            let mut out = [0.0; 4];
            assert_eq!(draw(obj as Ptr, out.as_mut_ptr(), std::ptr::null_mut()), 3);
            out
        };
        for slot in [0x0646_d1e8, 0x0646_d858, 0x0646_deb8] {
            for (value, expected) in [
                (1.0f32, ENDS),
                (1.5, [27.0, 45.0, 67.5, 9998.0]),
                (2.0, [36.0, 60.0, 90.0, 9998.0]),
            ] {
                put(base + CURRENT, value);
                assert_eq!(drawn(slot), expected);
                assert_eq!(reach(), 2.0);
            }
        }
        // The explicit distance is independent of both the live quality and reach.
        put(base + CURRENT, 1.0f32);
        for (detail, wanted) in [(1.5f32, 27.0), (2.0, 36.0)] {
            let bytes = edits(base, 1.0, Some(detail))
                .into_iter()
                .find_map(|edit| match edit {
                    Edit::Bytes(0x0646_d1e8, _, bytes) => Some(bytes),
                    _ => None,
                })
                .unwrap();
            let draw: Draw = std::mem::transmute(bytes);
            let mut out = [0.0; 4];
            draw(obj as Ptr, out.as_mut_ptr(), std::ptr::null_mut());
            assert_eq!(out[0], wanted);
        }
        assert_eq!(edits(base, 1.0, Some(1.0)).len(), 1);
        put(base + CURRENT, 2.0f32);
        put(row + 0x10, 0xa8d4_a1bc_e1a0_5953u64);
        assert_eq!(drawn(0x0646_d1e8), ENDS, "a proxy keeps its steps");
        put(base + ROWS, 0usize);
        put(base + MAP, 0usize);
    }
}

#[test]
fn longer_reach_takes_over_from_the_tree_transition_hooks() {
    use super::super::title_code::image::Image;
    extern "win64" fn theirs() -> u32 {
        1
    }
    extern "win64" fn ours() -> u32 {
        2
    }
    let (theirs, ours) = (theirs as *const () as usize, ours as *const () as usize);
    const SITE: usize = 0x0529_0a8d;
    const SLOT: usize = 0x0620_8230;
    let image = Image::new(&[]);
    let base = image.base;
    let edit = |hook| Edit::call(SITE, GROUP, hook);
    let stock = edit(ours).original().1.to_vec();
    image.write(SITE, &stock);
    assert_eq!(edit(ours).after(base, theirs).original().1, &stock[..]);
    // SAFETY: the test's own image, in which nothing runs.
    unsafe {
        edit(theirs).apply(base).unwrap();
        let live = image.read(SITE, 5);
        assert_ne!(live, stock);
        // Code of an unknown writer keeps the retail check.
        assert_eq!(edit(ours).after(base, ours).original().1, &stock[..]);
        let next = edit(ours).after(base, theirs);
        assert_eq!(next.original().1, &live[..]);
        next.apply(base).unwrap();
        assert!(next.installed(base) && !edit(theirs).installed(base));
        larp_loader::patch(base + SITE, &image.read(SITE, 5), next.original().1).unwrap();
        assert!(edit(theirs).installed(base));
    }
    let retail = (base + SINGLE).to_le_bytes();
    let slot = || Edit::Bytes(SLOT, retail, ours.to_le_bytes());
    image.write(SLOT, &retail);
    assert_eq!(slot().after(base, theirs).original().1, &retail[..]);
    image.write(SLOT, &theirs.to_le_bytes());
    assert_eq!(
        slot().after(base, theirs).original().1,
        &theirs.to_le_bytes()[..]
    );
}

#[test]
fn the_gap_switch_goes_before_the_quality_and_only_above_medium_mends_by_itself() {
    let low = [None, Some(0.0), Some(1.0), Some(f64::NAN)];
    let high = [Some(2.0), Some(3.0)];
    for unsaid in [None, Some(""), Some("auto"), Some("2")] {
        for quality in low {
            assert_eq!(
                gap(unsaid, quality),
                Gap::NotRaised,
                "{unsaid:?} {quality:?}"
            );
        }
        for quality in high {
            assert_eq!(gap(unsaid, quality), Gap::Closed, "{unsaid:?} {quality:?}");
        }
    }
    for quality in low.into_iter().chain(high) {
        for off in ["0", " OFF ", "false", "no", "stock", "game"] {
            assert_eq!(gap(Some(off), quality), Gap::TurnedOff, "{off}");
        }
        for on in ["1", " On ", "true", "yes"] {
            assert_eq!(gap(Some(on), quality), Gap::Closed, "{on}");
        }
    }
}

#[test]
fn a_longer_reach_keeps_its_own_start_of_the_pictures_whatever_the_gap_switch_says() {
    let start = |times, gap| {
        plan(0, times, None, gap)
            .iter()
            .find_map(|edit| match edit {
                Edit::Bytes(HANDOFF, old, new) => Some((*old, *new)),
                _ => None,
            })
    };
    for gap in [Gap::Closed, Gap::TurnedOff, Gap::NotRaised] {
        for times in [1.5, 2.0] {
            assert_eq!(start(times, gap), Some((STOCK, handoff(times))), "{gap:?}");
            assert!(whole(times, gap));
        }
    }
    // At the title's reach the whole change closes it at any quality, for one raised during play.
    for gap in [Gap::Closed, Gap::NotRaised] {
        assert_eq!(start(1.0, gap), Some((STOCK, handoff(1.0))), "{gap:?}");
        assert!(whole(1.0, gap));
    }
    assert_eq!(start(1.0, Gap::TurnedOff), None);
    assert!(!whole(1.0, Gap::TurnedOff));
    // The switch takes out nothing else.
    assert_eq!(
        plan(0, 1.0, None, Gap::TurnedOff).len(),
        edits(0, 1.0, None).len() - 1
    );
}

#[test]
fn the_gap_guards_name_the_one_write_and_the_one_read_of_the_factor() {
    let guard = |at| GAP_GUARDS.iter().find(|g| g.0 == at).map(|g| g.1).unwrap();
    // Each is an eight-byte instruction with its distance last.
    let target = |at: usize| {
        let far = i32::from_le_bytes(guard(at)[4..8].try_into().unwrap());
        (at + 8).wrapping_add_signed(far as isize)
    };
    assert_eq!(target(HANDOFF), CURRENT);
    assert_eq!(target(0x05eb_78b8), CURRENT);
    assert_eq!(target(0x00dc_577d), target(IMPOSTER_FACTOR));
    assert_eq!(0x00dc_576b + guard(0x00dc_576b).len(), HANDOFF);
    assert_eq!(
        handoff(1.0),
        [0xc5, 0xfa, 0x59, 0x05, 0x61, 0x17, 0x20, 0x05]
    );
}

fn gap_image() -> super::super::title_code::image::Image {
    let image = super::super::title_code::image::Image::new(&[]);
    for (at, bytes) in GAP_GUARDS {
        image.write(*at, bytes);
    }
    image
}

fn bytes_of(image: &super::super::title_code::image::Image) -> Vec<Vec<u8>> {
    GAP_GUARDS
        .iter()
        .map(|(at, old)| image.read(*at, old.len()))
        .collect()
}

#[test]
fn the_gap_alone_is_mended_only_when_asked_and_only_in_the_title_code() {
    let image = gap_image();
    let base = image.base;
    let stock = bytes_of(&image);
    // SAFETY: the test's own image, in which nothing runs.
    unsafe {
        for gap in [Gap::TurnedOff, Gap::NotRaised] {
            assert_eq!(close_gap(base, gap, |_| panic!("write")), Ok(false));
        }
        for (site, old) in GAP_GUARDS {
            for at in *site..site + old.len() {
                let was = image.read(at, 1)[0];
                image.write(at, &[was ^ 1]);
                let before = bytes_of(&image);
                assert_eq!(
                    close_gap(base, Gap::Closed, |_| panic!("write")),
                    Ok(false),
                    "+{at:#x}"
                );
                assert_eq!(bytes_of(&image), before);
                image.write(at, &[was]);
            }
        }
        // A write that fails halfway, and one that only says it was made, change nothing.
        let half = |_: &Edit| {
            image.write(HANDOFF, &[0xcc; 3]);
            Err("injected".to_owned())
        };
        assert_eq!(close_gap(base, Gap::Closed, half), Ok(false));
        assert_eq!(bytes_of(&image), stock);
        assert_eq!(close_gap(base, Gap::Closed, |_| Ok(())), Ok(false));
        assert_eq!(bytes_of(&image), stock);

        assert_eq!(close_gap(base, Gap::Closed, |e| e.apply(base)), Ok(true));
        assert_eq!(image.read(HANDOFF, 8), handoff(1.0));
        let changed = bytes_of(&image)
            .iter()
            .zip(&stock)
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(changed, 1);
        // Code that is ours already is not the title's.
        assert_eq!(close_gap(base, Gap::Closed, |_| panic!("write")), Ok(false));
    }
}

#[test]
fn a_refused_longer_reach_still_gets_the_gap_mended_alone() {
    // None of the other places of the whole change are there.
    for times in [1.0, 1.5, 2.0] {
        for (gap, closed) in [
            (Gap::Closed, true),
            (Gap::TurnedOff, false),
            (Gap::NotRaised, false),
        ] {
            let image = gap_image();
            // SAFETY: the test's own image, in which nothing runs.
            let done = unsafe { install_or_mend(image.base, times, None, gap) };
            assert_eq!(done, Ok((false, closed)), "{times} {gap:?}");
            let want = if closed { handoff(1.0) } else { STOCK };
            assert_eq!(image.read(HANDOFF, 8), want);
        }
    }
}

#[test]
fn the_whole_change_at_the_titles_reach_closes_the_gap_unless_switched_off() {
    for (gap, closed) in [
        (Gap::Closed, true),
        (Gap::NotRaised, true),
        (Gap::TurnedOff, false),
    ] {
        let image = gap_image();
        let base = image.base;
        for (at, bytes) in GUARDS {
            image.write(*at, bytes);
        }
        for &(at, target) in NEIGHBORS {
            image.write(at, &(base + target).to_le_bytes());
        }
        // SAFETY: the test's own image, in which nothing runs.
        let done = unsafe { install_or_mend(base, 1.0, Some(1.0), gap) };
        assert_eq!(done, Ok((true, closed)), "{gap:?}");
        let want = if closed { handoff(1.0) } else { STOCK };
        assert_eq!(image.read(HANDOFF, 8), want);
    }
}
