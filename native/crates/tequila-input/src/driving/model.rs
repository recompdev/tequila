//! What a car does, as shaking of the two triggers. Nothing in here knows of the title or of a pad: cars in, [`Shake`]s out.
//!
//! - L2: the anti-lock at work, then wheels that slip or stand still under the brakes;
//! - R2: driven wheels that spin, and a knock at each change of gear;
//! - each side's wheels: knocks of rough ground;
//! - both: a crash, or a hard landing.
//!
//! Backwards the pedals change places. A trigger does one thing at a time, the hardest. What the wheels do and from when on it counts is after
//! ImpulseTriggersVI by okone1995 as Darner has it (`impulse/wheels.rs`, GPL-3.0-or-later). Darner's model guesses gears by the speed, and a crash by two
//! readings that follow each other, so that it depends on the frame rate; here the gear is the title's, and a crash is measured over a time.
//! ImpulseTriggersVI has the rules for wheels that slip from DriveLab (MIT; LICENSES/DriveLab.txt).

use super::car::{Car, MOST, Wheel};

/// How hard a trigger shakes, 1 to 8 (0: not at all), and how often a second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Shake {
    pub(super) amplitude: u8,
    pub(super) hertz: u8,
}

/// Times are in microseconds.
const MS: u64 = 1_000;
/// After such a gap the car is looked at anew.
const GAP: u64 = 250 * MS;

/// The anti-lock lets go and takes hold again many times a second: it is at work until it has not been for so long.
const ANTI_LOCK: Shake = Shake { amplitude: 5, hertz: 15 };
const ANTI_LOCK_HOLDS: u64 = 150 * MS;
/// Slipping under the brakes, from hardly to standing still.
const SLIDE_HERTZ: u8 = 40;
const SPIN_HERTZ: u8 = 30;
/// Slip counts from the first on, and goes on until the second.
const SLIPS: [f32; 2] = [0.18, 0.10];
/// Slip this hard is told sooner.
const HARD: f32 = 0.65;
/// So long it has to last (a kerb does not), hard slip only so long, and it is felt so long after.
const LASTS: [u64; 2] = [60 * MS, 20 * MS];
const HOLDS: u64 = 80 * MS;

const UP: Shake = Shake { amplitude: 4, hertz: 30 };
const DOWN: Shake = Shake { amplitude: 3, hertz: 30 };
const SHIFT: u64 = 70 * MS;

/// Springs that move this fast are rough ground, and this fast the roughest (m/s); a knock, and how long after one the next may come.
const ROUGH: [f32; 2] = [0.6, 3.0];
const KNOCK: u64 = 45 * MS;
const KNOCK_HERTZ: u8 = 45;
const NEXT_KNOCK: u64 = 110 * MS;
/// (The title moves its cars in steps of its own; a time shorter than one would say nothing or too much.)
const SPRING_TIME: u64 = 15 * MS;

/// A change of speed over about 50 ms that no brakes and no bend bring about, and that of the hardest crash (m/s). Beyond the last somebody put the car
/// elsewhere.
const CRASH: [f32; 3] = [3.5, 12.0, 80.0];
const CRASH_TIME: [u64; 2] = [45 * MS, 130 * MS];
const CRASH_LASTS: u64 = 250 * MS;
const CRASH_HERTZ: u8 = 25;
/// Speeds are kept so often.
const KEPT: u64 = 4 * MS;

/// How far `v` is from `from` to `to`, 0 to 1.
fn part(v: f32, [from, to]: [f32; 2]) -> f32 {
    ((v - from) / (to - from)).clamp(0.0, 1.0)
}

/// Shaking for a time.
#[derive(Clone, Copy, Debug, Default)]
struct Pulse {
    from: u64,
    until: u64,
    shake: Shake,
    /// It becomes weaker to its end.
    fades: bool,
}

impl Pulse {
    fn at(&self, now: u64) -> Shake {
        if now >= self.until {
            return Shake::default();
        }
        let left = if self.fades { (self.until - now) as f32 / (self.until - self.from) as f32 } else { 1.0 };
        Shake { amplitude: (f32::from(self.shake.amplitude) * left).ceil() as u8, ..self.shake }
    }
}

/// Something that has to last before it counts, and goes on a little after.
#[derive(Clone, Copy, Debug, Default)]
struct Lasting {
    since: Option<u64>,
    until: u64,
    level: f32,
}

impl Lasting {
    fn is_on(&self, now: u64) -> bool {
        now < self.until
    }

    /// The slip now (none: no wheel does it); its level, 0 to 1, while it counts.
    fn next(&mut self, slip: Option<f32>, now: u64) -> Option<f32> {
        match slip {
            None => self.since = None,
            Some(slip) => {
                let lasted = now - *self.since.get_or_insert(now);
                if self.is_on(now) || lasted >= LASTS[usize::from(slip >= HARD)] {
                    self.until = now + HOLDS;
                    self.level = part(slip, [SLIPS[1], 0.9]);
                }
            }
        }
        self.is_on(now).then_some(self.level)
    }
}

/// What the car did since somebody asked last, for the log.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Told {
    /// The fastest spring, m/s, and the greatest change of speed within 50 ms, m/s.
    pub(super) springs: f32,
    pub(super) change: f32,
    /// The hardest slip under the brakes, and that of the driven wheels.
    pub(super) slide: f32,
    pub(super) spin: f32,
    /// Readings with the anti-lock at work; changes of gear; knocks; crashes.
    pub(super) anti_lock: u32,
    pub(super) shifts: u32,
    pub(super) knocks: u32,
    pub(super) crashes: u32,
}

#[derive(Debug, Default)]
pub(super) struct Model {
    number: u32,
    last: u64,
    anti_lock_until: u64,
    slides: Lasting,
    spins: Lasting,
    gear: i32,
    shift: Pulse,
    springs: (u64, [Option<f32>; MOST]),
    knocks: [Pulse; 2],
    speeds: [Option<(u64, [f32; 3])>; 24],
    next_speed: usize,
    crash: Pulse,
    pub(super) told: Told,
}

/// The slip of a wheel that is under the brakes, or that its engine turns too fast; none: it rolls. `on`: it did so before.
fn slip(w: &Wheel, brakes: bool, on: bool) -> Option<f32> {
    let (road, rolling) = (w.road.abs(), w.rolling.abs());
    if !w.touches || !w.sound {
        return None;
    }
    let slip = if brakes { -w.slip } else { w.slip };
    let is = if brakes { road >= 3.0 && road - rolling >= 1.0 } else { w.driven && rolling - road >= 1.0 && (road >= 1.0 || rolling >= 3.0) };
    (is && slip >= SLIPS[usize::from(on)]).then_some(slip.min(1.0))
}

impl Model {
    /// L2 and R2 for the car at `now`; none: there is no car.
    pub(super) fn next(&mut self, car: Option<&Car>, now: u64) -> [Shake; 2] {
        let Some(car) = car else {
            *self = Self { told: self.told, ..Self::default() };
            return [Shake::default(); 2];
        };
        if car.number != self.number || now.saturating_sub(self.last) > GAP || now < self.last {
            *self = Self { number: car.number, gear: car.gear.map_or(0, |g| g[0]), told: self.told, ..Self::default() };
        }
        self.last = now;
        let crash = self.crash(car, now);
        let (brakes, drives) = (self.brakes(car, now), self.drives(car, now));
        let shift = self.shift(car, now);
        let knocks = self.knocks(car, now);
        let backwards = car.forward < -1.0;
        let feet = if backwards { [drives, brakes] } else { [brakes, drives] };
        [0, 1].map(|side| {
            // (Of two as hard the first counts.)
            let all = [crash, feet[side], if side == 1 { shift } else { Shake::default() }, knocks[side]];
            all.into_iter().rev().max_by_key(|s| s.amplitude).unwrap_or_default()
        })
    }

    fn brakes(&mut self, car: &Car, now: u64) -> Shake {
        if car.forward.abs() >= 1.5 && car.wheels().iter().any(|w| w.touches && w.anti_lock) {
            self.anti_lock_until = now + ANTI_LOCK_HOLDS;
            self.told.anti_lock += 1;
        }
        let on = self.slides.is_on(now);
        let hardest = car.wheels().iter().filter_map(|w| slip(w, true, on)).max_by(f32::total_cmp);
        self.told.slide = self.told.slide.max(hardest.unwrap_or(0.0));
        let slides = self.slides.next(hardest, now);
        match slides {
            _ if now < self.anti_lock_until => ANTI_LOCK,
            Some(level) => Shake { amplitude: 3 + (3.0 * level).round() as u8, hertz: SLIDE_HERTZ },
            None => Shake::default(),
        }
    }

    fn drives(&mut self, car: &Car, now: u64) -> Shake {
        let on = self.spins.is_on(now);
        let hardest = car.wheels().iter().filter_map(|w| slip(w, false, on)).max_by(f32::total_cmp);
        self.told.spin = self.told.spin.max(hardest.unwrap_or(0.0));
        let level = self.spins.next(hardest, now);
        level.map_or(Shake::default(), |level| Shake { amplitude: 2 + (4.0 * level).round() as u8, hertz: SPIN_HERTZ })
    }

    fn shift(&mut self, car: &Car, now: u64) -> Shake {
        let Some([is, ..]) = car.gear else { return Shake::default() };
        let was = std::mem::replace(&mut self.gear, is);
        // (Setting off, and between forwards and backwards, there is nothing to feel.)
        if is != was && is >= 1 && was >= 1 && car.forward.abs() >= 2.0 {
            self.shift = Pulse { from: now, until: now + SHIFT, shake: if is > was { UP } else { DOWN }, fades: false };
            self.told.shifts += 1;
        }
        self.shift.at(now)
    }

    fn knocks(&mut self, car: &Car, now: u64) -> [Shake; 2] {
        let (then, before) = self.springs;
        if now - then >= SPRING_TIME {
            let is: [Option<f32>; MOST] = std::array::from_fn(|i| car.wheels().get(i).filter(|w| w.touches).map(|w| w.spring));
            self.springs = (now, is);
            let time = (now - then) as f32 / 1e6;
            for (side, knock) in self.knocks.iter_mut().enumerate() {
                let moves = is.iter().zip(&before).zip(car.wheels()).filter(|(_, w)| w.left == (side == 0));
                let fastest = moves.filter_map(|((is, was), _)| Some(((*is)? - (*was)?).abs() / time)).fold(0.0, f32::max);
                self.told.springs = self.told.springs.max(fastest);
                if fastest >= ROUGH[0] && car.forward.abs() >= 3.0 && now >= knock.from + NEXT_KNOCK {
                    let amplitude = 1 + (2.0 * part(fastest, ROUGH)).round() as u8;
                    *knock = Pulse { from: now, until: now + KNOCK, shake: Shake { amplitude, hertz: KNOCK_HERTZ }, fades: false };
                    self.told.knocks += 1;
                }
            }
        }
        self.knocks.map(|k| k.at(now))
    }

    fn crash(&mut self, car: &Car, now: u64) -> Shake {
        let ago = |at: u64| (CRASH_TIME[0]..=CRASH_TIME[1]).contains(&(now - at));
        let before = self.speeds.iter().flatten().filter(|(at, _)| ago(*at)).max_by_key(|(at, _)| *at);
        let change = before.map_or(0.0, |(_, was)| was.iter().zip(car.velocity).map(|(was, is)| (is - was).powi(2)).sum::<f32>().sqrt());
        let newest = self.speeds.iter().flatten().map(|(at, _)| *at).max();
        if newest.is_none_or(|at| now - at >= KEPT) {
            self.speeds[self.next_speed] = Some((now, car.velocity));
            self.next_speed = (self.next_speed + 1) % self.speeds.len();
        }
        self.told.change = self.told.change.max(change);
        if (CRASH[0]..CRASH[2]).contains(&change) {
            let amplitude = 4 + (4.0 * part(change, [CRASH[0], CRASH[1]])).round() as u8;
            let under_way = self.crash.at(now).amplitude;
            if amplitude > under_way {
                self.told.crashes += u32::from(under_way == 0);
                self.crash = Pulse { from: now, until: now + CRASH_LASTS, shake: Shake { amplitude, hertz: CRASH_HERTZ }, fades: true };
            }
        }
        self.crash.at(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A part of a drive: so many frames of so many milliseconds in which the car does this.
    #[derive(Clone, Copy)]
    struct Leg {
        /// The speed at its beginning and at its end, m/s.
        from: f32,
        to: f32,
        /// The slip of the driven wheels, and of all under the brakes.
        spin: f32,
        slide: f32,
        anti_lock: bool,
        gear: i32,
        /// How far the springs of the left wheels jump up and down from one hundredth of a second to the next, in metres.
        rough: f32,
        flies: bool,
        ms: u32,
    }

    const CRUISE: Leg = Leg { from: 20.0, to: 20.0, spin: 0.0, slide: 0.0, anti_lock: false, gear: 4, rough: 0.0, flies: false, ms: 500 };

    fn car(leg: &Leg, t: f32, ms: u64) -> Car {
        let speed = leg.from + (leg.to - leg.from) * t;
        let mut car = Car { number: 7, velocity: [0.0, speed, 0.0], forward: speed, gear: Some([leg.gear, leg.gear, 6]), count: 4, ..Car::default() };
        for (i, w) in car.wheels.iter_mut().take(4).enumerate() {
            let driven = i >= 2;
            let slip = if driven && leg.spin > 0.0 { leg.spin } else { -leg.slide };
            *w = Wheel {
                driven,
                left: i % 2 == 0,
                touches: !leg.flies,
                anti_lock: leg.anti_lock && ms % 60 < 30,
                rolling: speed * (1.0 + slip),
                road: speed,
                slip,
                sound: true,
                spring: 0.08 + if i % 2 == 0 && ms / 20 % 2 == 0 { leg.rough } else { 0.0 },
            };
        }
        car
    }

    /// The drive at so many frames a second: what each trigger did in each leg, hardest first, without doubles.
    fn drive(legs: &[Leg], fps: u64) -> Vec<[Vec<Shake>; 2]> {
        let (mut model, mut now, mut all) = (Model::default(), 1_000_000, Vec::new());
        for leg in legs {
            let mut felt = [Vec::new(), Vec::new()];
            let (began, takes) = (now, u64::from(leg.ms) * MS);
            while now < began + takes {
                let does = model.next(Some(&car(leg, (now - began) as f32 / takes as f32, now / MS)), now);
                for (felt, shake) in felt.iter_mut().zip(does) {
                    if shake.amplitude > 0 && !felt.contains(&shake) {
                        felt.push(shake);
                    }
                }
                now += 1_000_000 / fps;
            }
            felt.iter_mut().for_each(|f| f.sort_by_key(|s| std::cmp::Reverse(s.amplitude)));
            all.push(felt);
        }
        all
    }

    const NOTHING: [Shake; 0] = [];

    fn shake(amplitude: u8, hertz: u8) -> Shake {
        Shake { amplitude, hertz }
    }

    /// The same drive at every frame rate: numbers in, what the triggers do out.
    #[test]
    fn a_whole_drive_as_a_table() {
        let legs = [
            // Sets off with wheels that spin, changes up twice, cruises.
            Leg { from: 2.0, to: 8.0, spin: 0.7, gear: 1, ..CRUISE },
            Leg { from: 8.0, to: 10.0, gear: 1, ..CRUISE },
            Leg { from: 10.0, to: 14.0, gear: 2, ..CRUISE },
            Leg { from: 14.0, to: 20.0, gear: 3, ..CRUISE },
            Leg { gear: 3, ..CRUISE },
            // Brakes: at first only firmly (8 m/s2), then so that the anti-lock works, and down a gear.
            Leg { to: 16.0, gear: 3, ..CRUISE },
            Leg { from: 16.0, to: 11.0, slide: 0.12, anti_lock: true, gear: 3, ..CRUISE },
            Leg { from: 11.0, to: 11.0, gear: 3, ..CRUISE },
            Leg { from: 11.0, to: 11.0, gear: 2, ..CRUISE },
            // Rough ground under the left wheels, then a wall.
            Leg { from: 11.0, to: 11.0, rough: 0.03, gear: 2, ..CRUISE },
            Leg { from: 11.0, to: 11.0, gear: 2, ..CRUISE },
            Leg { from: 1.0, to: 1.0, gear: 2, ..CRUISE },
            Leg { from: 1.0, to: 1.0, gear: 1, ..CRUISE },
        ];
        for fps in [30, 60, 120, 144, 240] {
            let felt = drive(&legs, fps);
            let spin = shake(5, 30);
            assert_eq!(felt[0], [vec![], vec![spin]], "{fps}: setting off");
            assert!(felt[1][1].iter().all(|s| *s == spin) && felt[1][0].is_empty(), "{fps}: it goes on a moment: {:?}", felt[1]);
            for leg in [2, 3] {
                assert_eq!(felt[leg], [vec![], vec![UP]], "{fps}: changing up");
            }
            for leg in [4, 5] {
                assert_eq!(felt[leg], [NOTHING, NOTHING], "{fps}: leg {leg}, cruising and firm brakes");
            }
            assert_eq!(felt[6], [vec![ANTI_LOCK], vec![]], "{fps}: the anti-lock");
            assert_eq!(felt[8], [vec![], vec![DOWN]], "{fps}: changing down");
            assert!(matches!(felt[9][0][..], [Shake { amplitude: 1 | 2, hertz: KNOCK_HERTZ }, ..]) && felt[9][1].is_empty(), "{fps}: the left side: {:?}", felt[9]);
            assert!(felt[11].iter().all(|side| side[0] == shake(7, CRASH_HERTZ) && side.last().unwrap().amplitude == 1), "{fps}: the wall: {:?}", felt[11]);
            assert_eq!(felt[12], [NOTHING, NOTHING], "{fps}: standing nearly still a change of gear is none");
        }
    }

    #[test]
    fn wheels_that_stand_still_shake_harder_than_those_that_slip() {
        let brakes = |slide: f32| drive(&[CRUISE, Leg { slide, ..CRUISE }], 120)[1].clone();
        assert_eq!(brakes(0.12), [NOTHING, NOTHING], "what brakes always do");
        assert_eq!(brakes(0.2), [vec![shake(3, SLIDE_HERTZ)], vec![]]);
        assert_eq!(brakes(1.0), [vec![shake(6, SLIDE_HERTZ)], vec![]]);
    }

    #[test]
    fn a_moment_of_slip_is_none_and_hard_slip_counts_sooner() {
        for (spin, ms, felt) in [(0.3, 40, false), (0.3, 100, true), (0.9, 15, false), (0.9, 40, true)] {
            let legs = [CRUISE, Leg { spin, ms, ..CRUISE }, CRUISE];
            let all = drive(&legs, 200);
            assert_eq!(!(all[1][1].is_empty() && all[2][1].is_empty()), felt, "{spin} for {ms} ms");
        }
    }

    #[test]
    fn backwards_the_pedals_change_places() {
        let back = Leg { from: -6.0, to: -6.0, gear: 0, ..CRUISE };
        let felt = drive(&[back, Leg { anti_lock: true, ..back }, back, Leg { spin: 0.5, ..back }], 120);
        assert_eq!(felt[1], [vec![], vec![ANTI_LOCK]]);
        assert!(felt[3][1].is_empty() && felt[3][0].iter().all(|s| s.hertz == SPIN_HERTZ) && !felt[3][0].is_empty(), "{:?}", felt[3]);
    }

    #[test]
    fn in_the_air_only_the_landing_is_felt() {
        let mut model = Model::default();
        let mut felt = Vec::new();
        for i in 0..240u64 {
            // A second of falling, with wheels that spin; then the ground.
            let flies = (60..180).contains(&i);
            let mut c = car(&Leg { spin: if flies { 0.9 } else { 0.0 }, flies, ..CRUISE }, 0.0, i * 8);
            c.velocity[2] = if flies { -9.81 * (i - 60) as f32 / 120.0 } else { 0.0 };
            felt.push(model.next(Some(&c), i * 1_000_000 / 120));
        }
        assert!(felt[..180].iter().all(|f| *f == [Shake::default(); 2]));
        assert!(felt[180..].iter().any(|f| f[0].amplitude >= 6 && f[0] == f[1]), "{:?}", &felt[180..200]);
        assert_eq!(felt[239], [Shake::default(); 2]);
    }

    /// Hard bends, hard brakes and a full spin are no crash; being put elsewhere is none either.
    #[test]
    fn only_a_blow_is_a_crash() {
        let feel = |velocity: fn(f32) -> [f32; 3], fps: u64| {
            let (mut model, base) = (Model::default(), car(&CRUISE, 0.0, 0));
            (0..fps).map(|i| model.next(Some(&Car { velocity: velocity(i as f32 / fps as f32), ..base }), i * 1_000_000 / fps)[0].amplitude).max().unwrap()
        };
        for fps in [30, 60, 120, 240] {
            assert_eq!(feel(|t| [20.0 * (1.2 * t).sin(), 20.0 * (1.2 * t).cos(), 0.0], fps), 0, "2.4 g in a bend");
            assert_eq!(feel(|t| [0.0, 40.0 - 14.0 * t, 0.0], fps), 0, "brakes");
            assert_eq!(feel(|t| if t < 0.5 { [0.0, 20.0, 0.0] } else { [0.0, 320.0, 0.0] }, fps), 0, "put elsewhere");
            assert!((4..=5).contains(&feel(|t| if t < 0.5 { [0.0, 20.0, 0.0] } else { [4.5, 20.0, 0.0] }, fps)), "a push from the side");
            assert_eq!(feel(|t| if t < 0.5 { [0.0, 30.0, 0.0] } else { [0.0, 0.0, 0.0] }, fps), 8, "a wall");
        }
    }

    #[test]
    fn another_car_a_gap_or_none_begins_anew() {
        let mut model = Model::default();
        let spins = car(&Leg { spin: 0.9, ..CRUISE }, 0.0, 0);
        let feel = |model: &mut Model, car: Option<&Car>, from: u64| (0..10).map(|i| model.next(car, from + i * 8 * MS)[1].amplitude).collect::<Vec<_>>();
        assert!(feel(&mut model, Some(&spins), 1_000 * MS)[9] > 0);
        assert_eq!(model.next(None, 1_080 * MS), [Shake::default(); 2]);
        assert_eq!(model.next(Some(&spins), 1_088 * MS), [Shake::default(); 2], "after no car");
        assert!(feel(&mut model, Some(&spins), 1_096 * MS)[9] > 0);
        // Another one, in another gear and at another speed: no crash, no change of gear.
        let other = Car { number: 8, gear: Some([1, 1, 5]), ..car(&Leg { from: 5.0, to: 5.0, ..CRUISE }, 0.0, 0) };
        assert!(feel(&mut model, Some(&other), 1_176 * MS).iter().all(|a| *a == 0));
        let shifted = Car { gear: Some([3, 3, 5]), velocity: [0.0; 3], ..other };
        assert!(feel(&mut model, Some(&shifted), 3_000 * MS).iter().all(|a| *a == 0), "after a gap");
        assert_eq!(model.next(Some(&shifted), 10), [Shake::default(); 2], "a clock that goes back");
    }

    #[test]
    fn a_car_without_a_gearbox_changes_none() {
        let mut model = Model::default();
        let mut c = car(&CRUISE, 0.0, 0);
        for (i, gear) in [None, Some([2, 2, 6]), None, Some([2, 2, 6])].into_iter().enumerate() {
            c.gear = gear;
            let felt = model.next(Some(&c), (i as u64 + 1) * 16 * MS);
            assert_eq!(felt[1].amplitude, 0, "{i}");
        }
    }
}
