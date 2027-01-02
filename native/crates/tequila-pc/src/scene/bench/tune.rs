//! "Tune my PC" (F10): a short search for the best-looking settings that reach a frame rate on this PC. One start of the benchmark, at the first of its
//! places, in the copy of the player's saves as every run of it. From Xiaohu v4.3.0 (`scene/bench/tune.rs`, `larpxiaohu/xiaohu-launcher`,
//! GPL-3.0-or-later), fitted to this benchmark's camera and clock, its settings and its limit of 240 frames a second.
//!
//! It begins from what the player has. Two equal rounds say how far two measures of the same thing are apart here: a set that is better by no more than
//! that is not better, and is put back. One round with fewer pixels says whether the card is the limit or the processor: where the processor is, nothing
//! that only the card has to do with (the size that is drawn, the textures) is lowered, and the result says so. Then one thing after the other goes a step
//! down, what costs the picture least first, until the goal is reached or nothing is left; what was picked is measured once more.
//!
//! Every value here can be changed while the game runs, so there is one start and no more. Nothing is ever turned on: each step is a lower value of a
//! setting that this PC shows and that no variable holds. Nothing is written but the results, into the copy: the player's settings are changed by F10
//! once the game is theirs again (`panels/tequila/tune_page.rs`).
use std::path::Path;

use super::super::Step;
use super::{Bench, Measure};

/// What a round takes beside the times below (pipelines are to have stood still for three seconds), and the way to the place.
const BETWEEN: u128 = 3_000;
const TRAVELS: u128 = 10_000;

/// After a change, before it is measured (a new size of the picture counts up to 2.5 s after it is set: `settings::GATHERED_FOR`); how long a round is;
/// the check of what was picked.
const SETTLES: u128 = 5_000;
const MEASURES: u128 = 8_000;
const CHECKS: u128 = 12_000;
/// Before the first round: the place has only just been reached, and for some seconds more of it is loaded. (On the bench the first round had 46.7
/// frames a second after 5 s and the second, of the same settings, 57.9.)
const WARMS: u128 = 12_000;
/// The most steps down it tries.
const MOST_TRIES: usize = 6;
/// A round with lower settings that is slower by so much than the one before it, or two equal rounds so far apart twice over: the frame rate moves by
/// itself (another program at work, or the street filling up), and the numbers are rough. (On the bench, beside other work, the same settings at the
/// same place had 51, 60 and 69 frames a second in three runs, and a shorter view was once 9 hundredths slower than the full one.)
const UNSTEADY: f32 = 0.08;
/// With fewer pixels the frames are to be so many more before the card is called the limit. (On the bench the round with 44 hundredths fewer pixels
/// had 4 to 13 hundredths more frames at 2560x1440 with rays, and 10 at 1280x720 on six processors, where the processor was to be the limit: a small
/// gain says little, and between it and none at all nothing is said.)
const CARD_GAINS: f32 = 0.08;
/// Two equal rounds are taken for so far apart at the least.
const LEAST_NOISE: f32 = 0.02;
/// What a start of the game takes, about: there is one into the run and one back.
const START: u128 = 60_000;
/// The slowest hundredth of the frames is to reach so much of the goal. (It was 0.8: on the bench 69 frames a second with a 1% low of 44 then
/// missed the goal of 60, and the picture went from Quality to Performance for a 1% low of 48. Nobody who asks for 60 wants that.)
const LOW: f32 = 0.7;
/// The goals there can be. The benchmark measures with the frame-rate cap at its highest choice, so nothing above that is ever seen.
pub(crate) const FEWEST: u32 = 20;
pub(crate) const MOST: u32 = 240;

/// How far a run is, for the player to read.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Told {
    /// The round that comes now, from one on, and how many there are at the most.
    pub(crate) nth: usize,
    pub(crate) of: usize,
    /// What it tries in the place of what there is; none: that.
    pub(crate) tries: Option<(&'static str, &'static str)>,
    /// What was picked is checked.
    pub(crate) checks: bool,
}

/// The 1% low a goal asks for, in frames a second: for the card to say.
pub(crate) fn low_of(goal: u32) -> u32 {
    (LOW * goal as f32).round() as u32
}
/// The fewest pixels the look at the limit is made with, and the lowest the search goes.
const PROBE: (&str, &str, f64) = ("upscaler_mode", "performance", 0.5);

/// What one of them takes work off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Limit {
    Card,
    Processor,
}

/// Something that is lowered: the settings it is, its values from the best picture down, and what a step down costs the picture.
struct Lever {
    keys: &'static [&'static str],
    relieves: Limit,
    weight: f32,
    /// A value's text and its number.
    steps: &'static [(&'static str, f64)],
    /// A larger number is the better picture.
    more_is_better: bool,
}

/// What costs the picture least is first. (The weights are those of the benchmark's own steps.)
static LEVERS: [Lever; 4] = [
    Lever { keys: &["crowd_density", "traffic_density"], relieves: Limit::Processor, weight: 0.6, steps: &[("65%", 0.65), ("40%", 0.40)], more_is_better: true },
    Lever { keys: &["draw_scale"], relieves: Limit::Processor, weight: 0.7, steps: &[("80%", 0.80), ("60%", 0.60)], more_is_better: true },
    Lever { keys: &["texture_detail"], relieves: Limit::Card, weight: 0.8, steps: &[("1 level down", 1.0), ("2 levels down", 2.0)], more_is_better: false },
    Lever { keys: &["upscaler_mode"], relieves: Limit::Card, weight: 1.0, steps: &[("quality", 2.0 / 3.0), ("balanced", 0.58), PROBE_STEP], more_is_better: true },
];
const PROBE_STEP: (&str, f64) = (PROBE.1, PROBE.2);

/// What the player has of one setting.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Own {
    /// Its number now; none: nobody knows it, so nobody knows what is lower.
    pub(crate) value: Option<f64>,
    /// The word that makes it what it was again.
    pub(crate) back: String,
    /// The player chose it.
    pub(crate) by_hand: bool,
    /// A variable from outside holds it, or nothing would bring it back.
    pub(crate) held: bool,
}

/// What this PC's settings say of one: none where it is not shown here.
pub(crate) fn own(key: &str) -> Option<Own> {
    let all = crate::settings::shown();
    let is = all.iter().find(|is| is.def.key == key)?;
    let number = |text: &str| {
        let named = is.def.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text.trim())).map(|c| c.value);
        named.or_else(|| text.trim().strip_suffix('%').and_then(|n| n.trim().parse::<f64>().ok()).map(|n| n / 100.0)).or_else(|| text.trim().parse().ok())
    };
    let value = match is.pick {
        Some(i) => Some(is.def.choices[i].value),
        None => number(&is.usual),
    };
    let back = is.pick.map_or("default", |i| is.def.choices[i].text).to_owned();
    // (A size between the menu's steps, from the launcher's slider: no word of the menu's brings it back, so it is left alone.)
    let between = is.pick.is_none() && key == PROBE.0 && is.usual.trim().parse::<f64>().is_ok();
    Some(Own { value, back, by_hand: is.pick.is_some() || between, held: is.fixed.is_some() || between })
}

/// The settings it would lower but for the player's own choice of them, by their keys.
pub(crate) fn by_hand(own: impl Fn(&str) -> Option<Own>) -> Vec<&'static str> {
    LEVERS.iter().flat_map(|lever| lever.keys).copied().filter(|key| own(key).is_some_and(|own| own.by_hand || own.held)).collect()
}

/// How long all of it takes at the most, in minutes: the two starts, the way there and every round.
pub(crate) fn minutes() -> u32 {
    let round = BETWEEN + SETTLES + MEASURES;
    let run = TRAVELS + (WARMS - SETTLES) + (3 + MOST_TRIES as u128) * round + BETWEEN + SETTLES + CHECKS;
    (2 * START + run).div_ceil(60_000) as u32
}

/// What a round measured, and what the game had of the card's memory then and might have had (bytes).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Round {
    m: Measure,
    memory: Option<[u64; 2]>,
}

/// One lever as this run has it: the steps that are lower than what the player has, and how many of them count.
struct Has {
    lever: &'static Lever,
    steps: Vec<(&'static str, f64)>,
    /// The words that make its settings what they were.
    back: Vec<String>,
    taken: usize,
    /// How many the game has now: one more while a step is tried.
    set: usize,
    /// A step of it was no better: no further one is tried.
    over: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Rounds,
    Search,
    Check,
}

pub(crate) struct Tune {
    goal: u32,
    has: Vec<Has>,
    /// Left as they are, since the player chose them: their keys.
    kept: Vec<&'static str>,
    /// The look at the limit can be made, and what the size is set back to after it.
    probe: Option<String>,
    phase: Phase,
    rounds: [Option<Round>; 2],
    probed: Option<Round>,
    tried: Option<Round>,
    checked: Option<Round>,
    /// The lever a step of which is measured now.
    trying: Option<usize>,
    /// What was tried: the lever, its step, the frames a second, and whether it was taken.
    tries: Vec<(usize, usize, f32, bool)>,
    before: Option<Round>,
    now: Option<Round>,
    noise: f32,
    limit: Option<Limit>,
    /// The frame rate moved by itself while it was measured ([`UNSTEADY`]).
    unsteady: bool,
    /// What the player is told of the round that comes now.
    told: Option<Told>,
}

impl Tune {
    /// `goal`: frames a second. `hand`: what the player chose may be lowered too. `own`: what the player has of a setting.
    pub(crate) fn new(goal: u32, hand: bool, own: impl Fn(&str) -> Option<Own>) -> Tune {
        let (mut has, mut kept) = (Vec::new(), Vec::new());
        for lever in &LEVERS {
            let owns: Vec<Option<Own>> = lever.keys.iter().map(|key| own(key)).collect();
            // (One that is not shown here, or whose value nobody knows, is not for this PC.)
            let Some(owns) = owns.into_iter().collect::<Option<Vec<Own>>>() else { continue };
            let Some(values) = owns.iter().map(|own| own.value).collect::<Option<Vec<f64>>>() else { continue };
            // (Of two that go together the lower one says where it begins: none of them is ever raised.)
            let (first, lowest): (f64, fn(f64, f64) -> f64) = if lever.more_is_better { (f64::INFINITY, f64::min) } else { (f64::NEG_INFINITY, f64::max) };
            let from = values.iter().copied().fold(first, lowest);
            let lower = |&&(_, value): &&(&str, f64)| if lever.more_is_better { value < from - 1e-4 } else { value > from + 1e-4 };
            let steps: Vec<_> = lever.steps.iter().filter(lower).copied().collect();
            if steps.is_empty() {
                continue;
            }
            if owns.iter().any(|own| own.held || (own.by_hand && !hand)) {
                kept.extend(lever.keys.iter().zip(&owns).filter(|(_, own)| own.by_hand || own.held).map(|(key, _)| *key));
                continue;
            }
            has.push(Has { lever, steps, back: owns.into_iter().map(|own| own.back).collect(), taken: 0, set: 0, over: false });
        }
        // (With fewer pixels than the player has, where nothing holds the size: else nobody can tell which of the two the limit is.)
        let probe = own(PROBE.0).filter(|own| !own.held && own.value.is_some_and(|value| value > PROBE.2 + 1e-4)).map(|own| own.back);
        let told = Some(Told { nth: 1, of: 2 + usize::from(probe.is_some()) + MOST_TRIES + 1, tries: None, checks: false });
        Tune { goal, has, kept, probe, told, phase: Phase::Rounds, rounds: [None; 2], probed: None, tried: None, checked: None, trying: None, tries: Vec::new(), before: None, now: None, noise: LEAST_NOISE, limit: None, unsteady: false }
    }

    /// Whether a measure reaches the goal: the frames a second, and the slowest hundredth near them. (Two hundredths are noise.)
    fn passes(&self, m: &Measure) -> bool {
        const SLACK: f32 = 1.02;
        let goal = self.goal as f32;
        m.fps * SLACK >= goal && m.p99 <= SLACK * 1000.0 / (LOW * goal)
    }

    /// Has the game take so many steps of each lever: what the player has where none is. Only what is another value than now is set: a size of the
    /// picture that is set again, to what it is, has all pictures made anew all the same.
    fn sets(&mut self, want: &[usize]) -> Vec<Step> {
        let mut sets = Vec::new();
        for (has, &want) in self.has.iter_mut().zip(want) {
            if has.set == want {
                continue;
            }
            has.set = want;
            for (key, back) in has.lever.keys.iter().zip(&has.back) {
                let value = want.checked_sub(1).map_or(back.as_str(), |step| has.steps[step].0);
                sets.push(Step::Set((*key).into(), value.into()));
            }
        }
        sets
    }

    fn taken(&self) -> Vec<usize> {
        self.has.iter().map(|has| has.taken).collect()
    }

    /// The round that comes now; none: it is over.
    pub(crate) fn told(&self) -> Option<&Told> {
        self.told.as_ref()
    }

    fn tells(&mut self, nth: usize, tries: Option<(&'static str, &'static str)>, checks: bool) {
        if let Some(told) = &mut self.told {
            (told.nth, told.tries, told.checks) = (nth, tries, checks);
        }
    }

    /// A round of what was set just before: at the same time of day as every other, once it has settled and nothing is left to be made.
    fn round(name: &str, settles: u128, ms: u128) -> [Step; 4] {
        [Bench::NOON, Step::Wait(settles), Step::Ready(30_000), Step::Measure(name.into(), ms)]
    }

    /// The steps up to where it first decides: the two equal rounds, and the look at the limit.
    pub(super) fn steps(&self) -> Vec<Step> {
        let mut steps = Bench::go(0).to_vec();
        steps.push(Step::Ready(120_000));
        steps.extend(Self::round("a", WARMS, MEASURES));
        steps.extend(Self::round("b", SETTLES / 2, MEASURES));
        if let Some(back) = &self.probe {
            steps.push(Step::Set(PROBE.0.into(), PROBE.1.into()));
            steps.extend(Self::round("probe", SETTLES, MEASURES));
            steps.push(Step::Set(PROBE.0.into(), back.clone()));
        }
        steps.push(Step::Decide);
        steps
    }

    /// The engine's own upscaler draws: the size has no say then, so a look at the limit by it would tell of nothing.
    pub(super) fn has_no_upscaler(&mut self) {
        // (Before the search begins: what was tried is known by its place in the list.)
        if self.phase == Phase::Rounds {
            self.probed = None;
            self.has.retain(|has| has.lever.keys != [PROBE.0]);
        }
    }

    /// The frames of one round. `memory`: what the game has of the card's memory now, and may have.
    pub(super) fn takes(&mut self, name: &str, times: &[f32], memory: Option<[u64; 2]>) {
        let round = Measure::of(times).map(|m| Round { m, memory });
        match name {
            "a" => {
                self.rounds[0] = round;
                self.tells(2, None, false);
            }
            "b" => {
                self.rounds[1] = round;
                if self.probe.is_some() {
                    self.tells(3, Some((PROBE.0, PROBE.1)), false);
                }
            }
            "probe" => self.probed = round,
            "try" => self.tried = round,
            _ => self.checked = round,
        }
    }

    /// The lever whose next step costs the picture least, of those that may go on.
    fn next(&self) -> Option<usize> {
        let may = |has: &&Has| !has.over && has.taken < has.steps.len() && (self.limit != Some(Limit::Processor) || has.lever.relieves == Limit::Processor);
        let cost = |has: &Has| has.lever.weight * (has.taken + 1) as f32;
        let all = self.has.iter().enumerate().filter(|(_, has)| may(has));
        all.min_by(|a, b| cost(a.1).total_cmp(&cost(b.1))).map(|(i, _)| i)
    }

    /// A round was measured: what is measured next, or nothing, and the results are written to `file`.
    pub(super) fn decide(&mut self, file: &Path) -> Result<Vec<Step>, String> {
        match self.phase {
            Phase::Rounds => {
                let (Some(a), Some(b)) = (self.rounds[0], self.rounds[1]) else { return Err("the tuning has too few frames of the player's settings".into()) };
                let mean = |x: f32, y: f32| (x + y) / 2.0;
                let m = Measure { fps: mean(a.m.fps, b.m.fps), p99: mean(a.m.p99, b.m.p99), worst: a.m.worst.max(b.m.worst) };
                self.noise = ((a.m.fps - b.m.fps).abs() / m.fps).max(LEAST_NOISE);
                self.unsteady = self.noise > 2.0 * UNSTEADY || self.probed.is_some_and(|probed| probed.m.fps < m.fps * (1.0 - UNSTEADY.max(2.0 * self.noise)));
                // (Fewer pixels and no more frames than two equal rounds differ by: the card was waiting. Clearly fewer frames with fewer pixels cannot
                // be: such a round says nothing, and nothing is said of the limit.)
                self.limit = self.probed.and_then(|probed| match probed.m.fps / m.fps - 1.0 {
                    gain if gain >= CARD_GAINS.max(2.0 * self.noise) => Some(Limit::Card),
                    // (No more frames than two equal rounds differ by, where those are near each other.)
                    gain if gain.abs() <= self.noise && self.noise <= UNSTEADY => Some(Limit::Processor),
                    _ => None,
                });
                self.before = Some(Round { m, memory: b.memory.or(a.memory) });
                self.now = self.before;
                self.phase = Phase::Search;
                tracing::info!("benchmark: tuning for {} fps: {:.1} and {:.1} fps in two equal rounds (noise {:.1}%), the limit is {:?}", self.goal, a.m.fps, b.m.fps, self.noise * 100.0, self.limit);
            }
            Phase::Search => {
                let (Some(i), Some(now)) = (self.trying.take(), self.now) else { return Err("the tuning decides without a round".into()) };
                let step = self.has[i].taken;
                // (Too few frames of it: it is not taken.)
                let better = self.tried.filter(|tried| tried.m.fps > now.m.fps * (1.0 + self.noise));
                // (Lower settings never cost frames: a round that says so tells of something else.)
                self.unsteady |= self.tried.is_some_and(|tried| tried.m.fps < now.m.fps * (1.0 - UNSTEADY.max(2.0 * self.noise)));
                self.tries.push((i, step, self.tried.map_or(0.0, |tried| tried.m.fps), better.is_some()));
                match better {
                    Some(tried) => (self.has[i].taken, self.now) = (step + 1, Some(tried)),
                    None => self.has[i].over = true,
                }
                self.tried = None;
            }
            Phase::Check => {
                self.told = None;
                return self.write(file).map(|()| Vec::new());
            }
        }
        let reached = self.now.is_some_and(|now| self.passes(&now.m));
        let next = if reached || self.tries.len() >= MOST_TRIES { None } else { self.next() };
        let nth = 3 + usize::from(self.probe.is_some()) + self.tries.len();
        let Some(i) = next else {
            if self.taken().iter().all(|&taken| taken == 0) {
                self.told = None;
                // (Nothing is changed, so there is nothing to check.)
                return self.write(file).map(|()| Vec::new());
            }
            self.phase = Phase::Check;
            let taken = self.taken();
            let mut steps = self.sets(&taken);
            self.tells(nth, None, true);
            steps.extend(Self::round("check", SETTLES, CHECKS));
            steps.push(Step::Decide);
            return Ok(steps);
        };
        self.trying = Some(i);
        let mut with = self.taken();
        with[i] += 1;
        let value = self.has[i].steps[with[i] - 1].0;
        self.tells(nth, Some((self.has[i].lever.keys[0], value)), false);
        let mut steps = self.sets(&with);
        steps.extend(Self::round("try", SETTLES, MEASURES));
        steps.push(Step::Decide);
        Ok(steps)
    }

    /// The results as F10 reads them ([`Found::parse`]).
    fn results(&self) -> Option<String> {
        let before = self.before?;
        let changed = self.has.iter().any(|has| has.taken > 0);
        // (What was picked and could not be measured once more has the numbers of the round that picked it.)
        let after = if changed { self.checked.or(self.now)? } else { before };
        let line = |round: Round| {
            let [used, room] = round.memory.unwrap_or_default().map(|bytes| bytes >> 20);
            format!("{:.2} {:.2} {:.2} {used} {room}", round.m.fps, round.m.p99, round.m.worst)
        };
        let limit = match self.limit {
            Some(Limit::Card) => "card",
            Some(Limit::Processor) => "processor",
            None => "unknown",
        };
        let mut text = format!("# tune {}\nlimit = {limit}\nnoise = {:.2}\nreached = {}\n", self.goal, self.noise * 100.0, if self.passes(&after.m) { "yes" } else { "no" });
        text += &format!("steady = {}\nbefore = {}\nafter = {}\n", if self.unsteady { "no" } else { "yes" }, line(before), line(after));
        for has in self.has.iter().filter(|has| has.taken > 0) {
            for key in has.lever.keys {
                text += &format!("set {key} = {}\n", has.steps[has.taken - 1].0);
            }
        }
        for key in &self.kept {
            text += &format!("kept {key}\n");
        }
        for &(i, step, fps, took) in &self.tries {
            text += &format!("tried {} = {}: {fps:.2} {}\n", self.has[i].lever.keys[0], self.has[i].steps[step].0, if took { "taken" } else { "put back" });
        }
        Some(text)
    }

    fn write(&self, file: &Path) -> Result<(), String> {
        let text = self.results().ok_or("the tuning has nothing to tell")?;
        text.lines().for_each(|line| tracing::info!("benchmark: {line}"));
        std::fs::write(file, &text).map_err(|e| format!("{}: {e}", file.display()))
    }
}

/// What a run found, as F10 reads it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Found {
    pub(crate) goal: u32,
    pub(crate) limit: Option<Limit>,
    /// How far two equal rounds were apart, in hundredths.
    pub(crate) noise: f32,
    pub(crate) reached: bool,
    pub(crate) before: Numbers,
    pub(crate) after: Numbers,
    /// The settings that get another value, and the values.
    pub(crate) sets: Vec<(String, String)>,
    /// Those left as they are since the player chose them.
    pub(crate) kept: Vec<String>,
    /// How many steps were tried, and how many of them were no better.
    pub(crate) tried: usize,
    pub(crate) put_back: usize,
    /// The frame rate moved by itself while it was measured: the numbers are rough.
    pub(crate) unsteady: bool,
}

/// Frames a second, the slowest hundredth's in frames a second, and the card's memory the game had and might have had, in MiB (0: not known).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Numbers {
    pub(crate) fps: f32,
    pub(crate) low: f32,
    pub(crate) used: u64,
    pub(crate) room: u64,
}

impl Numbers {
    fn parse(text: &str) -> Option<Numbers> {
        let mut words = text.split_whitespace();
        let mut number = || words.next()?.parse::<f32>().ok().filter(|n| n.is_finite() && *n >= 0.0);
        let (fps, p99, _worst, used, room) = (number()?, number()?, number()?, number()?, number()?);
        (fps > 0.0 && p99 > 0.0).then(|| Numbers { fps, low: 1000.0 / p99, used: used as u64, room: room as u64 })
    }
}

impl Found {
    /// Nothing of a run that was cut off, of the benchmark's own results or of half a file.
    pub(crate) fn parse(text: &str) -> Option<Found> {
        let mut lines = text.lines();
        let goal = lines.next()?.strip_prefix("# tune ")?.trim().parse().ok()?;
        let (mut limit, mut noise, mut reached, mut before, mut after) = (None, None, None, None, None);
        let (mut sets, mut kept, mut tried, mut put_back, mut unsteady) = (Vec::new(), Vec::new(), 0, 0, false);
        for line in lines {
            if let Some(set) = line.strip_prefix("set ") {
                let (key, value) = set.split_once(" = ")?;
                sets.push((key.trim().to_owned(), value.trim().to_owned()));
            } else if let Some(key) = line.strip_prefix("kept ") {
                kept.push(key.trim().to_owned());
            } else if line.starts_with("tried ") {
                tried += 1;
                put_back += usize::from(line.ends_with("put back"));
            } else if let Some((key, value)) = line.split_once(" = ") {
                match key {
                    "limit" => limit = Some(match value { "card" => Some(Limit::Card), "processor" => Some(Limit::Processor), _ => None }),
                    "noise" => noise = value.parse::<f32>().ok(),
                    "reached" => reached = Some(value == "yes"),
                    "steady" => unsteady = value == "no",
                    "before" => before = Numbers::parse(value),
                    "after" => after = Numbers::parse(value),
                    _ => {}
                }
            }
        }
        Some(Found { goal, limit: limit?, noise: noise?, reached: reached?, before: before?, after: after?, sets, kept, tried, put_back, unsteady })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything at its best, and nothing chosen.
    fn fresh(key: &str) -> Option<Own> {
        let value = match key {
            "texture_detail" => 0.0,
            _ => 1.0,
        };
        Some(Own { value: Some(value), back: "default".into(), by_hand: false, held: false })
    }

    /// Frames that all take `ms`.
    fn frames(ms: f32) -> Vec<f32> {
        vec![ms; 200]
    }

    /// What the player is told at every measure, as [`run`] finds it.
    type Heard = Vec<Told>;

    /// Runs it to its end: `ms(sets)` is how long a frame takes with these settings (`probe`: at the look at the limit).
    fn run(tune: &mut Tune, file: &Path, ms: impl Fn(&[(String, String)], bool) -> f32) -> (Vec<Step>, Heard) {
        let (mut all, mut heard) = (Vec::new(), Vec::new());
        let mut steps = tune.steps();
        let mut sets: Vec<(String, String)> = Vec::new();
        for _ in 0..40 {
            let mut more = None;
            for step in &steps {
                match step {
                    Step::Set(key, value) => {
                        sets.retain(|(of, _)| of != key);
                        sets.push((key.clone(), value.clone()));
                    }
                    Step::Measure(name, _) => {
                        heard.extend(tune.told().cloned());
                        tune.takes(name, &frames(ms(&sets, name == "probe")), Some([4 << 30, 8 << 30]));
                    }
                    Step::Decide => more = Some(tune.decide(file).unwrap()),
                    _ => {}
                }
            }
            all.extend(steps);
            match more {
                Some(more) if !more.is_empty() => steps = more,
                _ => return (all, heard),
            }
        }
        panic!("it never ends");
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("tequila-tune-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn found(file: &Path) -> Found {
        Found::parse(&std::fs::read_to_string(file).unwrap()).unwrap()
    }

    fn is(sets: &[(String, String)], key: &str, value: &str) -> bool {
        sets.iter().any(|(of, is)| of == key && is == value)
    }

    #[test]
    fn what_reaches_the_goal_already_is_left_alone() {
        let file = folder("reached").join("r.txt");
        let mut tune = Tune::new(60, false, fresh);
        let (steps, _) = run(&mut tune, &file, |_, probe| if probe { 10.0 } else { 15.0 });
        // The two equal rounds and the look at the limit, and no more: nothing is tried and nothing checked.
        assert_eq!(steps.iter().filter(|step| matches!(step, Step::Measure(..))).count(), 3);
        let found = found(&file);
        assert_eq!((found.goal, found.reached, found.limit, found.sets.len(), found.tried), (60, true, Some(Limit::Card), 0, 0));
        assert_eq!(found.before, found.after);
        assert_eq!((found.before.used, found.before.room), (4096, 8192));
        // After the look at the limit the size is what it was.
        let sets: Vec<_> = steps.iter().filter_map(|step| if let Step::Set(key, value) = step { Some((key.as_str(), value.as_str())) } else { None }).collect();
        assert_eq!(sets, [("upscaler_mode", "performance"), ("upscaler_mode", "default")]);
        assert!(matches!(&steps[0], Step::Go(stop) if stop.name == "stop1"), "one place, the benchmark's first");
    }

    #[test]
    fn the_cheapest_steps_that_help_are_taken_and_the_others_put_back() {
        let file = folder("card").join("r.txt");
        let mut tune = Tune::new(60, false, fresh);
        // 50 frames a second. The card is the limit: only the size helps, a tenth for each step.
        let ms = |sets: &[(String, String)], probe: bool| match () {
            _ if probe || is(sets, "upscaler_mode", "performance") => 14.0,
            _ if is(sets, "upscaler_mode", "balanced") => 16.0,
            _ if is(sets, "upscaler_mode", "quality") => 18.0,
            _ => 20.0,
        };
        let (steps, heard) = run(&mut tune, &file, ms);
        let found = found(&file);
        assert_eq!(found.sets, [("upscaler_mode".to_owned(), "balanced".to_owned())], "the first that reaches 60, and no lower");
        assert!(found.reached && found.limit == Some(Limit::Card));
        // Crowd, distance and textures were tried before it, as they cost less, and put back as they gained nothing.
        assert_eq!((found.tried, found.put_back), (5, 3));
        let tries: Vec<_> = heard.iter().filter_map(|told| told.tries).collect();
        assert_eq!(tries, [("upscaler_mode", "performance"), ("crowd_density", "65%"), ("draw_scale", "80%"), ("texture_detail", "1 level down"), ("upscaler_mode", "quality"), ("upscaler_mode", "balanced")]);
        // What is checked has everything else as the player had it again.
        let last = |key: &str| steps.iter().rev().find_map(|step| match step {
            Step::Set(of, value) if of == key => Some(value.as_str()),
            _ => None,
        });
        assert_eq!(["crowd_density", "traffic_density", "draw_scale", "texture_detail", "upscaler_mode"].map(last), [Some("default"), Some("default"), Some("default"), Some("default"), Some("balanced")]);
        // Nothing is set to what it is already: the size four times (the look at the limit and back, then two steps), each other one down and back.
        let times = |key: &str| steps.iter().filter(|step| matches!(step, Step::Set(of, _) if of == key)).count();
        assert_eq!(["upscaler_mode", "crowd_density", "draw_scale", "texture_detail"].map(times), [4, 2, 2, 2]);
        assert!((found.after.fps - 62.5).abs() < 0.1 && (found.before.fps - 50.0).abs() < 0.1 && (found.after.low - 62.5).abs() < 0.1);
    }

    #[test]
    fn where_the_processor_is_the_limit_the_picture_stays() {
        let file = folder("processor").join("r.txt");
        let mut tune = Tune::new(60, false, fresh);
        // Fewer pixels give nothing. Fewer people do, a little; a shorter view does not.
        let ms = |sets: &[(String, String)], _: bool| if is(sets, "crowd_density", "40%") { 17.5 } else if is(sets, "crowd_density", "65%") { 18.5 } else { 20.0 };
        let (steps, heard) = run(&mut tune, &file, ms);
        let found = found(&file);
        assert_eq!(found.limit, Some(Limit::Processor));
        assert!(!found.reached);
        assert_eq!(found.sets, [("crowd_density".to_owned(), "40%".to_owned()), ("traffic_density".to_owned(), "40%".to_owned())]);
        // Fewer pixels and clearly fewer frames: that round is not to be trusted, and nothing is said of the limit.
        let mut odd = Tune::new(60, false, fresh);
        for (name, ms) in [("a", 20.0), ("b", 20.0), ("probe", 25.0)] {
            odd.takes(name, &frames(ms), None);
        }
        odd.decide(&file).unwrap();
        assert_eq!(odd.limit, None);
        // A few frames more with fewer pixels say little: neither is called the limit, and everything may be tried.
        let mut some = Tune::new(60, false, fresh);
        for (name, ms) in [("a", 20.0), ("b", 20.0), ("probe", 19.0)] {
            some.takes(name, &frames(ms), None);
        }
        some.decide(&file).unwrap();
        assert_eq!((some.limit, some.next()), (None, Some(0)));
        // Two equal rounds far apart: nothing is said of the limit either.
        let mut far = Tune::new(60, false, fresh);
        for (name, ms) in [("a", 20.0), ("b", 25.0), ("probe", 22.0)] {
            far.takes(name, &frames(ms), None);
        }
        far.decide(&file).unwrap();
        assert_eq!(far.limit, None);
        // Neither the size nor the textures were ever touched after the look at the limit.
        let sets: Vec<_> = steps.iter().filter_map(|step| if let Step::Set(key, value) = step { Some((key.as_str(), value.as_str())) } else { None }).collect();
        assert!(sets.iter().skip(2).all(|&(key, value)| !matches!(key, "upscaler_mode" | "texture_detail") || value == "default"), "{sets:?}");
        assert!(!heard.iter().any(|told| told.tries.is_some_and(|(key, _)| key == "texture_detail")));
    }

    #[test]
    fn a_gain_within_the_noise_of_two_equal_rounds_is_none() {
        let file = folder("noise").join("r.txt");
        let mut tune = Tune::new(60, false, fresh);
        // Each step gains a hundredth and a half: less than two equal rounds are taken to differ by.
        let ms = |sets: &[(String, String)], probe: bool| if probe { 10.0 } else if sets.iter().any(|(_, value)| value != "default") { 20.0 / 1.015 } else { 20.0 };
        run(&mut tune, &file, ms);
        let found = found(&file);
        assert!(found.sets.is_empty() && !found.reached, "{found:?}");
        assert_eq!((found.tried, found.put_back), (4, 4), "one step of each, and none after it");
        assert_eq!(found.before, found.after);
        // A round with lower settings that is clearly slower than the one before it: the frame rate moved by itself, and the result says so.
        let mut busy = Tune::new(60, false, fresh);
        let slower = |sets: &[(String, String)], probe: bool| if probe { 10.0 } else if is(sets, "draw_scale", "80%") { 23.0 } else { 20.0 };
        run(&mut busy, &file, slower);
        let read = |file: &Path| Found::parse(&std::fs::read_to_string(file).unwrap()).unwrap();
        assert!(read(&file).unsteady && read(&file).sets.is_empty());
        let mut quiet = Tune::new(60, false, fresh);
        run(&mut quiet, &file, |_, probe| if probe { 10.0 } else { 20.0 });
        assert!(!read(&file).unsteady);
        // Two rounds that are far apart make the noise larger.
        let mut tune = Tune::new(60, false, fresh);
        tune.takes("a", &frames(20.0), None);
        tune.takes("b", &frames(22.0), None);
        tune.decide(&file).unwrap();
        assert!((tune.noise - 0.0952).abs() < 0.001, "{}", tune.noise);
    }

    #[test]
    fn it_begins_from_what_the_player_has_and_leaves_their_own_choices() {
        // Balanced already, by hand; the crowd at 50%; a view that a variable holds.
        let theirs = |key: &str| {
            let own = |value: f64, back: &str, by_hand, held| Some(Own { value: Some(value), back: back.into(), by_hand, held });
            match key {
                "upscaler_mode" => own(0.58, "balanced", true, false),
                "crowd_density" => own(0.5, "default", false, false),
                "traffic_density" => own(1.0, "default", false, false),
                "draw_scale" => own(1.0, "100%", false, true),
                "texture_detail" => None,
                _ => None,
            }
        };
        let tune = Tune::new(60, false, theirs);
        assert_eq!(tune.kept, ["draw_scale", "upscaler_mode"]);
        assert_eq!(tune.has.len(), 1);
        assert_eq!(tune.has[0].steps, [("40%", 0.40)], "never more people than they have");
        assert_eq!(by_hand(theirs), ["draw_scale", "upscaler_mode"]);
        // With the tick the size may go down, from where it is; what a variable holds never.
        let ticked = Tune::new(60, true, theirs);
        assert_eq!(ticked.kept, ["draw_scale"]);
        assert_eq!(ticked.has.iter().map(|has| has.steps.clone()).collect::<Vec<_>>(), [vec![("40%", 0.40)], vec![PROBE_STEP]]);
        assert_eq!(ticked.probe.as_deref(), Some("balanced"));
        // Nothing is known of the size: no look at the limit, and everything may be tried.
        let blind = Tune::new(60, false, |key| fresh(key).filter(|_| key != "upscaler_mode"));
        assert!(blind.probe.is_none() && blind.has.len() == 3);
        assert!(!blind.steps().iter().any(|step| matches!(step, Step::Set(..))));
    }

    #[test]
    fn it_never_takes_more_than_six_minutes() {
        const MINUTES: u32 = 6;
        assert!(minutes() <= MINUTES, "{}", minutes());
        // The longest run there can be: every step helps a little and the goal is never reached.
        let file = folder("long").join("r.txt");
        let mut tune = Tune::new(240, false, fresh);
        let depth = |value: &str| LEVERS.iter().find_map(|lever| lever.steps.iter().position(|(text, _)| *text == value)).map_or(0, |at| at + 1);
        let (steps, heard) = run(&mut tune, &file, |sets, _| 30.0 / (1.0 + 0.05 * sets.iter().map(|(_, value)| depth(value)).sum::<usize>() as f32));
        let waits: u128 = steps.iter().map(|step| if let Step::Wait(ms) | Step::Measure(_, ms) = step { *ms } else { 0 }).sum();
        let rounds = steps.iter().filter(|step| matches!(step, Step::Measure(..))).count();
        assert_eq!(rounds, 3 + MOST_TRIES + 1);
        assert!(waits + rounds as u128 * BETWEEN + TRAVELS + 2 * START <= u128::from(MINUTES) * 60_000, "{waits}");
        assert_eq!(found(&file).tried, MOST_TRIES);
        // The player reads before every round how far it is, and the count never runs over.
        let told: Vec<_> = heard.iter().map(|told| (told.nth, told.of)).collect();
        let of = 3 + MOST_TRIES + 1;
        assert_eq!(told, (1..=of).map(|nth| (nth, of)).collect::<Vec<_>>());
        assert!(heard.iter().all(|told| told.checks == (told.nth == of)) && tune.told().is_none(), "and at the end there is no next one");
    }

    #[test]
    fn without_an_upscaler_the_size_says_nothing_and_stays() {
        let file = folder("own-upscaler").join("r.txt");
        let mut tune = Tune::new(60, false, fresh);
        for name in ["a", "b", "probe"] {
            tune.takes(name, &frames(20.0), None);
        }
        // As many frames with "fewer pixels": that is no word on the processor here.
        tune.has_no_upscaler();
        tune.decide(&file).unwrap();
        assert_eq!(tune.limit, None);
        assert!(tune.has.iter().all(|has| has.lever.keys != ["upscaler_mode"]) && tune.has.len() == 3);
        // Once the search has begun the list stays as it is.
        let mut late = Tune::new(60, false, fresh);
        for (name, ms) in [("a", 20.0), ("b", 20.0), ("probe", 14.0)] {
            late.takes(name, &frames(ms), None);
        }
        late.decide(&file).unwrap();
        late.has_no_upscaler();
        assert_eq!((late.limit, late.has.len()), (Some(Limit::Card), 4));
    }

    #[test]
    fn what_the_player_has_is_read_from_the_settings() {
        let _one = crate::settings::alone();
        let ini = folder("own").join("settings.ini");
        std::fs::write(&ini, "crowd_density = 50%\n").unwrap();
        crate::settings::load(ini.clone());
        // A default is known by its number, so that there is something lower than it.
        let of = |key: &str| own(key).map(|own| (own.value, own.back, own.by_hand, own.held));
        assert_eq!(of("crowd_density"), Some((Some(0.5), "50%".into(), true, false)));
        assert_eq!(of("traffic_density"), Some((Some(1.0), "default".into(), false, false)));
        assert_eq!(of("draw_scale"), Some((Some(1.0), "default".into(), false, false)));
        assert_eq!(of("texture_detail"), Some((Some(0.0), "default".into(), false, false)));
        assert_eq!(of("upscaler_mode").map(|own| (own.1, own.3)), Some(("default".into(), false)));
        assert!(of("upscaler_mode").unwrap().0.is_some_and(|value| (value - 2.0 / 3.0).abs() < 1e-3));
        // A size between the steps could not be put back, so it is never lowered, whatever the player allows.
        std::fs::write(&ini, "upscaler_mode = 0.72\n").unwrap();
        crate::settings::load(ini);
        let tune = Tune::new(60, true, own);
        assert!(tune.probe.is_none() && tune.kept == ["upscaler_mode"], "{:?}", tune.kept);
    }

    #[test]
    fn every_value_it_sets_is_one_the_settings_have() {
        use larp_game::settings::{SETTINGS, When};
        for lever in &LEVERS {
            for key in lever.keys {
                let def = SETTINGS.iter().find(|def| def.key == *key).unwrap_or_else(|| panic!("{key}"));
                // What the player had comes back by this word, and nothing of it waits for a start of the game.
                assert_eq!(crate::settings::named(key, "default"), Ok(None), "{key}");
                assert!(!matches!(def.when, When::Start(_)), "{key}");
                let mut before = None;
                for &(text, value) in lever.steps {
                    let choice = def.choices.iter().find(|choice| choice.text == text).unwrap_or_else(|| panic!("{key} = {text}"));
                    assert!((choice.value - value).abs() < 1e-4, "{key} = {text}");
                    assert_eq!(crate::settings::named(key, text).map(|pick| pick.is_some()), Ok(true), "{key} = {text}");
                    // Each step is lower than the one before it.
                    assert!(before.is_none_or(|before: f64| if lever.more_is_better { value < before } else { value > before }), "{key} = {text}");
                    before = Some(value);
                }
            }
        }
        // The look at the limit is the lowest step of the size.
        assert!(LEVERS.iter().any(|lever| lever.keys == [PROBE.0] && lever.steps.last() == Some(&PROBE_STEP)));
        assert_eq!(LEVERS.iter().map(|lever| lever.steps.len()).sum::<usize>(), 9);
    }

    #[test]
    fn the_goal_wants_the_slow_frames_near_it() {
        let tune = Tune::new(60, false, fresh);
        let m = |fps, p99| Measure { fps, p99, worst: 50.0 };
        assert!(tune.passes(&m(60.0, 20.0)) && tune.passes(&m(59.0, 21.0)));
        assert!(!tune.passes(&m(58.0, 17.0)) && !tune.passes(&m(70.0, 25.0)));
        assert!(Tune::new(40, false, fresh).passes(&m(40.0, 31.0)));
    }

    #[test]
    fn only_whole_results_are_read() {
        let whole = "# tune 60\nlimit = card\nnoise = 2.00\nreached = yes\nbefore = 50.00 24.00 30.00 4096 8192\nafter = 62.50 16.00 16.00 3900 8192\nset upscaler_mode = balanced\nkept draw_scale\ntried crowd_density = 65%: 50.10 put back\ntried upscaler_mode = quality: 55.00 taken\n";
        let found = Found::parse(whole).unwrap();
        assert_eq!((found.goal, found.tried, found.put_back, found.kept.len()), (60, 2, 1, 1));
        assert!((found.before.low - 41.67).abs() < 0.01 && found.after.used == 3900);
        for cut in ["", "# cancelled\n", "# no world\n", "# stopped: step 3 did not end within 5 minutes\n", "# Stable 30: reached\n# picked: 30.0 fps\n", "# tune 60\nlimit = card\n", &whole[..whole.find("after").unwrap()]] {
            assert_eq!(Found::parse(cut), None, "{cut}");
        }
    }
}
