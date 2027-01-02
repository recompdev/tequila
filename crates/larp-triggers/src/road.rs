//! The road in the grips of a DualSense, for both versions: `LARP_DS_ROAD_FEEL=off`, `normal` (the default) or `strong`. The title has nothing for the
//! kind of ground a car drives on; this adds it to what it plays. Each hand has the wheel on its side: with two wheels beside the road only
//! that hand feels the gravel. It is felt more the faster the wheels roll.
//!
//! Which ground lies under a wheel is the title's own word for it (`super::ground`).

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

/// Samples a second, as the haptics' stream has them.
pub const RATE: f32 = 48_000.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Ground {
    #[default]
    Asphalt,
    Paving,
    Dirt,
    Gravel,
    Grass,
    Sand,
    Mud,
    Planks,
    Ice,
}

impl Ground {
    const ALL: [Self; 9] = [Self::Asphalt, Self::Paving, Self::Dirt, Self::Gravel, Self::Grass, Self::Sand, Self::Mud, Self::Planks, Self::Ice];
}

/// The wheel of each side: the ground and the speed (m/s).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rolls(pub [(Ground, f32); 2]);

/// How a ground feels at speed: a rumble (how strong, around which pitch) and single knocks (how strong, their pitch, how many to the metre, and
/// whether they come evenly).
struct Feel {
    rumble: f32,
    around: f32,
    knock: f32,
    pitch: f32,
    per_metre: f32,
    even: bool,
}

const fn feel(ground: Ground) -> Feel {
    let (rumble, around, knock, pitch, per_metre, even) = match ground {
        Ground::Asphalt => (0.085, 85.0, 0.0, 0.0, 0.0, false),
        Ground::Paving => (0.08, 75.0, 0.42, 95.0, 1.2, true),
        Ground::Dirt => (0.19, 48.0, 0.35, 45.0, 0.5, false),
        Ground::Gravel => (0.07, 110.0, 0.45, 165.0, 4.0, false),
        Ground::Grass => (0.17, 38.0, 0.0, 0.0, 0.0, false),
        Ground::Sand => (0.2, 30.0, 0.0, 0.0, 0.0, false),
        Ground::Mud => (0.21, 34.0, 0.25, 35.0, 0.4, false),
        Ground::Planks => (0.05, 80.0, 0.5, 70.0, 0.9, true),
        Ground::Ice => (0.025, 120.0, 0.0, 0.0, 0.0, false),
    };
    Feel { rumble, around, knock, pitch, per_metre, even }
}

/// Slower than this (m/s) nothing is felt, and from this on it is felt whole.
const SLOWEST: f32 = 0.5;
const WHOLE: f32 = 30.0;

/// One hand's wheel.
struct Hand {
    dice: u32,
    ground: Ground,
    /// How strong it is now and is to be: it gets there in some hundredths of a second, so a step between the title's frames is not felt.
    level: f32,
    to: f32,
    /// The rumble's filter, twice: the last two samples of what went in and of what came out of each.
    was: [[f32; 4]; 2],
    /// The knock: its force now and its place in its swing; and the metres to the next one.
    knock: f32,
    swing: f32,
    left: f32,
}

impl Hand {
    const fn new(dice: u32) -> Self {
        Self { dice, ground: Ground::Asphalt, level: 0.0, to: 0.0, was: [[0.0; 4]; 2], knock: 0.0, swing: 0.0, left: 0.0 }
    }

    /// 0 to 1.
    fn roll(&mut self) -> f32 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 17;
        self.dice ^= self.dice << 5;
        self.dice as f32 / u32::MAX as f32
    }

    fn plays(&self) -> bool {
        self.to > 0.0 || self.level > 0.01
    }

    /// Adds its wheel to one side of `frames`.
    fn play(&mut self, frames: &mut [[f32; 2]], side: usize, (ground, speed): (Ground, f32), strength: f32, scale: f32) {
        use std::f32::consts::{FRAC_PI_4, TAU};
        self.to = if speed < SLOWEST { 0.0 } else { (speed / WHOLE).min(1.0).sqrt() };
        if self.to > 0.0 {
            self.ground = ground;
        }
        if !self.plays() {
            *self = Self::new(self.dice);
            return;
        }
        let feel = feel(self.ground);
        // A band-pass, applied twice so that no hiss is left above it, and how strong evenly thrown dice come out of it.
        let turn = TAU * feel.around / RATE;
        let alpha = turn.sin() / 2.0;
        let (b, a1, a2) = (alpha / (1.0 + alpha), -2.0 * turn.cos() / (1.0 + alpha), (1.0 - alpha) / (1.0 + alpha));
        let rumble = feel.rumble / ((1.0f32 / 3.0).sqrt() * (FRAC_PI_4 * feel.around / (RATE / 2.0)).sqrt());
        let (nears, fades) = (1.0 / (0.03 * RATE), (-1.0 / (0.012 * RATE)).exp());
        for frame in frames {
            self.level += (self.to - self.level) * nears;
            let mut y = self.roll() * 2.0 - 1.0;
            for was in &mut self.was {
                let out = b * (y - was[1]) - a1 * was[2] - a2 * was[3];
                *was = [y, was[0], out, was[2]];
                y = out;
            }
            if feel.per_metre > 0.0 && self.to > 0.0 {
                self.left -= speed / RATE;
                if self.left <= 0.0 {
                    let (far, hard) = if feel.even { (1.0, 1.0) } else { (0.3 + 1.4 * self.roll(), 0.5 + 0.5 * self.roll()) };
                    self.left = far / feel.per_metre;
                    (self.knock, self.swing) = (feel.knock * hard, 0.0);
                }
            }
            let knock = self.knock * (TAU * self.swing).sin();
            self.knock *= fades;
            self.swing = (self.swing + feel.pitch / RATE).fract();
            let felt = (rumble * y + knock) * self.level * strength;
            frame[side] += MOST * (felt / MOST).tanh() * scale;
        }
    }
}

/// The road alone never drives the grips harder than this.
const MOST: f32 = 0.9;

/// What the grips play of the road.
pub struct Road {
    hands: [Hand; 2],
}

impl Default for Road {
    fn default() -> Self {
        Self { hands: [Hand::new(0x9e37_79b9), Hand::new(0x6c07_8965)] }
    }
}

impl Road {
    /// Whether [`Self::add`] has something to add now: the stream is to be filled then, also when the title plays nothing.
    pub fn plays(&self) -> bool {
        strength() > 0.0 && (self.hands.iter().any(Hand::plays) || now().is_some_and(|rolls| rolls.0.iter().any(|(_, speed)| *speed >= SLOWEST)))
    }

    /// Adds to `frames` what the wheels roll over now, `scale` times as strong.
    pub fn add(&mut self, frames: &mut [[f32; 2]], scale: f32) {
        if self.plays() {
            self.both(frames, now(), strength(), scale);
        }
    }

    fn both(&mut self, frames: &mut [[f32; 2]], rolls: Option<Rolls>, strength: f32, scale: f32) -> bool {
        let sides = rolls.unwrap_or_default().0;
        for (side, hand) in self.hands.iter_mut().enumerate() {
            hand.play(frames, side, sides[side], strength, scale);
        }
        self.hands.iter().any(Hand::plays)
    }

    #[cfg(test)]
    fn play(&mut self, frames: &mut [[f32; 2]], rolls: Option<Rolls>, strength: f32) -> bool {
        self.both(frames, rolls, strength, 1.0)
    }
}

/// How much stronger "strong" is.
const STRONG: f32 = 1.8;

/// What the player asks for: 0 is none of it.
pub fn strength() -> f32 {
    static ASKED: std::sync::LazyLock<f32> = std::sync::LazyLock::new(|| asks(std::env::var("LARP_DS_ROAD_FEEL").ok().as_deref()));
    *ASKED
}

fn asks(word: Option<&str>) -> f32 {
    match word.map(|word| word.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "no") => 0.0,
        Some("2" | "strong") => STRONG,
        _ => 1.0,
    }
}

/// The ground of one of the title's 178 kinds, by its number; what only wets the ground, and all that is not known, is taken as asphalt. (The
/// numbers are from Enhanced DualSense by lagman, as the rest of `super`.)
fn of_kind(kind: u32) -> Ground {
    match kind {
        4..=11 => Ground::Paving,
        12..=18 | 24 | 53 => Ground::Sand,
        21 | 22 | 26 | 34 | 45..=47 | 50..=52 => Ground::Mud,
        23 => Ground::Ice,
        19 | 20 | 27..=37 | 54 | 85 => Ground::Gravel,
        25 | 38..=44 | 48 | 49 => Ground::Dirt,
        55..=65 | 70..=84 | 86 | 103 => Ground::Grass,
        66..=69 | 89..=102 => Ground::Planks,
        _ => Ground::Asphalt,
    }
}

/// The title's list of its grounds (build 1.0.2.1): a pointer to it.
const GROUNDS: usize = 0xa9b_33c0;

/// The ground with this number of the title's.
fn of_number(base: usize, number: u32) -> Option<Ground> {
    let list = super::read::<usize>(base + GROUNDS).filter(|at| *at != 0)?;
    // The mask of a number, how many there are, the size of one, where the first one is, and the number for no ground.
    let [mask, _, many, size, low, high, none, _] = super::read::<[u32; 8]>(list.wrapping_add(0x10))?;
    let which = number & mask & 0xffff;
    if which >= many || which == none {
        return None;
    }
    let first = low as usize | (high as usize) << 32;
    super::read::<u32>(first.wrapping_add(which as usize * size as usize + 0x40)).map(of_kind)
}

/// What the title's thread last told of the wheels, for the thread that plays: ground and speed of each side, and when.
static TOLD: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
static TOLD_AT: AtomicU64 = AtomicU64::new(0);

fn now() -> Option<Rolls> {
    let at = TOLD_AT.load(Relaxed);
    if at == 0 || super::now_ms().saturating_sub(at) >= super::NEWS_MS {
        return None;
    }
    let side = |n: usize| (Ground::ALL[TOLD[n].load(Relaxed) as usize % Ground::ALL.len()], f32::from_bits(TOLD[n + 2].load(Relaxed)));
    Some(Rolls([side(0), side(1)]))
}

/// The wheel on each side, left first: the title's number of the ground under it and its speed over it (m/s); none in the air.
pub fn rolls(wheels: [Option<(u32, f32)>; 2]) {
    // (The mod this is from has the road in the grips too.)
    if strength() == 0.0 || super::left_to_mod() {
        return;
    }
    let base = super::BASE.load(Relaxed);
    for (n, wheel) in wheels.into_iter().enumerate() {
        let (ground, speed) = wheel.map_or((Ground::Asphalt, 0.0), |(number, speed)| (of_number(base, number).unwrap_or_default(), speed.abs()));
        let is = Ground::ALL.iter().position(|g| *g == ground).unwrap_or(0) as u32;
        if TOLD[n].swap(is, Relaxed) != is {
            tracing::debug!(side = n, ?ground, "road feel: another ground");
        }
        TOLD[n + 2].store(speed.to_bits(), Relaxed);
    }
    TOLD_AT.store(super::now_ms().max(1), Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    const KMH: f32 = 1.0 / 3.6;

    fn on(ground: Ground, kmh: f32) -> Option<Rolls> {
        Some(Rolls([(ground, kmh * KMH); 2]))
    }

    /// Two seconds of it, without the first half second, in the blocks the stream asks for.
    fn felt(rolls: Option<Rolls>, strength: f32) -> Vec<[f32; 2]> {
        let mut road = Road::default();
        let mut all = vec![[0.0; 2]; 2 * RATE as usize];
        for block in all.chunks_mut(480) {
            road.play(block, rolls, strength);
        }
        all.split_off(RATE as usize / 2)
    }

    fn level(frames: &[[f32; 2]], hand: usize) -> f32 {
        (frames.iter().map(|f| f[hand] * f[hand]).sum::<f32>() / frames.len() as f32).sqrt()
    }

    /// How often a second it swings.
    fn pitch(frames: &[[f32; 2]]) -> f32 {
        let turns = frames.windows(2).filter(|w| w[0][0] < 0.0 && w[1][0] >= 0.0).count();
        turns as f32 * RATE / frames.len() as f32
    }

    #[test]
    fn nothing_is_added_standing_still_or_without_a_car() {
        for rolls in [None, on(Ground::Gravel, 0.0), on(Ground::Gravel, 1.0)] {
            let mut frames = [[0.25; 2]; 480];
            assert!(!Road::default().play(&mut frames, rolls, 1.0));
            assert_eq!(frames, [[0.25; 2]; 480]);
        }
    }

    #[test]
    fn dirt_gravel_and_grass_are_felt_more_than_asphalt() {
        let of = |ground| level(&felt(on(ground, 60.0), 1.0), 0);
        let asphalt = of(Ground::Asphalt);
        assert!(asphalt > 0.04, "{asphalt}");
        for ground in [Ground::Dirt, Ground::Gravel, Ground::Grass, Ground::Sand, Ground::Paving] {
            assert!(of(ground) > 1.4 * asphalt, "{ground:?}: {} to {asphalt}", of(ground));
        }
        assert!(of(Ground::Ice) < 0.6 * asphalt);
    }

    #[test]
    fn the_grounds_do_not_feel_alike() {
        let of = |ground| pitch(&felt(on(ground, 60.0), 1.0));
        let (asphalt, dirt, gravel, sand) = (of(Ground::Asphalt), of(Ground::Dirt), of(Ground::Gravel), of(Ground::Sand));
        assert!(sand < dirt && dirt < 0.8 * asphalt && asphalt < 0.9 * gravel, "{sand} {dirt} {asphalt} {gravel}");
    }

    #[test]
    fn faster_and_strong_are_felt_more_and_nothing_is_cut_off() {
        for ground in Ground::ALL {
            let of = |kmh, strength| felt(on(ground, kmh), strength);
            assert!(level(&of(120.0, 1.0), 0) > 1.2 * level(&of(20.0, 1.0), 0), "{ground:?}");
            let strong = of(120.0, STRONG);
            assert!(level(&strong, 0) > 1.3 * level(&of(120.0, 1.0), 0), "{ground:?}");
            assert!(strong.iter().flatten().all(|x| x.abs() <= 0.95), "{ground:?}");
        }
    }

    #[test]
    fn each_hand_has_its_own_wheel() {
        let frames = felt(Some(Rolls([(Ground::Asphalt, 20.0), (Ground::Gravel, 20.0)])), 1.0);
        assert!(level(&frames, 1) > 1.4 * level(&frames, 0));
    }

    #[test]
    fn it_fades_out_when_the_car_is_gone() {
        let mut road = Road::default();
        let mut block = [[0.0; 2]; 480];
        for _ in 0..50 {
            assert!(road.play(&mut block, on(Ground::Dirt, 80.0), 1.0));
        }
        let plays = (0..100).take_while(|_| road.play(&mut block, None, 1.0)).count();
        assert!((2..50).contains(&plays), "{plays} blocks of 10 ms");
    }

    #[test]
    fn it_is_added_to_what_the_title_plays() {
        let (mut alone, mut both) = ([[0.0; 2]; 480], [[0.5, -0.5]; 480]);
        Road::default().play(&mut alone, on(Ground::Dirt, 80.0), 1.0);
        Road::default().play(&mut both, on(Ground::Dirt, 80.0), 1.0);
        for (a, b) in alone.iter().zip(&both) {
            assert!((a[0] + 0.5 - b[0]).abs() < 1e-6 && (a[1] - 0.5 - b[1]).abs() < 1e-6);
        }
    }

    #[test]
    fn the_titles_kinds_of_ground_are_known() {
        let kinds = [(2, Ground::Asphalt), (3, Ground::Asphalt), (7, Ground::Paving), (14, Ground::Sand), (23, Ground::Ice), (27, Ground::Gravel),
            (31, Ground::Gravel), (38, Ground::Dirt), (46, Ground::Mud), (55, Ground::Grass), (89, Ground::Planks), (93, Ground::Planks), (9999, Ground::Asphalt)];
        for (kind, ground) in kinds {
            assert_eq!(of_kind(kind), ground, "{kind}");
        }
    }

    #[test]
    fn it_is_on_for_everyone_who_does_not_ask_otherwise() {
        assert_eq!(["0", "off", " Off ", "no"].map(|word| asks(Some(word))), [0.0; 4]);
        assert_eq!((asks(None), asks(Some(""))), (1.0, 1.0));
        assert_eq!((asks(Some("1")), asks(Some(" normal ")), asks(Some("Strong"))), (1.0, 1.0, STRONG));
    }
}
