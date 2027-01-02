use super::car::tests::Fake;
use super::*;
use crate::playstation::{Sony, output_report};

const RESISTS: Trigger = [0x21, 0xF8, 0x03, 0, 0, 0, 0, 0, 0, 0, 0];

fn brakes() -> Trigger {
    ps5_trigger::encode(ps5_trigger::Trigger::MultiFeedback([0, 0, 0, 2, 3, 5, 5, 3, 2, 2]))
}

#[test]
fn the_titles_resistance_is_read_back_from_its_bytes() {
    assert_eq!(resists(brakes()), Some([0, 0, 0, 2, 3, 5, 5, 3, 2, 2]));
    assert_eq!(resists(RESISTS), Some([0, 0, 0, 1, 1, 1, 1, 1, 1, 1]));
    assert_eq!((resists([0; 11]), resists([5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])), (Some([0; 10]), Some([0; 10])));
}

#[test]
fn the_titles_own_effects_go_first() {
    let shake = Shake { amplitude: 4, hertz: 15 };
    let weapon = ps5_trigger::encode(ps5_trigger::Trigger::Weapon { start: 2, end: 6, strength: 8 });
    let kerb = ps5_trigger::encode(ps5_trigger::Trigger::Vibration { position: 0, amplitude: 3, frequency: 40 });
    for title in [weapon, kerb] {
        assert_eq!(with(title, shake), title);
    }
    for title in [weapon, kerb, brakes(), [0; 11]] {
        assert_eq!(with(title, Shake::default()), title, "nothing of ours leaves it as it is");
    }
}

/// The bytes a DualSense gets: mode 0x26, the zones, three bits each for how hard (less one), and how often.
#[test]
fn ours_goes_with_the_titles_resistance_and_never_makes_it_lighter() {
    let bytes = |zones: [u8; 10], hertz: u8| {
        let (mut on, mut forces) = (0u16, 0u32);
        for (i, z) in zones.into_iter().enumerate().filter(|(_, z)| *z > 0) {
            on |= 1 << i;
            forces |= u32::from(z - 1) << (3 * i);
        }
        let ([a, b], [c, d, e, f]) = (on.to_le_bytes(), forces.to_le_bytes());
        [0x26, a, b, c, d, e, f, 0, 0, hertz, 0]
    };
    let shake = Shake { amplitude: 4, hertz: 15 };
    let nothing_there = with([0; 11], shake);
    assert_eq!(nothing_there, bytes([0, 4, 4, 4, 4, 4, 4, 4, 4, 4], 15));
    assert_eq!(nothing_there[..10], [0x26, 0xFE, 0x03, 0xD8, 0xB6, 0x6D, 0x1B, 0, 0, 15]);
    let braking = with(brakes(), shake);
    assert_eq!(braking, bytes([0, 4, 4, 4, 4, 5, 5, 4, 4, 4], 15));

    // In the report over the cable: R2 at 11, L2 at 22, and nothing of motors while the pad plays the haptics.
    let report = output_report(Sony::DualSense, false, 48, None, Triggers { left: braking, right: nothing_there }, None);
    assert_eq!((report[0], report[1], &report[3..5]), (0x02, 0x0C, &[0, 0][..]));
    assert_eq!((&report[11..22], &report[22..33]), (&nothing_there[..], &braking[..]));
}

#[test]
fn it_is_off_unless_asked_for() {
    for off in [None, Some(""), Some("0"), Some("off"), Some("2"), Some("what")] {
        assert_eq!(asked(off), 0, "{off:?}");
    }
    assert_eq!([" 1 ", "on", "Strong", "soft"].map(|w| asked(Some(w))), [2, 2, 2, 1]);
}

#[test]
fn both_triggers_travel_together_and_grow_old() {
    let shakes = [Shake { amplitude: 5, hertz: 15 }, Shake { amplitude: 8, hertz: 255 }];
    for ms in [0, 1, u32::MAX - 3] {
        let kept = packed(shakes, ms);
        assert_eq!(unpacked(kept, ms), shakes);
        assert_eq!(unpacked(kept, ms.wrapping_add(OLD)), shakes);
        assert_eq!(unpacked(kept, ms.wrapping_add(OLD + 1)), [Shake::default(); 2]);
    }
    assert_eq!(unpacked(0, 7), [Shake::default(); 2]);
    // Soft is half, but what is felt stays felt.
    for (strong, soft) in [(0, 0), (1, 1), (2, 1), (5, 3), (8, 4)] {
        assert_eq!(weaker(Shake { amplitude: strong, hertz: 9 }, 1), Shake { amplitude: soft, hertz: 9 });
        assert_eq!(weaker(Shake { amplitude: strong, hertz: 9 }, 2).amplitude, strong);
    }
}

#[test]
fn nothing_is_added_unless_the_player_chose_it_and_plays() {
    let this = concat!(module_path!(), "::nothing_is_added_unless_the_player_chose_it_and_plays");
    if !crate::alone(this, &[]) {
        return;
    }
    let title = Triggers { left: brakes(), right: [0; 11] };
    let shake = || SHAKES.store(packed([Shake { amplitude: 4, hertz: 15 }; 2], clock().as_millis() as u32), Relaxed);
    shake();
    assert_eq!(over(title), title, "off");
    set(2);
    assert_eq!(over(title), title, "the game has not had a frame yet");
    crate::frame::play(true);
    shake();
    let both = over(title);
    assert_eq!((both.left[0], both.right[0]), (0x26, 0x26));
    crate::feedback::set_strength(0);
    shake();
    assert_eq!(over(title), title, "muted in the game's menu");
    crate::feedback::set_strength(5);
    crate::frame::play(false);
    shake();
    assert_eq!(over(title), title, "a panel of ours is open");
    crate::frame::play(true);
    std::thread::sleep(Duration::from_millis(u64::from(OLD) + 20));
    assert_eq!(over(title), title, "nobody looks at a car any more");
    set(0);
    shake();
    assert_eq!(over(title), title, "off again");
}

#[test]
fn the_log_says_what_is_read() {
    let mut car = Car { number: 1, forward: 12.34, gear: Some([2, 3, 6]), count: 1, ..Car::default() };
    car.wheels[0] = car::Wheel { driven: true, left: true, touches: true, anti_lock: false, rolling: 13.0, road: 12.3, slip: 0.06, sound: true, spring: 0.081 };
    let log = Log { readings: 60, hardest: [Shake::default(), Shake { amplitude: 4, hertz: 30 }], ..Log::default() };
    let line = log.line(true, Some(&car), Told { shifts: 1, ..Told::default() });
    for part in ["12.3 m/s, gear 2 of 6 (to 3)", "[DLT 13.0/12.3 slip +0.06 spring 0.081]", "changes of gear 1", "L2 -, R2 4 at 30 Hz;", "60 readings"] {
        assert!(line.contains(part), "{part}: {line}");
    }
    assert!(log.line(false, None, Told::default()).contains("no car could be read (the title has no effects here)"));
    assert_eq!(named(brakes()), "resists 0002355322");
    assert_eq!(named(with(brakes(), Shake { amplitude: 4, hertz: 15 })), "shakes 0444455444 at 15 Hz");
    assert_eq!(named([5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]), "nothing");
}

/// Against the game's program itself, mapped where its own addresses hold: every place is as it was read, the title's own functions find the parts of a
/// car made here in its own tables, and what they lead to is read. Its function for a speed needs the whole physics, so a small one stands there.
/// `TEQUILA_TEST_PROGRAM=<the game's exe>`.
#[test]
#[ignore = "needs the game's program"]
fn a_car_in_the_titles_own_tables_is_read_and_one_that_is_gone_is_not() {
    let this = concat!(module_path!(), "::a_car_in_the_titles_own_tables_is_read_and_one_that_is_gone_is_not");
    if !crate::alone(this, &[("LARP_DS_CAR_FEEL", &"1")]) {
        return;
    }
    let (base, size) = crate::program_tests::mapped();
    // SAFETY: the program is mapped, and only this thread runs any of it.
    unsafe {
        install(base, size);
        assert_eq!(BASE.load(Relaxed), base);
        speaks_of_the_script_function(base);

        // The title's tables: vehicles have 0x60 parts here; the wheels are part 0x32, the gearbox 0x10, the physics by the book of kinds (+0xABBF3B0).
        const VEHICLE: u32 = 0x4_0000;
        const INDEX: u32 = 5;
        let mut fake = Fake::new(base as u64, VEHICLE | INDEX);
        for (i, rolling) in [20.0, 20.0, 26.0, 26.0].into_iter().enumerate() {
            fake.turns(i, rolling, 20.0);
        }
        let mut places = vec![0xFFFFu16; 0x60 * 16];
        let mut pools = vec![[0u64; 2]; 0x60];
        for (part, at, bytes) in [(0x32, fake.wheels.at(), 0x400), (0x10, fake.gearbox.at(), 0x200)] {
            places[INDEX as usize * 0x60 + part] = 0;
            pools[part] = [at, bytes];
        }
        ((base + 0xABB_DFE4) as *mut u32).write(0x60);
        ((base + 0xABB_DFF0) as *mut u64).write(places.as_ptr() as u64);
        ((base + 0xABB_E000) as *mut u64).write(pools.as_ptr() as u64);
        // (`mov eax, ecx; ret`: any part but none. And a speed of 20 m/s to the north: `mov dword [rdx+4], 41A00000h; ret`.)
        ((base + car::PHYSICS) as *mut [u8; 3]).write([0x89, 0xC8, 0xC3]);
        ((base + car::VELOCITY) as *mut [u8; 8]).write([0xC7, 0x42, 0x04, 0x00, 0x00, 0xA0, 0x41, 0xC3]);

        let vehicle = fake.vehicle.at() as usize;
        let is = car::read(base, vehicle).expect("a car");
        assert_eq!((is.number, is.velocity, is.forward, is.gear, is.count), (VEHICLE | INDEX, [0.0, 20.0, 0.0], 20.0, Some([3, 3, 6]), 4));
        assert!(is.wheels().iter().enumerate().all(|(i, w)| w.driven == (i >= 2) && w.left == (i % 2 == 0) && w.touches && w.sound), "{is:?}");
        assert!((is.wheels[2].slip - 0.3).abs() < 1e-3);
        let mut model = Model::default();
        let felt: Vec<_> = (0..20).map(|i| model.next(car::read(base, vehicle).as_ref(), i * 8_333)).collect();
        assert_eq!((felt[0], felt[19][0].amplitude, felt[19][1].hertz), ([Shake::default(); 2], 0, 30), "the wheels spin: {felt:?}");

        let began = Instant::now();
        (0..1000).for_each(|_| assert!(std::hint::black_box(car::read(base, vehicle)).is_some()));
        println!("a reading: {:?}", began.elapsed() / 1000);

        // A wheel that is another's, or not there at all, a car whose part has gone, and memory that has gone.
        fake.each[1].put(0x1160, 0x1234_5670u64.to_le_bytes());
        assert_eq!(car::read(base, vehicle), None);
        fake.each[1].put(0x1160, (vehicle as u64).to_le_bytes());
        assert!(car::read(base, vehicle).is_some());
        fake.list[3] = 0x7FFF_FFFF_0000;
        assert_eq!(car::read(base, vehicle), None);
        fake.list[3] = 0;
        assert!(car::read(base, vehicle).is_some_and(|c| !c.wheels[3].touches), "the title passes over a place without a wheel");
        fake.wheels.put(0x94, 4000u32.to_le_bytes());
        assert_eq!(car::read(base, vehicle), None);
        fake.wheels.put(0x94, 4u32.to_le_bytes());
        places[INDEX as usize * 0x60 + 0x10] = 0xFFFF;
        assert!(car::read(base, vehicle).is_some_and(|c| c.gear.is_none()), "a car without a gearbox");
        places[INDEX as usize * 0x60 + 0x32] = 0xFFFF;
        assert_eq!(car::read(base, vehicle), None, "the title has no such car any more");
        assert_eq!(car::read(base, 0x7FFF_FFFF_0000), None);
        assert_eq!(car::read(base, 0), None);
        std::hint::black_box((&places, &pools));
    }
}

/// The whole way: the title's own call for its player's vehicle (`+0xD1AB40`), our look after its own, the car, the model, and what the pad is sent.
#[test]
#[ignore = "needs the game's program"]
fn from_the_titles_own_look_at_its_players_car_to_the_pad() {
    let this = concat!(module_path!(), "::from_the_titles_own_look_at_its_players_car_to_the_pad");
    if !crate::alone(this, &[("LARP_DS_TRIGGERS", &"1"), ("LARP_DS_CAR_FEEL", &"0"), ("LARP_DS_CAR_FEEL_LOG", &"1")]) {
        return;
    }
    let (base, size) = crate::program_tests::mapped();
    // SAFETY: the program is mapped, and only this thread runs any of it.
    unsafe {
        crate::playstation::install_hook(base, size);
        // (The notch asks for more of the title than there is here.)
        larp_loader::vehicle_notch::set_active(false);
        install(base, size);
        const VEHICLE: u32 = 0x4_0005;
        const PLAYER: u32 = 0x6_0003;
        let mut fake = Fake::new(base as u64, VEHICLE);
        for (i, rolling) in [20.0, 20.0, 40.0, 40.0].into_iter().enumerate() {
            fake.turns(i, rolling, 20.0);
        }
        let table = |tables: [usize; 3], number: u32, parts: &[(usize, u64)]| {
            let mut places = vec![0xFFFFu16; 0x60 * 16];
            let mut pools = vec![[0u64; 2]; 0x60];
            for &(part, at) in parts {
                places[(number as usize & 0x1_FFFF) * 0x60 + part] = 0;
                pools[part] = [at, 0x1000];
            }
            let (places, pools) = (places.leak(), pools.leak());
            ((base + tables[0]) as *mut u32).write(0x60);
            ((base + tables[1]) as *mut u64).write(places.as_ptr() as u64);
            ((base + tables[2]) as *mut u64).write(pools.as_ptr() as u64);
            places.as_mut_ptr()
        };
        let places = table([0xABB_DFE4, 0xABB_DFF0, 0xABB_E000], VEHICLE, &[(0x32, fake.wheels.at()), (0x10, fake.gearbox.at())]);
        // The player, and what they are in (+0x898, if bit 0x20 of +0x10 says so): part 0x47 of a person.
        let (mut player, mut sits) = (Box::new([0u32; 0x40]), Box::new([0u64; 0x120]));
        player[0x9C / 4] = PLAYER;
        sits[0x10 / 8] = 0x20;
        sits[0x898 / 8] = fake.vehicle.at();
        table([0xABB_EECC, 0xABB_EED8, 0xABB_EEE8], PLAYER, &[(0x47, sits.as_ptr() as u64)]);
        ((base + 0xAB5_6E38) as *mut u64).write(player.as_ptr() as u64);
        // Of the title around it: what keeps its effects is there, its own look and two others do nothing, and the player drives.
        let code = |at: usize, bytes: &[u8]| ((base + at) as *mut u8).copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        for nothing in [0xD1_B510, 0xD1_AC80, 0xD1_ABA0] {
            code(nothing, &[0xC3]);
        }
        code(0x507_18B0, &[0x48, 0x89, 0xC8, 0xC3]);
        code(0xD1_BAB0, &[0xB0, 1, 0xC3]);
        code(car::PHYSICS, &[0x89, 0xC8, 0xC3]);
        code(car::VELOCITY, &[0xC7, 0x42, 0x04, 0x00, 0x00, 0xA0, 0x41, 0xC3]);
        let frames = |n: u32| {
            for _ in 0..n {
                std::mem::transmute::<usize, extern "system" fn()>(base + 0xD1_AB40)();
                std::thread::sleep(Duration::from_millis(8));
            }
            over(Triggers { left: brakes(), right: [0; 11] })
        };
        crate::frame::play(true);
        let title = Triggers { left: brakes(), right: [0; 11] };
        assert_eq!(frames(12), title, "off");
        set(2);
        let spins = frames(12);
        assert_eq!((spins.left, spins.right[0], spins.right[9]), (title.left, 0x26, 30));
        // The anti-lock works: the brake shakes as well, and never less than it resisted.
        fake.each[0].put(0x60, 2u32.to_le_bytes());
        let both = frames(2);
        assert_eq!((named(both.left), both.right), ("shakes 0555555555 at 15 Hz".to_owned(), spins.right));
        // A menu stops the game: nothing goes on.
        ((base + 0xABB_E2E1) as *mut u8).write(1);
        assert_eq!(frames(1), title);
        ((base + 0xABB_E2E1) as *mut u8).write(0);
        assert_ne!(frames(12), title);
        // They ride along; then the car is gone; then they are out of it.
        code(0xD1_BAB0, &[0x31, 0xC0, 0xC3]);
        assert_eq!(frames(1), title);
        code(0xD1_BAB0, &[0xB0, 1, 0xC3]);
        assert_ne!(frames(12), title);
        places.add(5 * 0x60 + 0x32).write(0xFFFF);
        assert_eq!(frames(1), title);
        places.add(5 * 0x60 + 0x32).write(0);
        assert_ne!(frames(12), title);
        sits[0x10 / 8] = 0;
        assert_eq!(frames(1), title);
        std::hint::black_box((&player, &sits, &fake.list));
    }
}

/// The function that is asked for a speed is the one the title's script function for it asks: that one is known by its id, which is in the program once,
/// and by how such functions begin.
///
/// # Safety
/// The program is mapped at `base`.
unsafe fn speaks_of_the_script_function(base: usize) {
    let (id, at) = car::SPEED_VECTOR;
    // SAFETY: the caller's promise; the program's code is its first 0x5F4_0000 bytes.
    let (code, head) = unsafe { (std::slice::from_raw_parts((base + 0x1000) as *const u8, 0x5F3_F000), std::slice::from_raw_parts((base + at) as *const u8, 0x71)) };
    let mut names = vec![0x48, 0xB9];
    names.extend(id.to_le_bytes());
    let found: Vec<_> = code.windows(names.len()).enumerate().filter(|(_, w)| w[0] == 0x48 && *w == names).map(|(i, _)| i + 0x1000).collect();
    assert_eq!(found.len(), 1);
    assert!((at..at + 0x71).contains(&found[0]), "+{:x}", found[0]);
    // `cmp dword [rcx+10h], 0`, and `js` to where the id is given.
    assert_eq!((&head[7..11], head[14]), (&[0x83, 0x79, 0x10, 0x00][..], 0x78));
    assert_eq!(at + 16 + usize::from(head[15]) + 3, found[0]);
}
