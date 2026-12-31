//! A switch turned off and on in short blocks of one run (`docs/PC_RENDER.md`, "A switch against itself in one run"):
//! `LARP_PC_AB_SWITCH=<NAME>[+<NAME>..][,same][,block=<frames>][,skip=<frames>]`.
//!
//! Two runs of one build differ by more than most changes are worth, and so do two minutes of one run. So the switch is turned every few frames, by the
//! number of the frame alone ([`place`]): `off on on off`, `on off off on`, and then as many blocks again as there were, each the other way round, and so
//! on. A drift that is a line or a curve falls out of eight such blocks, and what comes back every so many frames is never all on one side. The first
//! frames of a block do not count: lists on their way were recorded before the turn.
//!
//! A place in the code asks with [`ab_on!`]. It has to be one where the two ways need nothing of each other: each use is decided by itself, both leave
//! everything as either expects it, and the picture is the same. (Recording for the next frame may have begun when the turn comes, so places that have
//! to agree within a frame are none.) A switch that is read once, when something is made, cannot take turns; the trial says so and turns nothing.
//!
//! `same`: nothing is turned at all, and what the log says then is what this sees where there is nothing to see. Without the variable a place costs no
//! more than the `OnceLock` it would have (one load and a comparison), and a frame one load.
//!
//! From EngineHook's `crates/enginehook-telemetry/src/ab.rs` (`dfd0ad8`, GPL-3.0-or-later). The order goes on after its eight blocks instead of coming
//! back, the blocks are shorter, and the log has the result while the game runs. [`super::sides`] is older and for two things of its own.
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

const ASKS: &str = "LARP_PC_AB_SWITCH";
/// Frames of a block, and how many at its beginning do not count. (Of the plans tried on recorded runs these tell the smallest gains, see the document.)
const BLOCK: u32 = 12;
const SKIP: u32 = 4;
/// The most frames of a block somebody can ask for.
const LONGEST: u32 = 10_000;
/// So many blocks are held against each other at a time.
const TOGETHER: u64 = 8;
/// The log has a line after so many times [`TOGETHER`] blocks.
const SAYS: usize = 4;
/// A frame that took so many times what is usual is not the switch's doing: it is left out, and counted.
const ODD: u32 = 3;
/// After so many frames of the world the places of a switch have been asked, if there are any.
const PATIENCE: u32 = 2000;

/// What the run is to try.
struct Trial {
    /// The switches, which are turned together, and whether a place in the code has asked for each.
    names: Vec<(String, AtomicBool)>,
    same: bool,
    block: u32,
    skip: u32,
}

impl Trial {
    fn read(said: &str) -> Result<Trial, String> {
        let mut parts = said.split(',').map(str::trim);
        let names = parts.next().unwrap_or_default().split('+').map(str::trim).filter(|n| !n.is_empty());
        let mut trial = Trial { names: names.map(|n| (n.to_owned(), AtomicBool::new(false))).collect(), same: false, block: BLOCK, skip: SKIP };
        for part in parts.filter(|p| !p.is_empty()) {
            let number = |of: &str| of.trim().parse::<u32>().map_err(|_| format!("{part} is no number of frames"));
            match part.split_once('=').map(|(name, of)| (name.trim(), of)) {
                None if part == "same" => trial.same = true,
                Some(("block", of)) => trial.block = number(of)?,
                Some(("skip", of)) => trial.skip = number(of)?,
                _ => return Err(format!("{part} is not same, block=<frames> or skip=<frames>")),
            }
        }
        if trial.names.is_empty() {
            return Err("it names no switch".into());
        }
        // (What the log costs falls into the first frame of a block, so at least that one does not count.)
        if trial.skip == 0 || trial.skip >= trial.block || trial.block > LONGEST {
            return Err(format!("skip={} is to be 1 or more and less than block={}, and that {LONGEST} at the most", trial.skip, trial.block));
        }
        Ok(trial)
    }

    fn called(&self) -> String {
        self.names.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join("+")
    }
}

/// Where a frame is in the plan.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    block: u64,
    on: bool,
    counted: bool,
}

/// Whether the switch is on in a block, by its number: if that has an odd count of ones (the sequence of Thue and Morse).
fn is_on(block: u64) -> bool {
    block.count_ones() % 2 == 1
}

/// The place of the plan's frame `frame`.
fn place(block: u32, skip: u32, frame: u64) -> Place {
    let long = u64::from(block.max(1));
    let number = frame / long;
    Place { block: number, on: is_on(number), counted: frame % long >= u64::from(skip) }
}

/// The plan as far as it has come.
#[derive(Default)]
struct Run {
    /// When its last frame was over (none: it has not begun).
    last: Option<Instant>,
    /// Frames of the world that went by before every switch was asked for.
    waited: u32,
    frames: u64,
    /// Those of the blocks now that count: microseconds, and which of the [`TOGETHER`] blocks.
    took: Vec<(u32, u8)>,
    /// What the switch saved in each time [`TOGETHER`] blocks (milliseconds a frame), and what a frame took without it, all added up.
    saved: Vec<f64>,
    off: f64,
    /// Frames left out, with the switch off and on.
    odd: [u32; 2],
}

impl Run {
    /// A frame of the plan is over and took so long. Whether the switch is on for the next, and what there is to say.
    fn frame(&mut self, trial: &Trial, took: Duration) -> (bool, Option<String>) {
        let (is, next) = (place(trial.block, trial.skip, self.frames), place(trial.block, trial.skip, self.frames + 1));
        self.frames += 1;
        if is.counted {
            self.took.push((took.as_micros().try_into().unwrap_or(u32::MAX), (is.block % TOGETHER) as u8));
        }
        if next.block == is.block || next.block % TOGETHER != 0 {
            return (next.on, None);
        }
        let more = self.together(is.block - is.block % TOGETHER);
        (next.on, if more && self.saved.len() % SAYS == 0 { self.line(trial) } else { None })
    }

    /// The blocks from `first` on are over. Whether they say anything.
    fn together(&mut self, first: u64) -> bool {
        let mut took = std::mem::take(&mut self.took);
        let mut blocks = [(0.0, 0u32); TOGETHER as usize];
        let side = |block: usize| usize::from(is_on(first + block as u64));
        if !took.is_empty() {
            let middle = took.len() / 2;
            // (One measure for both sides.)
            let most = took.select_nth_unstable(middle).1.0.saturating_mul(ODD);
            for &(time, block) in &took {
                let block = usize::from(block);
                if time > most {
                    self.odd[side(block)] += 1;
                } else {
                    blocks[block].0 += f64::from(time) / 1000.0;
                    blocks[block].1 += 1;
                }
            }
        }
        took.clear();
        self.took = took;
        if blocks.iter().any(|b| b.1 == 0) {
            return false;
        }
        let mut sides = [0.0; 2];
        for (block, (sum, count)) in blocks.into_iter().enumerate() {
            sides[side(block)] += sum / f64::from(count) / (TOGETHER / 2) as f64;
        }
        self.saved.push(sides[0] - sides[1]);
        self.off += sides[0];
        true
    }

    fn line(&self, trial: &Trial) -> Option<String> {
        let (saved, about) = middle(&self.saved)?;
        let (n, called) = (self.saved.len(), trial.called());
        let off = self.off / n as f64;
        let mut line = if trial.same {
            format!("{called}, nothing turned: {saved:+.3} ms a frame between the sides, which are the same, give or take {about:.3}; a frame takes {off:.3}")
        } else {
            format!("{called} in turns: {saved:+.3} ms a frame saved by it, give or take {about:.3}; {off:.3} with it off, {:.3} on", off - saved)
        };
        let [without, with] = self.odd;
        let _ = write!(line, "; {n} times {TOGETHER} blocks of {} frames, {without} long frames left out with it off and {with} on; the last:", trial.block);
        self.saved[n.saturating_sub(SAYS)..].iter().for_each(|s| _ = write!(line, " {s:+.2}"));
        Some(line)
    }
}

/// The mean of these without the fifth at either end (a cut to another place, a menu), and how far it may be off 95 times of 100: Yuen's interval, by the
/// spread of all of them with the ends drawn in.
fn middle(of: &[f64]) -> Option<(f64, f64)> {
    /// Student's factor for so many degrees of freedom, from one on; two is a little more than that of any behind them.
    const STUDENT: [f64; 30] = [
        12.71, 4.30, 3.18, 2.78, 2.57, 2.45, 2.36, 2.31, 2.26, 2.23, 2.20, 2.18, 2.16, 2.14, 2.13, 2.12, 2.11, 2.10, 2.09, 2.09, 2.08, 2.07, 2.07, 2.06, 2.06,
        2.06, 2.05, 2.05, 2.05, 2.04,
    ];
    let n = of.len();
    if n < 2 {
        return None;
    }
    let mut sorted = of.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    let ends = n / 5;
    let kept = n - 2 * ends;
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let trimmed = mean(&sorted[ends..n - ends]);
    let (least, most) = (sorted[ends], sorted[n - 1 - ends]);
    sorted.iter_mut().for_each(|v| *v = v.clamp(least, most));
    let drawn = mean(&sorted);
    let spread = sorted.iter().map(|v| (v - drawn).powi(2)).sum::<f64>() / (n - 1) as f64;
    let factor = STUDENT.get(kept - 2).copied().unwrap_or(2.0);
    Some((trimmed, factor * (spread / n as f64).sqrt() * n as f64 / kept as f64))
}

/// A trial while it runs.
struct Live {
    trial: Trial,
    /// What the switches are now ([`NOW_OFF`], [`NOW_ON`]; else each what it is by itself).
    turn: AtomicU8,
    run: Mutex<Run>,
}

const NOW_OFF: u8 = 1;
const NOW_ON: u8 = 2;

impl Live {
    fn new(trial: Trial) -> Live {
        let took = Vec::with_capacity((trial.block - trial.skip) as usize * TOGETHER as usize);
        Live { trial, turn: AtomicU8::new(0), run: Mutex::new(Run { took, ..Run::default() }) }
    }

    fn turns(&self, on: bool) {
        if !self.trial.same {
            self.turn.store(if on { NOW_ON } else { NOW_OFF }, Relaxed);
        }
    }

    /// A frame of the engine's is over. `world`: the game is past its menus.
    fn frame(&self, now: Instant, world: bool) -> Option<String> {
        let mut run = self.run.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(last) = run.last.replace(now) {
            let (on, says) = run.frame(&self.trial, now.saturating_duration_since(last));
            self.turns(on);
            return says;
        }
        run.last = None;
        if !world {
            return None;
        }
        let missing: Vec<_> = self.trial.names.iter().filter(|(_, asked)| !asked.load(Relaxed)).map(|(name, _)| name.as_str()).collect();
        if missing.is_empty() {
            run.last = Some(now);
            self.turns(place(self.trial.block, self.trial.skip, 0).on);
            return Some(format!("{} takes turns from here on, {} frames each", self.trial.called(), self.trial.block));
        }
        run.waited = run.waited.saturating_add(1);
        (run.waited == PATIENCE).then(|| {
            format!(
                "no place of the code asks for {} in play: the name is wrong, or it is read once when something is made, or what it is for does not run; \
                 nothing is turned",
                missing.join(" and ")
            )
        })
    }
}

/// The trial of this run, if there is one.
fn live() -> Option<&'static Live> {
    static LIVE: OnceLock<Option<Live>> = OnceLock::new();
    LIVE.get_or_init(|| {
        let said = std::env::var(ASKS).ok().filter(|v| !v.trim().is_empty())?;
        let trial = if std::env::var_os("LARP_PC_RENDER_SIDES").is_some() {
            Err("LARP_PC_RENDER_SIDES has something take turns as well, and nobody could tell the two apart".into())
        } else {
            Trial::read(&said)
        };
        trial.inspect_err(|why| tracing::warn!("PC renderer: {ASKS}={said}: {why}; nothing is turned")).ok().map(Live::new)
    })
    .as_ref()
}

/// The engine's frame is over, on its thread; what is recorded from here on is the next one's.
pub(super) fn frame() {
    let Some(live) = live() else { return };
    if let Some(says) = live.frame(Instant::now(), super::frames::world_drawn()) {
        tracing::info!("PC renderer: {says}");
    }
}

/// A place in the code that asks for a switch ([`ab_on!`]).
pub(super) struct Site {
    name: &'static str,
    /// Nought or one: what the switch is by itself, for good. [`TURNS`] with it: the run's trial turns it. [`UNKNOWN`]: nobody has asked yet.
    is: AtomicU8,
}

const TURNS: u8 = 2;
const UNKNOWN: u8 = 4;

impl Site {
    pub(super) const fn new(name: &'static str) -> Site {
        Site { name, is: AtomicU8::new(UNKNOWN) }
    }

    /// Whether the switch is on now. `own`: whether it is by itself, asked once.
    #[inline]
    pub(super) fn on(&self, own: impl FnOnce() -> bool) -> bool {
        let is = self.is.load(Relaxed);
        if is < TURNS { is != 0 } else { self.by(live(), own) }
    }

    #[inline(never)]
    fn by(&self, live: Option<&Live>, own: impl FnOnce() -> bool) -> bool {
        let mut is = self.is.load(Relaxed);
        if is == UNKNOWN {
            is = own().into();
            if let Some((_, asked)) = live.and_then(|live| live.trial.names.iter().find(|(name, _)| name == self.name)) {
                asked.store(true, Relaxed);
                is |= TURNS;
            }
            self.is.store(is, Relaxed);
        }
        match live.filter(|_| is & TURNS != 0).map(|live| live.turn.load(Relaxed)) {
            Some(NOW_OFF) => false,
            Some(NOW_ON) => true,
            _ => is & 1 != 0,
        }
    }
}

/// Whether the switch of this name is on: what [`super::dlss_inputs::says`] has of it, or in a run that tries it (`LARP_PC_AB_SWITCH`) whose turn it is.
/// Not for every place, see [`ab`](self).
macro_rules! ab_on {
    ($name:literal) => {{
        static SITE: $crate::render::ab::Site = $crate::render::ab::Site::new($name);
        SITE.on(|| $crate::render::dlss_inputs::says($name))
    }};
}
pub(super) use ab_on;

#[cfg(test)]
#[path = "ab_tests.rs"]
mod tests;
