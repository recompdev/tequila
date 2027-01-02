use super::*;

const NONE: Effect = [0; 11];

/// As both versions write the title's effects down.
fn resists(zones: [u8; 10]) -> Effect {
    by_hand(RESISTS, zones, 0)
}

fn by_hand(mode: u8, zones: [u8; 10], hz: u8) -> Effect {
    let (mut mask, mut force) = (0u16, 0u32);
    for (zone, &s) in zones.iter().enumerate().filter(|(_, s)| **s > 0) {
        mask |= 1 << zone;
        force |= u32::from(s - 1) << (3 * zone);
    }
    let mut out = [0; 11];
    out[0] = mode;
    out[1..3].copy_from_slice(&mask.to_le_bytes());
    out[3..7].copy_from_slice(&force.to_le_bytes());
    out[9] = hz;
    out
}

fn pull_by_hand(start: u8, end: u8, strength: u8) -> Effect {
    let mask = (1u16 << start | 1 << end).to_le_bytes();
    [PULL, mask[0], mask[1], strength - 1, 0, 0, 0, 0, 0, 0, 0]
}

/// The force of each zone of a resistance.
fn zones_of(e: &Effect) -> [u8; 10] {
    assert!(e[0] == RESISTS || e == &NONE, "{e:?}");
    let (mask, force) = (u16::from_le_bytes([e[1], e[2]]), u32::from_le_bytes([e[3], e[4], e[5], e[6]]));
    std::array::from_fn(|zone| if mask >> zone & 1 == 0 { 0 } else { (force >> (3 * zone) & 7) as u8 + 1 })
}

const TITLES_PULL: [u8; 3] = [2, 6, 8];
const TITLES_BRAKE: [u8; 10] = [0, 0, 0, 0, 0, 0, 0, 2, 1, 1];
const TITLES_AIM: [u8; 10] = [1, 1, 1, 1, 1, 1, 1, 2, 2, 1];
const TITLES_NOTCH: [u8; 10] = [0, 0, 0, 0, 0, 0, 0, 1, 0, 0];

fn titles_pull() -> Effect {
    let [start, end, strength] = TITLES_PULL;
    pull_by_hand(start, end, strength)
}

fn armed(group: u32) -> Now {
    Now { group, ..Now::default() }
}

fn driving(class: u8) -> Now {
    Now { class: Some(class), ..Now::default() }
}

const GUNS: [u32; 10] = [
    group::PISTOL, group::REVOLVER, group::SMG, group::RIFLE, group::REPEATER, group::MG, group::SHOTGUN, group::SNIPER, group::HEAVY, group::LAUNCHER,
];

#[test]
fn each_kind_of_gun_has_its_own_pull() {
    let of = |group| styled([NONE, titles_pull()], &armed(group))[1];
    assert_eq!(of(group::PISTOL), pull_by_hand(3, 5, 5));
    assert_eq!(of(group::SNIPER), pull_by_hand(4, 5, 3));
    assert_eq!(of(group::SHOTGUN), pull_by_hand(3, 6, 6));
    assert_eq!(of(group::LAUNCHER), pull_by_hand(2, 6, 8));
    let mut all: Vec<_> = GUNS.iter().filter(|g| **g != group::HEAVY).map(|g| of(*g)).collect();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), GUNS.len() - 1, "only the two kinds of machine guns are alike");
}

#[test]
fn no_pull_breaks_after_the_shot() {
    // The game fires at three quarters of the way; a pull that ends in zone 7 breaks at 83%.
    for group in GUNS {
        let e = styled([NONE, titles_pull()], &armed(group))[1];
        assert!(u16::from_le_bytes([e[1], e[2]]) < 1 << 7, "{group:#x}: {e:?}");
    }
}

#[test]
fn a_gun_that_keeps_firing_buzzes_at_its_own_pace() {
    let title = by_hand(SHAKES, [5; 10], 20);
    let of = |group| styled([NONE, title], &armed(group))[1];
    assert_eq!(of(group::SMG), by_hand(SHAKES, [4; 10], 14));
    assert_eq!(of(group::RIFLE), by_hand(SHAKES, [6; 10], 10));
    assert_eq!(of(group::MG), by_hand(SHAKES, [8; 10], 9));
    assert_eq!(of(group::SHOTGUN), by_hand(SHAKES, [8; 10], 20), "at the game's pace");
    assert_eq!(of(group::PISTOL), title);
}

#[test]
fn without_a_gun_this_knows_the_games_effects_stay() {
    for group in [0, 0x5c4c_5883, 0x1234_5678] {
        let title = [resists(TITLES_AIM), titles_pull()];
        assert_eq!(styled(title, &armed(group)), title);
    }
}

#[test]
fn aiming_and_what_is_off_stay_as_they_are() {
    for now in [armed(group::RIFLE), driving(CAR), driving(MOTORCYCLE)] {
        assert_eq!(styled([resists(TITLES_AIM), NONE], &now), [resists(TITLES_AIM), NONE]);
        assert_eq!(styled([NONE; 2], &now), [NONE; 2]);
    }
}

#[test]
fn a_cars_brake_gets_firmer_along_its_way_and_a_motorcycles_is_even() {
    let brake = |now: &Now, title| zones_of(&styled([resists(title), NONE], now)[0]);
    let car = brake(&driving(CAR), TITLES_BRAKE);
    assert!(car.is_sorted() && car[0] == 0 && car[9] > car[4], "{car:?}");
    let bike = brake(&driving(MOTORCYCLE), TITLES_BRAKE);
    assert!(bike[3..].iter().all(|s| *s == bike[3]) && bike[3] > 0 && bike[0] == 0, "{bike:?}");
    // The game has a firmer brake for heavy vehicles, and so has this.
    let heavy = brake(&driving(CAR), [0, 0, 0, 0, 0, 2, 3, 4, 5, 6]);
    assert!(heavy[9] > car[9], "{heavy:?}");
    // A plane, a boat: nothing is known of their pedals.
    assert_eq!(brake(&driving(1), TITLES_BRAKE), TITLES_BRAKE);
}

#[test]
fn the_brake_pulses_while_the_wheels_lock() {
    for class in [CAR, MOTORCYCLE] {
        let at = |abs| zones_of(&styled([resists(TITLES_BRAKE), NONE], &Now { abs, ..driving(class) })[0]);
        let (firm, soft) = (at(Some(true)), at(Some(false)));
        assert_eq!(soft, at(None));
        assert!(firm.iter().max() > soft.iter().max(), "{firm:?} {soft:?}");
    }
    // Only on the brake: not on foot, and not where the game has no brake on L2.
    let now = Now { abs: Some(true), ..driving(CAR) };
    assert_eq!(styled([NONE; 2], &now), [NONE; 2]);
    assert_eq!(styled([resists(TITLES_AIM), NONE], &now)[0], resists(TITLES_AIM));
}

#[test]
fn a_change_of_gear_is_felt_on_the_gas() {
    let at = |shift, r2| styled([NONE, r2], &Now { shift, ..driving(CAR) })[1];
    let notch = resists(TITLES_NOTCH);
    assert_eq!(at(None, notch), notch);
    assert_eq!(at(Some(Shift::LetsGo), notch), NONE);
    assert_eq!(at(Some(Shift::Pushes), notch), resists([6; 10]));
    assert_eq!(at(Some(Shift::Shakes), notch), by_hand(SHAKES, [5; 10], 60));
    assert_eq!(at(Some(Shift::Pushes), [5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]), resists([6; 10]), "the gas without an effect");
    // A driver with a gun in hand keeps its effect.
    let now = Now { group: group::SMG, shift: Some(Shift::Pushes), ..driving(CAR) };
    assert_eq!(styled([NONE, titles_pull()], &now)[1], pull_by_hand(3, 5, 3));
}

#[test]
fn only_a_gear_that_follows_another_is_a_change() {
    let mut d = Drive::default();
    d.sees(Some(CAR), Some(1), 1000);
    assert_eq!(d.now(0, 1000).shift, None, "the first gear seen");
    d.sees(Some(CAR), Some(2), 2000);
    let at = |d: &Drive, ms| d.now(0, ms).shift;
    assert_eq!([2000, 2069, 2070, 2114, 2115, 2179, 2180].map(|ms| at(&d, ms)), [
        Some(Shift::LetsGo), Some(Shift::LetsGo), Some(Shift::Pushes), Some(Shift::Pushes), Some(Shift::Shakes), Some(Shift::Shakes), None,
    ]);
    d.sees(Some(CAR), None, 3000);
    d.sees(Some(CAR), Some(4), 3001);
    assert_eq!(at(&d, 3001), None, "the gear was not known for a moment");
    d.sees(Some(CAR), Some(5), 4000);
    d.sees(None, None, 4010);
    assert_eq!(d.now(0, 4010), Now::default(), "out of the car");
}

#[test]
fn the_pulses_alternate_and_end_with_the_news() {
    let mut d = Drive::default();
    d.sees(Some(CAR), None, 0);
    for ms in (1000..1200).step_by(20) {
        d.brakes(true, ms);
    }
    let pulses: Vec<_> = (1000..1190).step_by(38).map(|ms| d.now(0, ms).abs).collect();
    assert_eq!(pulses, [Some(true), Some(false), Some(true), Some(false), Some(true)]);
    assert_eq!(d.now(0, 1180 + NEWS_MS).abs, None, "the game stands still");
    d.brakes(false, 1200);
    assert_eq!(d.now(0, 1200).abs, None);
}

#[test]
fn the_enhanced_style_is_for_everyone_who_does_not_ask_for_the_ps5s() {
    for word in [None, Some(""), Some("enhanced"), Some(" Enhanced "), Some("1")] {
        assert!(asks(word), "{word:?}");
    }
    for word in ["ps5", " PS5 ", "0", "off"] {
        assert!(!asks(Some(word)), "{word}");
    }
    // Before the title has told of a weapon or a vehicle its own stay.
    let title = [resists(TITLES_BRAKE), titles_pull()];
    assert_eq!(effects(title), title);
}

/// Needs the game's program (TEQUILA_TEST_PROGRAM), which is not part of this repository.
#[test]
#[ignore = "needs the title's program"]
fn the_places_are_as_expected_in_the_games_program() {
    let program = std::fs::read(std::env::var("TEQUILA_TEST_PROGRAM").expect("TEQUILA_TEST_PROGRAM")).unwrap();
    let u32_at = |at: usize| u32::from_le_bytes(program[at..at + 4].try_into().unwrap()) as usize;
    let u16_at = |at: usize| usize::from(u16::from_le_bytes(program[at..at + 2].try_into().unwrap()));
    let pe = u32_at(0x3c);
    let sections = pe + 24 + u16_at(pe + 20);
    let at = |rva: usize| {
        let section = (0..u16_at(pe + 6)).map(|n| sections + 40 * n).find(|s| (u32_at(s + 12)..u32_at(s + 12) + u32_at(s + 8)).contains(&rva)).unwrap();
        u32_at(section + 20) + rva - u32_at(section + 12)
    };
    assert!(program[at(WEAPON_CALL)..].starts_with(&WEAPON_CALL_IS));
    assert_eq!(WEAPON_CALL + 5 + 0x3a9, WEAPON);
    assert!(program[at(GROUP_OF)..].starts_with(&GROUP_OF_IS));
    assert!(program[at(HANDLING)..].starts_with(&HANDLING_IS));
}

#[test]
fn without_a_dualsense_the_wheels_are_not_read() {
    assert!(looks(true, Some(CAR)) && looks(true, Some(MOTORCYCLE)));
    assert!(!looks(false, Some(CAR)) && !looks(true, None));
}
