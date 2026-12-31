//! Tests adapted from LarpSandwich Native by MochaMishu, tree_change_tests.rs and
//! trees_tests.rs (GPL-3.0-or-later). No running game or graphics device required.
use super::super::title_code::image::Image;
use super::*;

fn young(fading: bool, since: u16) -> Young {
    Young { fading, since }
}

// CS_Prop_BatchNoCull (fdd56d97a806bcca), single model with an individual bit.
fn shown(distance: f32, half: u16, width: f32) -> f32 {
    let sign = if half >> 15 == 0 { 1.0 } else { -1.0 };
    let exp = i32::from((half >> 10) & 31);
    let frac = f32::from(half & 1023) / 1024.0;
    let start = if exp == 0 {
        0.0
    } else {
        sign * (1.0 + frac) * 2f32.powi(exp - 15)
    };
    (2.0 * (distance - start) / width).clamp(0.0, 1.0)
}

#[test]
fn late_arrival_holds_until_the_model_is_solid() {
    let mut state = young(false, 100);
    for now in 101..120 {
        state = state.next(now, false, 255).unwrap();
        assert_eq!(state, young(false, now));
    }
    assert_eq!(state.part(120), Some(0.5 / 12.0)); // batch first
    for age in 0..=12 {
        let now = 120 + age;
        state = state.next(now, true, 255).unwrap();
        assert_eq!(state, young(true, 120));
        assert_eq!(state.part(now), Some(f32::from((age + 1).min(12)) / 24.0));
        assert_eq!(state.next(now, true, 255), Some(state)); // repeated pass
    }
    assert_eq!(state.next(133, true, 255), None);
    assert_eq!(state.part(133), None);
}

#[test]
fn offscreen_and_out_of_range_models_do_not_replay_the_fade() {
    let new = young(false, 100);
    assert_eq!(new.next(104, true, 1), Some(young(true, 104)));
    assert_eq!(new.next(105, true, 255), None);
    assert_eq!(new.next(101, true, 0), None);
    assert_eq!(new.part(105), None);
    assert_eq!(young(true, 100).next(500, true, 255), None);
    assert_eq!(young(true, 100).part(500), None);
}

#[test]
fn frame_wrap_and_slot_collisions_preserve_identity() {
    let new = young(false, u16::MAX);
    let active = young(true, u16::MAX - 1);
    assert_eq!(new.next(1, true, 200), Some(young(true, 1)));
    assert_eq!(active.next(5, true, 200), Some(active));
    assert_eq!(active.part(u16::MAX), Some(1.0 / 12.0));
    let a = 0x7fff_1234_5670usize as Ptr;
    let b = (1usize..100_000)
        .map(|i| (i * 16) as Ptr)
        .find(|&b| std::ptr::eq(slot(a), slot(b)))
        .unwrap();
    for y in [young(false, 0), new, active] {
        assert_eq!(unpack(a, pack(a, y)), Some(y));
        assert_eq!(unpack(b, pack(a, y)), None);
        assert_eq!(unpack(a, pack(b, y)), None);
    }
    assert_eq!(unpack(a, 0), None);
}

#[test]
fn half_distance_tracks_the_requested_opacity_across_the_band() {
    assert_eq!(written(0.0, 0.0), 0);
    assert_eq!(written(1.0, 0.0), 0x3c00);
    assert_eq!(written(0.0, 2.0 / LONG), 0xc000);
    assert_eq!(written(1e9, 0.0), 0x7bff);
    for end in [40.0, 92.0, 212.0, 400.0] {
        for step in 0..=80 {
            let distance = end + step as f32 / 4.0;
            let part = (end + 20.0 - distance) / 20.0;
            let cpu = (255.0 * part) as u8;
            let encoded = written(distance, f32::from(cpu) / 255.0);
            assert!((shown(distance, encoded, LONG) - (2.0 * part).min(1.0)).abs() < 0.01);
        }
        for age in 0..=STEPS {
            let part = young(true, 0).part(age).unwrap();
            for distance in [2.0, end * 0.5, end] {
                let encoded = written(distance, part);
                assert!((shown(distance, encoded, LONG) - 2.0 * part).abs() < 0.001);
            }
        }
    }
    assert_eq!(shown(100.0, written(100.0, 0.3), 20.0), 1.0);
}

#[repr(align(16))]
struct Bytes<const N: usize>([u8; N]);

impl<const N: usize> Bytes<N> {
    fn at(&mut self) -> *mut u8 {
        self.0.as_mut_ptr()
    }

    fn put<T: Copy>(&mut self, offset: usize, value: T) {
        assert!(offset + size_of::<T>() <= N);
        unsafe { self.at().add(offset).cast::<T>().write_unaligned(value) }
    }

    fn get<T: Copy>(&self, offset: usize) -> T {
        assert!(offset + size_of::<T>() <= N);
        unsafe { field(self.0.as_ptr(), offset) }
    }
}

#[test]
fn large_trees_extend_the_member_and_preserve_group_extent() {
    assert_eq!(
        [0.0, 8.0, 8.01, 15.0, 50.0, f32::NAN, f32::INFINITY].map(late),
        [0, 0, 1, 7, 40, 0, 0]
    );
    let mut tree = Bytes([0; 0x200]);
    tree.put(entity::END, 85u16);
    tree.put(entity::MEMBER_END, 60u32);
    unsafe { extend(tree.at(), true, 60.0, 15.0) };
    assert_eq!(tree.get::<u16>(entity::END), 92);
    assert_eq!(tree.get::<u32>(entity::MEMBER_END), 67);
    tree.put(entity::END, 42u16);
    unsafe { extend(tree.at(), false, 60.25, 8.0) };
    assert_eq!(tree.get::<u16>(entity::END), 61);
    assert_eq!(tree.get::<u32>(entity::MEMBER_END), 67);
    tree.put(entity::END, u16::MAX - 1);
    unsafe { extend(tree.at(), true, 60.0, 16.0) };
    assert_eq!(tree.get::<u16>(entity::END), u16::MAX);
    assert_eq!(tree.get::<u32>(entity::MEMBER_END), 68);
}

#[test]
fn the_mesh_covers_the_imposter_start_for_all_native_fade_widths() {
    for begin in [20.0f32, 35.0, 60.0, 100.0, 200.0] {
        for size in [0.7f32, 1.0, 1.2, 1.43] {
            for radius in [1.0, 5.0, 8.0, 10.0, 13.0, 16.0, 22.0, 30.0] {
                let mut tree = Bytes([0; 0x200]);
                tree.put(entity::END, (begin * size) as u16);
                unsafe { extend(tree.at(), false, begin, radius) };
                let end = f32::from(tree.get::<u16>(entity::END));
                for width in [5.0, 10.0, 15.0] {
                    let start = size.max(1.0) * (begin - width);
                    for quarter in 0..1600 {
                        let d = quarter as f32 * 0.25;
                        let mesh = ((end + 20.0 - d) / 10.0).clamp(0.0, 1.0);
                        let picture = (2.0 * (d - radius - start) / width).clamp(0.0, 1.0);
                        assert_eq!(
                            mesh.max(picture),
                            1.0,
                            "{begin} {size} {radius} {width} {d}"
                        );
                    }
                }
            }
        }
    }
}

fn fixture() -> Image {
    let image = Image::new(&[]);
    for &(at, bytes) in GUARDS {
        image.write(at, bytes);
    }
    for (at, bytes, _) in calls() {
        image.write(at, &bytes);
    }
    image.write(SINGLE_SLOT, &(image.base + INIT_SINGLE).to_le_bytes());
    image
}

#[test]
fn verifies_every_site_and_rolls_back_a_refused_final_write() {
    let image = fixture();
    let base = image.base;
    let calls = calls();
    assert_eq!(mismatch(base), None);
    for (at, bytes) in GUARDS
        .iter()
        .copied()
        .chain(calls.iter().map(|(at, bytes, _)| (*at, &bytes[..])))
    {
        image.write(at, &[bytes[0] ^ 1]);
        assert_eq!(mismatch(base), Some(at));
        image.write(at, bytes);
    }
    unsafe { install("other build", base) }.unwrap();
    assert_eq!(mismatch(base), None);
    image.write(SINGLE_SLOT, &[0; 8]);
    assert_eq!(mismatch(base), Some(SINGLE_SLOT));
    // Simulate the slot changing between verification and the last patch.
    assert!(!unsafe { apply(base) }.unwrap());
    for (at, old, _) in calls {
        assert_eq!(image.read(at, 5), old);
    }
    assert_eq!(image.read(SINGLE_SLOT, 8), [0; 8]);
}

#[test]
#[ignore = "requires TEQUILA_TEST_PROGRAM, maps a verified copy without starting the game"]
fn retail_sites_match_and_the_switch_controls_all_six_writes() {
    let base = super::super::program_tests::lay_out().base;
    assert_eq!(mismatch(base), None);
    unsafe { install(crate::title::BUILD, base) }.unwrap();
    let enabled = super::super::enabled(SWITCH);
    for (at, old, _) in calls() {
        assert_eq!(!image::matches(base, at, &old), enabled, "{at:#x}");
    }
    let expected = if enabled {
        init_single as *const () as usize
    } else {
        base + INIT_SINGLE
    };
    assert!(image::matches(base, SINGLE_SLOT, &expected.to_le_bytes()));
}

// A single list with two words. The frame arena may return dirty memory.
static ARENA: std::sync::atomic::AtomicPtr<u32> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

unsafe extern "system" fn allocate(bytes: u32, alignment: u32, a: u32, b: u32) -> *mut u32 {
    if (bytes, alignment, a, b) != (8, 4, 1, 1) {
        return std::ptr::null_mut();
    }
    ARENA.load(Relaxed)
}

#[test]
fn invalid_counts_and_failed_allocations_never_publish_a_bit() {
    unsafe extern "system" fn fail(_: u32, _: u32, _: u32, _: u32) -> *mut u32 {
        std::ptr::null_mut()
    }
    let mut group = Bytes([0; 0x400]);
    for (count, index) in [(0, 0), (32, 32), (65_537, 1), (50, 33)] {
        group.put(batch::NEXT_COUNT, count as u32);
        assert!(!unsafe { mark(group.at(), true, index, fail) });
        assert_eq!(group.get::<usize>(batch::LIST), 0);
        assert_eq!(group.get::<u32>(batch::WORDS), 0);
    }
    let mut mask = [0u32; 2];
    group.put(batch::LIST, mask.as_mut_ptr());
    group.put(batch::COUNT, 50u32);
    group.put(batch::WORDS, 1u32);
    group.put(batch::BITS, 32u32);
    assert!(!unsafe { mark(group.at(), false, 33, fail) });
    assert_eq!(mask, [0; 2]);
    group.put(batch::WORDS, 2u32);
    group.put(batch::BITS, 64u32);
    for index in [0, 31, 32, 49] {
        assert!(unsafe { mark(group.at(), false, index, fail) });
    }
    assert_eq!(mask, [0x8000_0001, 0x0002_0001]);
}

// Recreate the calling registers and outgoing argument area of +0x4F13CEC.
#[unsafe(naked)]
unsafe extern "system" fn fill(
    flags: u64,
    instance: *mut u8,
    object: Ptr,
    batch: *mut u8,
    index: u64,
    frame: u64,
) {
    core::arch::naked_asm!(
        "push rsi", "push r12", "push rbx", "sub rsp, 0x30",
        "mov rsi, r9", "mov r12, [rsp + 0x70]", "mov rbx, [rsp + 0x78]",
        "call {}",
        "add rsp, 0x30", "pop rbx", "pop r12", "pop rsi", "ret",
        sym writes
    )
}

// Only this test calls the isolated retail routines. Its own model table, frame
// storage and records stand in for a running title. No entry point or game loop.
#[test]
#[ignore = "requires TEQUILA_TEST_PROGRAM and --test-threads=1"]
fn retail_tree_link_report_and_instance_writer() {
    const PALM: u32 = 0x1234;
    let base = super::super::program_tests::lay_out().base;
    assert_eq!(mismatch(base), None);
    assert!(unsafe { apply(base) }.unwrap());
    let mut map = Bytes([0x80; 0x90]);
    let mut row = Bytes([0; 0xe0]);
    map.put(0, (PALM & 0x7f) as u8);
    map.put(0x10, [PALM, 0]);
    row.put(0, PALM);
    row.put(0x24, 5u8);
    row.put(0x58, 60.0f32);
    let mut kind = Bytes([0; 0x80]);
    kind.put(0x5c, PALM);
    kind.put(0x40, [0.0f32, 0.0, 30.0]);
    let mut tree = Bytes([0; 0x200]);
    tree.put(entity::ARCHETYPE, kind.at());
    tree.put(entity::END, 60u16);
    tree.put(entity::READY, 9u8);
    tree.put(0xba, 0xabcdu16);
    let mut parent = Bytes([0; 0x200]);
    let mut parent_bits = [0u32; 2];
    parent.put(0x30, 12u8);
    parent.put(0x130, parent_bits.as_mut_ptr());
    parent.put(0x138, 2u32);
    parent.put(0x13c, 40u32);
    let mut record = Bytes([0; 0x80]);
    record.put(0x60, 60.0f32);
    record.put(0x5e, 3u16);
    let mut view = Bytes([0; 0x40]);
    view.put(0x20, [1.0f32, 2.0, 3.0]);
    let mut batch = Bytes([0; 0x400]);
    batch.put(batch::NEXT_COUNT, 50u32);
    let mut instance = Bytes([0; 64]);
    instance.put(12, 4.0f32);
    instance.put(28, 6.0f32);
    instance.put(44, 15.0f32); // distance 13 from the supplied camera
    let mut bits = [u32::MAX; 2];
    // SAFETY: verified private image. The four routines used here need only these
    // fields. Replace the allocator before exercising the batch writer.
    unsafe {
        larp_loader::replace(
            base + ALLOC,
            &[0x48, 0x83, 0xec, 0x28, 0x4c, 0x89, 0xc0],
            allocate as *const () as usize,
        )
        .unwrap();
        ((base + ROW_COUNT) as *mut u32).write(1);
        ((base + ROWS) as *mut Ptr).write(row.at());
        ((base + BUCKETS) as *mut u32).write(1);
        ((base + MAP) as *mut Ptr).write(map.at());
        ((base + VIEW) as *mut Ptr).write(view.at());
        ((base + FRAME) as *mut u32).write(20);
        born(base, tree.at(), Some(false));
        assert_eq!(tree.get::<u16>(entity::END), 67);
        link(tree.at(), record.at(), parent.at(), 1);
        assert_eq!(tree.get::<u16>(entity::END), 67);
        assert_eq!(parent.get::<u16>(0x8a), 67);
        assert_eq!(tree.get::<u16>(0x92), 3);
        parent.put(0x30, 1u8);
        ARENA.store(bits.as_mut_ptr(), Relaxed);
        for age in 0..=14u32 {
            let now = 21 + age;
            ((base + FRAME) as *mut u32).write(now);
            tree.put(entity::OPACITY, 255u8);
            let seen = [0x1ff, 0];
            report(tree.at(), &seen, 1, 0, 0);
            assert_eq!(seen, [0x1ff, 0]);
            assert_eq!(tree.get::<u8>(entity::OPACITY), 255);
            assert_eq!(
                parent_bits[0],
                if age <= 12 { 0 } else { 1 << 3 },
                "frame {age}"
            );
            instance.put(WRITTEN, 0xaaaa_5555u32);
            fill(0, instance.at(), tree.at(), batch.at(), 33, now.into());
            batch.put(batch::FRAME, now);
            batch.put(batch::COUNT, 50u32);
            assert_eq!(instance.get::<u16>(WRITTEN + 2), 0xabcd);
            if age < 11 {
                assert_eq!(bits, [0, 2]);
                assert_eq!(batch.get::<u32>(batch::WORDS), 2);
                assert_eq!(batch.get::<u32>(batch::BITS), 64);
                let visible = shown(13.0, instance.get(WRITTEN), LONG);
                assert!((visible - (age + 1) as f32 / 12.0).abs() < 0.001);
            } else {
                assert_eq!(batch.get::<usize>(batch::LIST), 0);
                assert_eq!(instance.get::<u16>(WRITTEN), 0x5555);
            }
        }
        // A wall with a parent, then a standalone prop. Both keep the CPU fade.
        kind.put(0x5c, PALM + 1);
        tree.put(entity::OPACITY, 102u8);
        fill(0, instance.at(), tree.at(), batch.at(), 33, 100);
        assert!((shown(13.0, instance.get(WRITTEN), LONG) - 0.8).abs() < 0.001);
        batch.put(batch::FRAME, 100u32);
        tree.put(entity::PARENT, 0usize);
        tree.put(entity::OPACITY, 40u8);
        fill(0, instance.at(), tree.at(), batch.at(), 1, 100);
        assert_eq!(bits, [2, 2]);
        assert!((shown(13.0, instance.get(WRITTEN), LONG) - 80.0 / 255.0).abs() < 0.001);

        // Do not touch an engine-owned list. Clear our previous frame's list even
        // when the first member in a new frame does not need an individual fade.
        batch.put(batch::FLAGS, 6u8);
        fill(0, instance.at(), tree.at(), batch.at(), 2, 101);
        assert_eq!(batch.get::<*mut u32>(batch::LIST), bits.as_mut_ptr());
        assert_eq!(bits, [2, 2]);
        batch.put(batch::FLAGS, 0u8);
        batch.put(batch::SHORT_FADE, 2u8);
        fill(0, instance.at(), tree.at(), batch.at(), 2, 101);
        assert_eq!(batch.get::<usize>(batch::LIST), 0);
        batch.put(batch::SHORT_FADE, 0u8);
        tree.put(entity::CHILDREN, 2u16);
        fill(0, instance.at(), tree.at(), batch.at(), 2, 102);
        assert_eq!(batch.get::<usize>(batch::LIST), 0);
        tree.put(entity::CHILDREN, 0u16);
        ARENA.store(std::ptr::null_mut(), Relaxed);
        instance.put(WRITTEN, 0x5555u16);
        fill(0, instance.at(), tree.at(), batch.at(), 2, 103);
        assert_eq!(batch.get::<usize>(batch::LIST), 0);
        assert_eq!(instance.get::<u16>(WRITTEN), 0x5555);
    }
}

// Measure the two branches separately with warm records. The original writer is
// included in the hooked timings. No arena allocation, GPU work or game loop.
#[test]
#[ignore = "microbenchmark with TEQUILA_TEST_PROGRAM, --release --nocapture --test-threads=1"]
fn bench_retail_instance_writer() {
    use std::hint::black_box;
    use std::time::Instant;

    fn median_ns(mut run: impl FnMut()) -> f64 {
        const N: usize = 250_000;
        let mut samples = [0.0; 9];
        for ns in &mut samples {
            let start = Instant::now();
            for _ in 0..N {
                run();
            }
            *ns = start.elapsed().as_secs_f64() * 1e9 / N as f64;
        }
        samples.sort_by(f64::total_cmp);
        samples[4]
    }

    let base = super::super::program_tests::lay_out().base;
    assert_eq!(mismatch(base), None);
    let mut instance = Bytes([0; 64]);
    let mut tree = Bytes([0; 0x200]);
    let mut view = Bytes([0; 0x40]);
    let mut batch = Bytes([0; 0x400]);
    let mut mask = [0u32; 2];
    instance.put(12, 60f32);
    batch.put(batch::FRAME, 42u32);
    batch.put(batch::COUNT, 50u32);
    batch.put(batch::LIST, mask.as_mut_ptr());
    batch.put(batch::WORDS, 2u32);
    batch.put(batch::BITS, 64u32);
    tree.put(entity::OPACITY, 255u8);
    tree.put(entity::PARENT, 1usize);
    // SAFETY: only the verified writer's two-byte copy runs, on private records.
    unsafe {
        ((base + VIEW) as *mut Ptr).write(view.at());
        let original: unsafe extern "system" fn(u64, *mut u8, Ptr) =
            std::mem::transmute(base + WRITE);
        let previous = BASE.swap(base, AcqRel);
        let retail = median_ns(|| original(0, black_box(instance.at()), tree.at()));
        let solid = median_ns(|| write(0, black_box(instance.at()), tree.at(), batch.at(), 33, 42));
        tree.put(entity::OPACITY, 80u8);
        let partial =
            median_ns(|| write(0, black_box(instance.at()), tree.at(), batch.at(), 33, 42));
        BASE.store(previous, Release);
        assert_eq!(mask, [0, 2]);
        println!(
            "Median ns/instance (9 x 250000): retail {retail:.2}, solid {solid:.2}, fading {partial:.2}"
        );
    }
}
