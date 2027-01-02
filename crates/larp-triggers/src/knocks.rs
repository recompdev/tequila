//! Knocks in the grips of a DualSense that the title has none for, in both versions: the player is hit, and the door of the car just left falls
//! shut (`LARP_DS_KNOCKS`, on unless it is 0). Its own blows, shots, crashes, explosions and other doors the title plays by itself; where it
//! plays something at the same moment ours steps back. What is missing is from the notes of Enhanced DualSense by lagman (GPL-3.0-or-later).
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

/// The script functions asked, by their place in build 1.0.2.1's image and their hash.
pub const NATIVES: [(usize, u64); 8] = [
    (0x450_4480, 0x6471_f11f_f69d_8a77), // PLAYER_PED_ID
    (0x4bf_5050, 0xe5d1_5782_9f6b_52fe), // GET_VEHICLE_PED_IS_IN
    (0x3c0_9f50, 0x158c_3f08_7dc9_7878), // GET_ENTITY_HEALTH
    (0x3c0_a3e0, 0x92e8_f3c3_ea28_a89f), // GET_ENTITY_MAX_HEALTH
    (0x4bc_da20, 0x6fc6_758e_4241_eb7c), // the sum of the armour of all parts of the body
    (0x3c0_dcf0, 0x2308_366d_5bba_ba6d), // whether fire harms an entity
    (0x4a8_6410, 0x098a_5d55_219f_ebd4), // GET_VEHICLE_DOOR_ANGLE_RATIO
    (0x3c0_9d00, 0x6c66_0bb2_5792_a0f9), // GET_ENTITY_COORDS
];
const PLAYER: usize = 0;
const IS_IN: usize = 1;
const HEALTH: usize = 2;
const MOST_HEALTH: usize = 3;
const ARMOUR: usize = 4;
const BURNS: usize = 5;
const OPEN: usize = 6;
const COORDS: usize = 7;

/// Whether the player leaves them on.
pub fn on() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("LARP_DS_KNOCKS").map_or(true, |word| !matches!(word.trim(), "0" | "off")));
    *ON
}

type Entity = [u64; 2];

/// Two looks further apart than this (ms) say nothing of each other: the title was loading or stood still.
const APART: u64 = 400;
/// The least part of the player's health a hit takes; drowning and poison take less at a time.
const LEAST: f32 = 0.02;
/// So long after getting out (ms) the car's door is followed, and as near as this to its middle (m) it is the player's.
const FOLLOWED: u64 = 6000;
const NEAR: f32 = 4.0;
/// From this on a door is open (0 to 1).
const AJAR: f32 = 0.02;

#[derive(Default)]
struct Watch {
    /// Who was played, with how much health and armour, and when.
    was: Option<(Entity, i32, f32, u64)>,
    /// The car the player is in or has just left; when that was, and whether a door of it was seen open since.
    car: Option<Entity>,
    left: Option<(u64, bool)>,
}

impl Watch {
    /// A look at the title: how hard the player was hit since the last one, and how hard a door fell shut (0: not).
    fn look(&mut self, ms: u64, call: &impl Fn(usize, &[u64]) -> [u64; 4]) -> [f32; 2] {
        let float = |word: u64| f32::from_bits(word as u32);
        let [a, b, ..] = call(PLAYER, &[]);
        let who = [a, b];
        if who == [0; 2] {
            *self = Self::default();
            return [0.0; 2];
        }
        let [c, d, ..] = call(IS_IN, &[a, b, 0]);
        let car = Some([c, d]).filter(|car| *car != [0; 2]);
        let (health, armour) = (call(HEALTH, &who)[0] as i32, float(call(ARMOUR, &who)[0]));
        let armour = if armour.is_finite() { armour.max(0.0) } else { 0.0 };
        let mut hit = 0.0;
        if let Some((then, was, plate, at)) = self.was.replace((who, health, armour, ms))
            && then == who
            && was > 0
            && ms.saturating_sub(at) < APART
            // In a car a loss is mostly a crash, and that the title plays.
            && car.is_none()
            && self.car.is_none_or(|_| self.left.is_some())
        {
            let lost = (was - health.max(0)).max(0) as f32 + (plate - armour).max(0.0);
            if lost > 0.0 {
                let most = call(MOST_HEALTH, &[a, b, 0])[0] as i32;
                let part = lost / if most > 0 { most as f32 } else { 150.0 };
                if part >= LEAST && call(BURNS, &who)[0] & 0xff == 0 {
                    hit = 0.55 + 0.45 * (part / 0.25).min(1.0).sqrt();
                }
            }
        }
        [hit, self.door(ms, who, car, call)]
    }

    fn door(&mut self, ms: u64, who: Entity, car: Option<Entity>, call: &impl Fn(usize, &[u64]) -> [u64; 4]) -> f32 {
        if car.is_some() {
            (self.car, self.left) = (car, None);
            return 0.0;
        }
        let Some([a, b]) = self.car else { return 0.0 };
        let (at, seen) = self.left.unwrap_or((ms, false));
        let open = (0..4).any(|door| f32::from_bits(call(OPEN, &[a, b, door])[0] as u32) > AJAR);
        self.left = Some((at, seen || open));
        if ms.saturating_sub(at) > FOLLOWED || seen && !open {
            (self.car, self.left) = (None, None);
        }
        if !seen || open {
            return 0.0;
        }
        let place = |of: Entity| {
            let [xy, z, ..] = call(COORDS, &[of[0], of[1], 1]);
            [xy as u32, (xy >> 32) as u32, z as u32].map(f32::from_bits)
        };
        let (player, car) = (place(who), place([a, b]));
        let far = player.iter().zip(car).map(|(p, c)| (p - c) * (p - c)).sum::<f32>().sqrt();
        if far < NEAR { 0.8 } else { 0.0 }
    }
}

/// What was told last of each, for the thread that plays: when (ms, the upper half) and how hard.
static TOLD: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// A knock that could not be played within this (ms) is forgotten.
const STALE: u64 = 200;
/// The script functions are where they are known to be.
static KNOWN: AtomicBool = AtomicBool::new(false);

/// Whether the script functions [`NATIVES`] were found.
pub fn known(all: bool) {
    KNOWN.store(all, Relaxed);
}

/// After the title's script update, on its thread: `call` asks one of [`NATIVES`].
pub fn turn(call: impl Fn(usize, &[u64]) -> [u64; 4]) {
    static WATCH: Mutex<Option<Watch>> = Mutex::new(None);
    static AT: AtomicU64 = AtomicU64::new(0);
    /// A fight is not to fill the log.
    static LINES: AtomicU32 = AtomicU32::new(0);
    let now = super::now_ms();
    if !on() || !KNOWN.load(Relaxed) || !super::PAD.load(Relaxed) || now < AT.load(Relaxed) + 15 || super::left_to_mod() {
        return;
    }
    AT.store(now, Relaxed);
    let found = WATCH.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().look(now, &call);
    for (n, hard) in found.into_iter().enumerate().filter(|(_, hard)| *hard > 0.0) {
        if LINES.fetch_add(1, Relaxed) < 60 {
            tracing::info!(hard, "knock in the grips: {}", ["hit", "door"][n]);
        }
        TOLD[n].store(now.max(1) << 32 | u64::from(hard.to_bits()), Relaxed);
    }
}

fn waits(n: usize) -> bool {
    let told = TOLD[n].load(Relaxed);
    told != 0 && super::now_ms().saturating_sub(told >> 32) < STALE
}

/// A part of a knock: how late (s), its pitch, how long it rings (s), how strong.
type Part = (f32, f32, f32, f32);
/// A blow on the body: a dull push with an edge on it. A car's door: the latch, the door itself, a small rattle.
const PARTS: [[Part; 3]; 2] = [
    [(0.0, 62.0, 0.045, 0.85), (0.0, 150.0, 0.010, 0.45), (0.060, 50.0, 0.040, 0.25)],
    [(0.0, 150.0, 0.008, 0.55), (0.034, 60.0, 0.030, 0.75), (0.072, 112.0, 0.012, 0.30)],
];
/// The longest of them has faded by then (s).
const ENDS: f32 = 0.45;

/// The knocks as they are played.
#[derive(Default)]
pub struct Knocks {
    /// How hard, and how far it is (samples).
    plays: [Option<(f32, u32)>; 2],
    /// How loud the title is at the moment, and how far ours has stepped back.
    title: f32,
    aside: f32,
}

impl Knocks {
    pub fn plays(&self) -> bool {
        self.plays.iter().any(Option::is_some) || (0..2).any(waits)
    }

    /// Adds them to `frames`, which hold what the title plays, `scale` times as strong.
    pub fn add(&mut self, frames: &mut [[f32; 2]], scale: f32) {
        for n in 0..2 {
            if waits(n) {
                self.plays[n] = Some((f32::from_bits(TOLD[n].swap(0, Relaxed) as u32), 0));
            }
        }
        self.play(frames, scale);
    }

    fn play(&mut self, frames: &mut [[f32; 2]], scale: f32) {
        use std::f32::consts::TAU;
        const RATE: f32 = super::road::RATE;
        if self.plays.iter().all(Option::is_none) {
            (self.title, self.aside) = (0.0, 0.0);
            return;
        }
        let falls = (-1.0 / (0.08 * RATE)).exp();
        // One that begins alone is as far back as the title asks from its first sample on: its edge is the strongest part.
        if self.plays.iter().flatten().all(|(_, at)| *at == 0) {
            self.title = frames.iter().flatten().fold(self.title, |most, x| most.max(x.abs() / scale));
            self.aside = (self.title / 0.4).min(1.0) * 0.8;
        }
        for frame in frames {
            self.title = (self.title * falls).max(frame[0].abs().max(frame[1].abs()) / scale);
            self.aside += ((self.title / 0.4).min(1.0) * 0.8 - self.aside) / (0.003 * RATE);
            let mut felt = 0.0;
            for (n, voice) in self.plays.iter_mut().enumerate() {
                let Some((hard, at)) = voice else { continue };
                let t = *at as f32 / RATE;
                for (late, pitch, rings, strong) in PARTS[n] {
                    if t >= late {
                        felt += *hard * strong * (TAU * pitch * (t - late)).sin() * (-(t - late) / rings).exp();
                    }
                }
                *at += 1;
                if t > ENDS {
                    *voice = None;
                }
            }
            let felt = 0.95 * (felt / 0.95).tanh() * (1.0 - self.aside) * scale;
            *frame = frame.map(|x| x + felt);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// The title as far as it is asked.
    #[derive(Clone)]
    struct Game {
        car: Entity,
        health: i32,
        armour: f32,
        burns: bool,
        open: f32,
        player: [f32; 3],
    }

    const ME: Entity = [7, 1];
    const CAR: Entity = [9, 1];

    fn on_foot() -> Game {
        Game { car: [0; 2], health: 200, armour: 0.0, burns: false, open: 0.0, player: [1.5, 0.0, 0.0] }
    }

    /// Looks 15 ms apart, each after `goes` has changed the title: what was felt in each.
    fn looks(many: u64, goes: impl Fn(u64, &mut Game)) -> Vec<[f32; 2]> {
        let game = RefCell::new(on_foot());
        let ask = |what: usize, asked: &[u64]| {
            let game = game.borrow();
            let one = |x: u64| [x, 0, 0, 0];
            match (what, asked) {
                (PLAYER, []) => [ME[0], ME[1], 0, 0],
                (IS_IN, [7, 1, 0]) => [game.car[0], game.car[1], 0, 0],
                (HEALTH, [7, 1]) => one(game.health as u32 as u64),
                (MOST_HEALTH, [7, 1, 0]) => one(200),
                (ARMOUR, [7, 1]) => one(game.armour.to_bits().into()),
                (BURNS, [7, 1]) => one(game.burns.into()),
                (OPEN, [9, 1, door]) => one(if *door == 0 { game.open.to_bits().into() } else { 0 }),
                (COORDS, [7, 1, 1]) => [u64::from(game.player[0].to_bits()) | u64::from(game.player[1].to_bits()) << 32, game.player[2].to_bits().into(), 0, 0],
                (COORDS, [9, 1, 1]) => [0; 4],
                _ => panic!("{what} {asked:?}"),
            }
        };
        let mut watch = Watch::default();
        (0..many).map(|n| { goes(n, &mut game.borrow_mut()); watch.look(1000 + n * 15, &ask) }).collect()
    }

    fn felt(looks: &[[f32; 2]], what: usize) -> Vec<usize> {
        looks.iter().enumerate().filter(|(_, l)| l[what] > 0.0).map(|(n, _)| n).collect()
    }

    #[test]
    fn a_hit_is_felt_once_and_the_harder_the_more() {
        let light = looks(20, |n, game| game.health = if n < 5 { 200 } else { 190 });
        let hard = looks(20, |n, game| game.health = if n < 5 { 200 } else { 120 });
        assert_eq!((felt(&light, 0), felt(&hard, 0)), (vec![5], vec![5]));
        assert!(light[5][0] < hard[5][0] && hard[5][0] <= 1.0);
        let armour = looks(20, |n, game| game.armour = if n < 5 { 100.0 } else { 80.0 });
        assert_eq!(felt(&armour, 0), [5], "armour takes hits too");
    }

    #[test]
    fn healing_fire_and_a_slow_loss_are_no_hits() {
        assert!(felt(&looks(30, |n, game| game.health = 100 + n as i32 * 3), 0).is_empty(), "healed");
        assert!(felt(&looks(30, |n, game| (game.health, game.burns) = (200 - n as i32 * 5, true)), 0).is_empty(), "on fire");
        assert!(felt(&looks(30, |n, game| game.health = 200 - n as i32), 0).is_empty(), "drowning");
        assert!(felt(&looks(30, |n, game| (game.health, game.car) = (if n < 5 { 200 } else { 120 }, CAR)), 0).is_empty(), "a crash, the title's own");
    }

    #[test]
    fn the_door_of_the_car_just_left_is_felt_as_it_falls_shut() {
        let out = |shut: u64| move |n: u64, game: &mut Game| {
            game.car = if n < 5 { CAR } else { [0; 2] };
            game.open = if (3..shut).contains(&n) { 0.7 } else { 0.0 };
        };
        assert_eq!(felt(&looks(100, out(60)), 1), [60]);
        // Somebody opens and shuts it again: not the player's.
        let again = looks(200, |n, game| { out(60)(n, game); if (90..120).contains(&n) { game.open = 0.5 } });
        assert_eq!(felt(&again, 1), [60]);
        // Jumped out of a car that rolls on; left open; never in one.
        assert!(felt(&looks(100, |n, game| { out(60)(n, game); if n > 30 { game.player[0] = 20.0 } }), 1).is_empty());
        assert!(felt(&looks(600, out(1000)), 1).is_empty());
        assert!(felt(&looks(100, |n, game| game.open = if n < 50 { 0.7 } else { 0.0 }), 1).is_empty());
    }

    fn played(what: usize, hard: f32, title: f32) -> Vec<f32> {
        let mut knocks = Knocks::default();
        knocks.plays[what] = Some((hard, 0));
        let mut frames = vec![[title, -title]; 48_000];
        for block in frames.chunks_mut(480) {
            knocks.play(block, 1.0);
        }
        assert!(!knocks.plays(), "it has ended");
        frames.iter().map(|f| f[0] - title).collect()
    }

    fn peak(of: &[f32]) -> f32 {
        of.iter().fold(0.0, |most, x| x.abs().max(most))
    }

    #[test]
    fn knocks_are_strong_short_and_end_softly() {
        for what in 0..2 {
            let knock = played(what, 1.0, 0.0);
            assert!((0.4..=0.95).contains(&peak(&knock)), "{}", peak(&knock));
            assert!(peak(&played(what, 0.55, 0.0)) < peak(&knock));
            assert!(peak(&knock[14_400..]) < 0.02, "over in 0.3 s");
            let step = knock.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
            assert!(step < 0.05, "no crackle: {step}");
        }
    }

    #[test]
    fn beside_a_strong_effect_of_the_titles_ours_steps_back() {
        assert!(peak(&played(0, 1.0, 0.5)) < 0.45 * peak(&played(0, 1.0, 0.0)));
    }

    #[test]
    fn nothing_changes_what_the_title_plays_without_a_knock() {
        let mut frames = [[0.3, -0.2]; 480];
        Knocks::default().play(&mut frames, 1.0);
        assert_eq!(frames, [[0.3, -0.2]; 480]);
    }
}
