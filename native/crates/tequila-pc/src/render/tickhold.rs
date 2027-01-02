//! Our own hold of the game's tick, in place of the driver's sleep (`docs/PC_RENDER.md`, "Reflex").
//!
//! From Tequila's `crates/larp-gpu/src/tickhold.rs` (GPL-3.0-or-later), whose rules and numbers these are. What is told of the card is not:
//! a fence of its own follows the engine's batches and the presents on the graphics queue ([`sent`]).
//!
//! The driver's sleep ([`super::reflex`]) lets a tick begin so late that its
//! frame reaches the card just as the card is done with the frame before.
//! It has no margin: whatever takes the title's threads a little longer than
//! last time leaves the card without work, in most frames for a moment, and
//! the frame takes that much longer. Without any sleep the card nearly always
//! has work, but every frame waits in line behind another one, and its input
//! is that much older when it is shown.
//!
//! This hold is between the two. It knows when the card was done with every
//! submission and when each was sent, so it knows for every frame by how
//! much its most urgent submission was early (its slack), and from that how
//! long before the card is free the frame's tick has to begin (its need).
//! A tick is held until the largest need of the last [`WINDOW`] frames, and
//! a margin on top, before the moment the card will be done with the frame
//! ahead of it. One long frame ([`STRAY`]) cannot be made up for by the ones
//! behind it: were its need to count, they would all begin at once, line up
//! in front of the card, and be shown that much older until it has left the
//! window.
//!
//! What a frame needs does not depend on when it began, so the hold does not
//! chase its own tail. Only where the line in front of the card held up the
//! title's threads themselves (a present stood, [`blocked`]) does it say too
//! much: such frames do not count, and while presents stand the ticks begin
//! a little later each time ([`Hold::ease`]) until they no longer do. With the
//! title's threads as the limit the need outgrows what can be held and the
//! ticks go one after the other. Nothing here can hold a tick for longer than
//! [`Hold::most`], whatever the clocks say. Where presents stand however late
//! the ticks begin (something else than the card's line holds them: the
//! screen's refresh, a limit set in the driver), the hold gives up for a while
//! ([`given_up`]) and the pacing is the driver's again.
//!
//! The title's world moves on by the time from one tick to the next, and is
//! seen by the time from one picture to the next. Where the two differ from
//! frame to frame a steady motion is seen in steps, however even the pictures
//! come. So a tick begins a frame's time after the one before it, give or take
//! a little ([`Hold::evenly`]), and comes nearer to where it should begin over
//! some frames.
//!
//! Where the title's render thread is the limit the card says nothing: a tick
//! that begins early has its frame ready early, and waits inside the title until
//! the render thread is done with the one before. That wait is seen from outside
//! (the frame heaps' flip, then the render thread's first call for the frame),
//! so it is known for every frame how long after the render thread took the one
//! before it the tick could have begun without being missed ([`Hold::turn`]). A
//! tick is held until the later of the two, for the card and for the render
//! thread: whichever is behind would only have it wait.
//!
//! Where a limit of the frame rate holds the pictures the card says nothing
//! either: it is done early, and the title's threads wait for the limit's clock
//! with a frame that was begun as soon as the card seemed to need it, each a
//! little older than the last until the whole line stands there. That wait is
//! known for every frame ([`Hold::flipped`]), so a tick begins that much later
//! ([`Hold::clocked`]; `LARP_TICK_HOLD_CAP=0`: not). In 3x and 4x, but with
//! XeMFG, it does so over some frames ([`gradual`]): all of the wait at once makes
//! pictures late behind a cut, a map that closes or another limit.
//!
//! With V-Sync on the ticks are the hold's only while the screen takes pictures
//! faster than they come ([`roomy`]): 42 frames a second on a screen of 150 Hz
//! wait for no refresh. The generated pictures count there, and room for two to
//! a frame is none for three ([`roomy_for`]; `LARP_PC_REFLEX_VSYNC_HOLD=0`: with
//! V-Sync and DLSS's pictures the ticks are the driver's as before). With
//! frames generated they are lent to the driver for a
//! moment where the hold finds nothing to hold with the card always at work
//! ([`Lend`]). With `LARP_TICK_HOLD_USEFUL=1` they are the driver's until the
//! hold would have held them for longer than a moment, and again when it does
//! not ([`useful`]), each time for longer ([`PAUSES`]).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{D3D12_FENCE_FLAG_NONE, ID3D12CommandQueue, ID3D12Device, ID3D12Fence};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};

/// The frames whose needs count.
const WINDOW: usize = 24;
/// At most this many of them are a long frame's own and that of the one it
/// held up, and do not count: those larger than all the others by over
/// [`STRAY`], in microseconds. Smaller differences are the scene's, and a
/// frame that comes too late every now and then is seen as a stutter.
const STRAYS: usize = 2;
const STRAY: i64 = 4_000;
/// Frames between two finished ones that the period is a middle of.
const PERIODS: usize = 9;
/// Submissions kept until their frame's present is known to have finished.
const FLIGHTS: usize = 1024;
/// How many frames ahead of the last finished one a tick may still be
/// planned from it: beyond that the title stood still, or loads.
const AHEAD: u64 = 5;
/// A present that takes this long stood behind the line, in microseconds.
const STOOD: i64 = 1_500;
/// A frame the render thread takes this soon after it was ready was waited for,
/// in microseconds.
const MISSED: i64 = 300;
/// How much later than the one before a tick begins while presents stand, at
/// least. [`EASE_PART`]: this part of the card's work on a frame, if that is
/// more.
const EASE: i64 = 700;
const EASE_PART: i64 = 16;
/// Held ticks behind standing presents, less twice those behind none, after
/// which the hold gives up: a line of two frames is out after 40 or so.
const STUCK: u32 = 300;
/// How long it gives up for the first time, in milliseconds. Twice as long
/// each time after.
const REST_MS: u64 = 30_000;
/// The shortest frame of the title's whose half is taken for a lock ([`Hold::halved`]), in microseconds: at its own 30 a second. (At 60, half is what
/// a card that is the limit does as well.) A shorter one is taken for [`THIRTIETH`]: with a limit above 30 the lock is at 15 a second too.
const SLOW: i64 = 30_000;
const THIRTIETH: i64 = 33_333;
/// Held ticks at half that rate, less twice the others, after which DLSS's pictures are the driver's to pace: some ten seconds of them.
const HALVES: u32 = 120;

/// How much sooner and how much later than a frame's time after the one before
/// it a tick may begin, in microseconds.
const STEP: [i64; 2] = [2_000, 1_000];
/// The part of what a tick is off by that is made up for at once, and at least
/// this one where that is far more than [`STEP`].
const PULL: i64 = 4;
const FAR: i64 = 6;
/// A tick that is ready this much after its time sets a new beat, in
/// microseconds; before that the next ones keep to the old one.
const OFF_BEAT: i64 = 6_000;

/// The pictures whose waits for the limit's clock count, and how long the
/// shortest of them is to be, in microseconds: what the title's threads differ
/// by from frame to frame must not make a picture late.
const CLOCKED: usize = 8;
/// So many of them where the ticks begin later over some frames.
const CLOCKED_GRADUAL: usize = 5;
const SPARE: i64 = 2_000;
/// A tick is asked to make up for this part of what they wait beyond that, of
/// which [`Hold::evenly`] lets it do some: it is seen in the waits only some
/// pictures later.
const CLOCK_PART: i64 = 2;

/// The share of a synced screen's refreshes the pictures may take, in
/// hundredths, for the ticks to become the hold's, and to stay so. The driver
/// keeps a synced title a few hundredths under the refresh itself.
const ROOM: [i64; 2] = [80, 90];
/// The frames in a row that have to say otherwise before the ticks change
/// hands: to the hold, and back.
const ROOM_FRAMES: [u32; 2] = [60, 8];

/// The ticks looked at before they change hands between the driver and the
/// hold, and how many of them the hold has to hold for how long, in
/// microseconds: to take them, and to keep them.
const LOOKS: u32 = 120;
const TAKES: (u32, i64) = (90, 2_000);
const KEEPS: (u32, i64) = (30, 1_000);
/// How many looks the driver keeps the ticks for after the hold took them and
/// had nothing to hold: twice as many each time, up to the second. While the
/// driver sleeps, the hold can look useful where it is not (the title's threads
/// are the limit): without a pause the ticks changed hands every three seconds.
/// Kept for [`SETTLED`] looks, the next pause is the shortest again.
const PAUSES: [u32; 2] = [4, 256];
const SETTLED: u32 = 8;
/// The looks the driver has the ticks for at most when they are lent to it, and
/// how long the card may stand without work before a frame's lists, in
/// microseconds, for that ([`Lend`]).
const LENT: u32 = 3;
const LENT_DRY: i64 = 1_500;

/// A frame on its way. Every time is in microseconds from one origin.
#[derive(Clone, Copy, Default, Debug)]
struct Way {
    frame: u64,
    /// When its tick began, and had it ready for the render thread (0: did
    /// not say).
    began: i64,
    built: i64,
    /// When the render thread took it.
    taken: i64,
    /// The number of its present's submission, 0 until it is sent.
    present: u64,
    /// When the card was done with that, 0 until then.
    done: i64,
    /// The need its tick was planned by.
    counted: Option<i64>,
    /// How long the driver or the limit's clock held the tick.
    slept: i64,
}

impl Way {
    /// A frame the card was done with much later after the one `ahead` than is `usual`: where the time was, from its tick on. (A long frame's own line
    /// ends at "unexplained": it does not know the card's part from the engine's.)
    fn hitch(&self, ahead: &Way, usual: i64, dry: i64) -> Option<String> {
        let took = self.done - ahead.done;
        if usual <= 0 || took <= usual * 3 / 2 || took < usual + 15_000 {
            return None;
        }
        let ms = |us: i64| us.max(0) as f64 / 1000.0;
        let since = |from: i64, to: i64| if from == 0 || to == 0 { 0.0 } else { ms(to - from) };
        Some(format!(
            "hitch: the card was done with frame {} {:.1} ms after the one before, usual {:.1}: it worked {:.1} and stood without work {:.1}; the tick began \
             {:.1} after the one before (the driver or the limit held it {:.1}), took {:.1}, waited {:.1} for the render thread, and {:.1} later the card was done",
            self.frame,
            ms(took),
            ms(usual),
            ms(took - dry),
            ms(dry),
            ms(self.began - ahead.began),
            ms(self.slept),
            since(self.began, self.built),
            since(self.built, self.taken),
            since(self.taken, self.done),
        ))
    }
}

/// At most so many lines of [`Way::hitch`]: one in half a second.
#[derive(Default)]
struct Hitches(Option<i64>);

impl Hitches {
    fn next(&mut self, at: i64) -> bool {
        let tells = self.0.is_none_or(|last| at - last >= 500_000);
        if tells {
            self.0 = Some(at);
        }
        tells
    }
}

/// A submission the card is done with.
#[derive(Clone, Copy)]
struct Flown {
    number: u64,
    /// When the card was done with it.
    done: i64,
    /// By how much it was sent before the card was done with the one ahead.
    slack: i64,
}

#[derive(Default)]
struct Hold {
    ways: VecDeque<Way>,
    flown: VecDeque<Flown>,
    /// How long before the card is free each of the last frames had to
    /// begin; `None` where a present held it up.
    needs: VecDeque<Option<i64>>,
    /// The last frame the render thread took, and when.
    took: Option<(u64, i64)>,
    /// How long after the render thread took the frame before it each of the
    /// last ticks could have begun without its frame being missed, and whether
    /// the last frame was: the render thread stood waiting for it.
    rooms: VecDeque<i64>,
    missed: bool,
    /// How long the last pictures waited for the limit's clock.
    waits: VecDeque<i64>,
    /// Whether a tick goes by that, and whether XeMFG makes the pictures ([`gradual`]).
    by_clock: bool,
    xemfg: bool,
    /// How long the last presents took, by their frames.
    presents: VecDeque<(u64, i64)>,
    /// From one frame's end on the card to the next, and the last end.
    periods: VecDeque<i64>,
    last: Option<Way>,
    /// What the card worked on each of the same frames: from end to end less
    /// what it stood without work.
    works: VecDeque<i64>,
    /// How long before the card was to be free the last tick began.
    lead: Option<i64>,
    /// The need the tick about to begin was planned by.
    counted: Option<i64>,
    /// When the card was done with the last submission told, 0 at first.
    free: i64,
    /// [`STUCK`]'s count, and [`HALVES`]'.
    stuck: u32,
    half: u32,
    /// [`Hold::roomy`]'s last answer, and the frames in a row that said
    /// otherwise.
    room: bool,
    turned: u32,
    /// [`Hold::useful`]'s last answer, the ticks looked at since, and those of
    /// them that were held long enough.
    useful: bool,
    looks: u32,
    long: u32,
    /// The looks left of the pause, how long the next one is, and the looks the
    /// hold has kept the ticks for ([`PAUSES`]); the frames generated to each of
    /// the title's, whose change ends the pause.
    pause: u32,
    pauses: u32,
    kept: u32,
    each: u32,
    /// Engine frame interval before V-Sync alignment, in microseconds.
    interval: u32,
    margin: i64,
    /// `LARP_TICK_HOLD_TURN`: how long before the render thread takes it a
    /// frame is to be ready, in microseconds; `None`: [`Hold::turn`] is not
    /// asked.
    ready: Option<i64>,
    /// `LARP_TICK_HOLD_KEEP`: a tick nothing is known for begins as early as
    /// the one before it, not at once ([`Hold::plan`]).
    keep: bool,
    /// `LARP_TICK_HOLD_BY_FRAME`: [`Hold::ease`] and [`Hold::most`] go by how
    /// long the frames take.
    by_frame: bool,
    /// `LARP_TICK_HOLD_STEADY` ([`STEP`]; `0`: a tick begins where it should
    /// whatever the one before it did; or two numbers).
    steady: Option<[i64; 2]>,
    /// When the tick about to begin was to begin, and the last frame's.
    aim: Option<i64>,
    beat: Option<(u64, i64)>,
    counts: Counts,
    /// Since the log's last line, for every frame that followed the one before
    /// it: by how much its picture came later or sooner than the title's world
    /// had moved on, and by how much the card took longer or shorter from one
    /// to the next. The first is what is seen as an uneven motion whatever the
    /// frame times say.
    strays: Vec<(i64, i64)>,
    lend: Lend,
    hitches: Hitches,
}

/// Since the log's last line.
#[derive(Clone, Copy, Default)]
struct Counts {
    ticks: u32,
    held: u32,
    held_us: i64,
    longest_us: i64,
    /// Frames, those a present held up, those the card had to wait for, and
    /// for how long in all.
    frames: u32,
    pressed: u32,
    dry: u32,
    dry_us: i64,
    /// The sum of every frame's least slack.
    slack_us: i64,
    /// From the ticks' beginnings to the card being done with their frames.
    late_us: i64,
}

/// Whose the ticks are with frames generated: the hold's, but lent to the driver
/// for a moment where the hold finds nothing to hold although the card always has
/// work. A line in front of the card then keeps itself up: no tick is late enough
/// to be held, and every frame is done late after its tick. The driver's sleep
/// takes that line away, after which the hold finds what to hold and the ticks
/// are its own again. Where the card stands without work (the title's threads
/// are the limit) there is no such line, and nothing is lent.
#[derive(Clone, Copy)]
struct Lend {
    /// Since the last look: ticks, those held long enough, frames the card was
    /// done with and how long it stood without work before them.
    ticks: u32,
    long: u32,
    frames: u32,
    dry: i64,
    /// The looks the driver has them for yet, those until they may be lent
    /// again, the next such pause, and those in a row with something to hold.
    left: u32,
    rest: u32,
    rests: u32,
    good: u32,
}

impl Default for Lend {
    fn default() -> Self {
        Self { ticks: 0, long: 0, frames: 0, dry: 0, left: 0, rest: 0, rests: PAUSES[0], good: 0 }
    }
}

impl Lend {
    fn done(&mut self, dry: i64) {
        self.frames += 1;
        self.dry += dry;
    }

    /// Whether the driver has the next tick. `held`: how long the last one was
    /// held, or would have been, in microseconds.
    fn tick(&mut self, held: i64) -> bool {
        let (most, least) = if self.left == 0 { KEEPS } else { TAKES };
        self.ticks += 1;
        self.long += u32::from(held >= least);
        if self.ticks < LOOKS {
            return self.left != 0;
        }
        let long = self.long >= most;
        let busy = self.frames >= LOOKS / 2 && self.dry < LENT_DRY * i64::from(self.frames);
        (self.ticks, self.long, self.frames, self.dry) = (0, 0, 0, 0);
        if self.left != 0 {
            self.left = if long { 0 } else { self.left - 1 };
            if self.left == 0 {
                (self.rest, self.rests, self.good) = (self.rests, (self.rests * 2).min(PAUSES[1]), 0);
            }
            return self.left != 0;
        }
        self.good = if long { self.good + 1 } else { 0 };
        if self.good >= SETTLED {
            self.rests = PAUSES[0];
        }
        if self.rest != 0 {
            self.rest -= 1;
        } else if !long && busy {
            self.left = LENT;
        }
        self.left != 0
    }
}

fn keep<T>(q: &mut VecDeque<T>, value: T, most: usize) {
    q.push_back(value);
    while q.len() > most {
        q.pop_front();
    }
}

/// The queues are bounded by `keep`. Only populated entries count, including when some needs are unknown.
fn sorted<const N: usize>(values: impl Iterator<Item = i64>, read: impl FnOnce(&[i64]) -> Option<i64>) -> Option<i64> {
    static STACK: OnceLock<bool> = OnceLock::new();
    let (mut stack, mut heap);
    let samples = if *STACK.get_or_init(|| by_default("LARP_PC_TICKHOLD_OPT")) {
        stack = [0; N];
        let mut used = 0;
        for value in values {
            stack[used] = value;
            used += 1;
        }
        &mut stack[..used]
    } else {
        heap = values.collect::<Vec<_>>();
        &mut heap[..]
    };
    samples.sort_unstable();
    read(samples)
}

/// The middle one of the last [`PERIODS`].
fn middle(of: &VecDeque<i64>) -> Option<i64> {
    if of.len() < PERIODS {
        return None;
    }
    sorted::<PERIODS>(of.iter().copied(), |p| Some(p[p.len() / 2]))
}

impl Hold {
    /// The longest a tick is held where frames take no longer than that, and
    /// the longest it ever is.
    const MOST: i64 = 40_000;
    const EVER: i64 = 100_000;

    fn new(margin: i64) -> Self {
        Self {
            margin,
            ready: Some(READY_US),
            keep: true,
            by_frame: true,
            by_clock: true,
            steady: Some(STEP),
            pauses: PAUSES[0],
            ..Self::default()
        }
    }

    /// The title stood still or the mode changed: nothing before counts.
    fn forget(&mut self) {
        let Self { margin, ready, keep, by_frame, by_clock, steady, counts, free, room, turned, .. } = *self;
        let Self { useful, looks, long, pause, pauses, kept, each, lend, .. } = *self;
        let strays = std::mem::take(&mut self.strays);
        *self = Self {
            margin,
            ready,
            keep,
            by_frame,
            by_clock,
            steady,
            counts,
            free,
            room,
            turned,
            useful,
            looks,
            long,
            pause,
            pauses,
            lend,
            kept,
            each,
            interval: self.interval,
            strays,
            ..Self::default()
        };
    }

    /// The longest the next tick is held. Ticks follow one another by a
    /// frame's time, and a held one stands for all of that but what the tick
    /// itself takes: with frames of 60 ms and ticks of 12 it has to be 48.
    /// Held for less, each begins earlier before the card is free than the
    /// last, until the whole line is there again.
    fn most(&self) -> i64 {
        let period = if self.by_frame { self.period() } else { None };
        period.unwrap_or(0).clamp(Self::MOST, Self::EVER)
    }

    /// How much later than the one before a tick begins while presents stand:
    /// by the card's work on a frame, so that a line of slow frames takes no
    /// more of them to be let out than one of fast frames.
    fn ease(&self) -> i64 {
        let work = if self.by_frame { self.work() } else { None };
        EASE.max(work.unwrap_or(0) / EASE_PART)
    }

    fn period(&self) -> Option<i64> {
        middle(&self.periods)
    }

    /// What the card will work on a frame that is on its way: the middle of
    /// the last ones, or the last one if that was less. Where a scene gets
    /// lighter at once (a cut, a turn away from a heavy view) the middle says
    /// for some frames that the card is free later than it is, and the hold's
    /// own lateness would be in it.
    fn work(&self) -> Option<i64> {
        middle(&self.works).zip(self.works.back()).map(|(usual, &last)| usual.min(last))
    }

    /// The time from one frame to the next that the ticks keep to: the mean of
    /// the last ones without the longest and the shortest.
    fn pace(&self) -> Option<i64> {
        if self.periods.len() < PERIODS {
            return None;
        }
        sorted::<PERIODS>(self.periods.iter().copied(), |p| {
            let p = &p[2..PERIODS - 2];
            Some(p.iter().sum::<i64>() / p.len() as i64)
        })
    }

    /// `at` for the tick of `frame`, or as near to it as a frame's time after
    /// the tick before it lets it be ([`STEP`]).
    fn evenly(&self, frame: u64, at: i64) -> i64 {
        let (Some([sooner, later]), Some((before, was)), Some(pace)) = (self.steady, self.beat, self.pace()) else {
            return at;
        };
        if frame != before + 1 {
            return at;
        }
        let off = at - (was + pace);
        // Where the card was quicker with the last frame the next one may be
        // needed that much sooner.
        let quick = self.periods.back().map_or(0, |&last| (pace - last).max(0));
        let most = -sooner - quick;
        was + pace
            + if self.pressed() {
                // A line is let out, as fast as [`Hold::ease`] says.
                off.clamp(most, later.max(self.ease()))
            } else if off < -PULL * sooner {
                off.max(most)
            } else {
                (off / PULL).min(later.max(off / FAR))
            }
    }

    /// When the card will be done with the frame ahead of `frame`.
    fn card_free(&self, frame: u64) -> Option<i64> {
        let (last, work) = (self.last?, self.work()?);
        let ahead = frame.checked_sub(last.frame + 1).filter(|a| *a < AHEAD)?;
        Some(last.done + ahead as i64 * work)
    }

    /// Whether the last presents stood.
    fn pressed(&self) -> bool {
        self.presents.iter().rev().take(2).any(|p| p.1 >= STOOD)
    }

    /// The largest of the last needs but a long frame's.
    fn need(&self) -> Option<i64> {
        sorted::<WINDOW>(self.needs.iter().flatten().copied(), |needs| {
            let usual = *needs.get(needs.len().saturating_sub(1 + STRAYS))?;
            needs.iter().rev().copied().find(|&n| n <= usual + STRAY)
        })
    }

    /// When the tick of `frame` is to begin; `None` if at once.
    fn plan(&mut self, frame: u64, now: i64) -> Option<i64> {
        self.aim = self.target(frame).map(|at| self.evenly(frame, at));
        self.aim.filter(|&at| at > now).map(|at| at.min(now + self.most()))
    }

    /// The latest of [`Hold::latest`], [`Hold::turn`] and [`Hold::clocked`].
    fn target(&mut self, frame: u64) -> Option<i64> {
        self.latest(frame).max(self.turn(frame)).max(self.clocked(frame))
    }

    /// When the tick of `frame` should begin for its picture to wait no longer
    /// than [`SPARE`] for the limit's clock; `None` where the limit does not
    /// hold the pictures. Where it is to be [`gradual`] also until the ticks
    /// have a beat to keep ([`Hold::evenly`]), and then a part of it at a time.
    fn clocked(&self, frame: u64) -> Option<i64> {
        let (before, was) = self.beat.filter(|_| self.by_clock && self.interval != 0)?;
        let gradual = self.steady.is_some() && gradual(self.each, self.xemfg);
        let last = if gradual { CLOCKED_GRADUAL } else { CLOCKED };
        let waits = || self.waits.iter().rev().take(last);
        let held = waits().filter(|&&w| w > 0).count();
        if before + 1 != frame || self.waits.len() < last || held <= last / 2 {
            return None;
        }
        let over = waits().min()? - SPARE;
        if gradual {
            self.pace()?;
        }
        Some(was + i64::from(self.interval) + if gradual { over / CLOCK_PART } else { over })
    }

    /// The title's threads wait `wait` for the limit's clock with a picture.
    fn flipped(&mut self, wait: i64) {
        keep(&mut self.waits, wait, CLOCKED);
    }

    /// When the tick of `frame` should begin for the render thread to find its
    /// frame ready as it is done with the one before; `None` if not known.
    fn turn(&self, frame: u64) -> Option<i64> {
        let (ready, (last, took)) = (self.ready?, self.took?);
        // Where the render thread waits for the ticks it is not what is
        // behind, and how much sooner they could be of use is not known.
        if last + 1 != frame || self.missed || self.rooms.len() < WINDOW {
            return None;
        }
        // The smallest but a long tick's, as in [`Hold::need`].
        let least = sorted::<WINDOW>(self.rooms.iter().copied(), |rooms| {
            let usual = rooms[STRAYS];
            rooms.iter().copied().find(|&r| r + STRAY >= usual)
        })?;
        Some(took + least - ready)
    }

    /// When the tick of `frame` should begin for its frame to reach the card
    /// just in time; `None` if that is not known.
    fn latest(&mut self, frame: u64) -> Option<i64> {
        self.counted = None;
        let free = self.card_free(frame)?;
        self.counted = self.need();
        let need = self.counted.map(|n| n + self.margin);
        let lead = if self.pressed() {
            // Later than the one before, but not later than is known to be
            // too late.
            (self.lead? - self.ease()).max(need.unwrap_or(0))
        } else if self.needs.len() < WINDOW {
            return None;
        } else if self.keep {
            // No need is known where presents stood in all of the last frames
            // and only now do no more: the line is just out. A tick that began
            // at once would bring it back, and the next ones too, until the
            // first of these frames is done. Where the last one began with the
            // card free already there is no line to come back.
            need.or(self.lead.filter(|&lead| lead > 0))?
        } else {
            need?
        };
        Some(free - lead)
    }

    /// Whether a synced screen takes pictures faster than they come:
    /// `pictures` to a frame, the generated ones counted, and a refresh every
    /// `refresh` microseconds.
    fn roomy(&mut self, refresh: i64, pictures: i64) -> bool {
        let Some(period) = self.period() else { return self.room };
        let at = usize::from(self.room);
        let room = refresh * pictures * 100 < period * ROOM[at];
        self.turned = if room == self.room { 0 } else { self.turned + 1 };
        if self.turned >= ROOM_FRAMES[at] {
            (self.room, self.turned) = (room, 0);
        }
        self.room
    }

    /// The next frames have `each` generated pictures. What was found out with
    /// fewer says nothing of more: the ticks are the driver's until there is
    /// known to be room for those.
    fn more_pictures(&mut self, each: u32) {
        if each > self.each {
            (self.room, self.turned) = (false, 0);
        }
    }

    /// Whether the ticks are better held here than by the driver. `held`: how
    /// long the last one was, or would have been, in microseconds.
    fn useful(&mut self, held: i64) -> bool {
        let (most, least) = if self.useful { KEEPS } else { TAKES };
        self.looks += 1;
        self.long += u32::from(held >= least);
        if self.looks >= LOOKS {
            let long = std::mem::take(&mut self.long) >= most;
            self.looks = 0;
            if !self.useful {
                (self.useful, self.kept) = (long && self.pause == 0, 0);
                self.pause = self.pause.saturating_sub(1);
            } else if long {
                self.kept += 1;
                if self.kept >= SETTLED {
                    self.pauses = PAUSES[0];
                }
            } else {
                (self.useful, self.pause) = (false, self.pauses);
                self.pauses = (self.pauses * 2).min(PAUSES[1]);
            }
        }
        self.useful
    }

    /// `each` frames are generated to each of the title's: after a change the
    /// hold may take the ticks without a pause.
    fn generated(&mut self, each: u32) {
        if std::mem::replace(&mut self.each, each) != each {
            (self.pause, self.pauses, self.lend) = (0, PAUSES[0], Lend::default());
        }
    }

    /// A film can change both the engine's rate and how many pictures are generated.
    /// The old render-thread room and card work must not postpone the first tick at the new rate.
    fn cadence(&mut self, each: u32, interval: u32) {
        // The engine and the cap can round the same interval to adjacent microseconds.
        if self.each != each || self.interval != 0 && interval != 0 && self.interval.abs_diff(interval) > 1 {
            self.forget();
        }
        self.interval = interval;
        self.generated(each);
    }

    /// How long the tick of `frame` could have been held had it been ready
    /// `at`: nothing is planned by it.
    fn would(&mut self, frame: u64, at: i64) -> i64 {
        let until = self.target(frame);
        self.counted = None;
        until.map_or(0, |until| (until - at).clamp(0, self.most()))
    }

    /// A tick is held or could be: whether it is time to give up.
    fn stuck(&mut self) -> bool {
        self.stuck = if self.pressed() { self.stuck + 1 } else { self.stuck.saturating_sub(2) };
        let stuck = self.stuck >= STUCK;
        if stuck {
            self.stuck = 0;
        }
        stuck
    }

    /// A tick was held `held` microseconds: whether held ticks have left the title at half its rate (of 30 at most) or less for long. What the card is
    /// waited for is taken for its work, also where it only stands behind the pacing of generated pictures: a hold that goes by that keeps itself up.
    fn halved(&mut self, held: i64) -> bool {
        let interval = if (1..SLOW).contains(&i64::from(self.interval)) { THIRTIETH } else { i64::from(self.interval) };
        let locked = interval != 0 && self.pace().is_some_and(|pace| pace * 10 >= interval * 19 && held * 3 >= pace);
        self.half = if locked { self.half + 1 } else { self.half.saturating_sub(2) };
        let halved = self.half >= HALVES;
        if halved {
            self.half = 0;
        }
        halved
    }

    /// The tick of `frame` begins, `held` microseconds after it could have.
    fn began(&mut self, frame: u64, now: i64, held: i64) {
        self.counts.ticks += 1;
        if held > 0 {
            self.counts.held += 1;
            self.counts.held_us += held;
            self.counts.longest_us = self.counts.longest_us.max(held);
        }
        self.lead = self.card_free(frame).map(|free| free - now);
        // Ready a little late: the ones behind it do not have to be.
        let beat = self.aim.take().filter(|aim| (0..OFF_BEAT).contains(&(now - aim)));
        self.beat = Some((frame, beat.unwrap_or(now)));
        let counted = self.counted.take();
        keep(&mut self.ways, Way { frame, began: now, counted, ..Way::default() }, 16);
    }

    /// The tick of `frame` has it ready for the render thread.
    fn built(&mut self, frame: u64, now: i64) {
        if let Some(way) = self.ways.iter_mut().rev().find(|w| w.frame == frame) {
            way.built = now;
        }
    }

    /// The render thread takes `frame`.
    fn taken(&mut self, frame: u64, now: i64) {
        let before = self.took.replace((frame, now));
        let Some(way) = self.ways.iter_mut().rev().find(|w| w.frame == frame && w.built != 0) else { return };
        way.taken = now;
        let stood = now - way.built;
        self.missed = stood < MISSED;
        if let Some((last, at)) = before
            && last + 1 == frame
            && now - at < 250_000
        {
            // Of a missed one it is only known that there was less room.
            let less = if self.missed { self.ready.unwrap_or(0) } else { 0 };
            keep(&mut self.rooms, way.began - at + stood.max(0) - less, WINDOW);
        }
    }

    /// The present of `frame` was sent as submission `number`.
    fn presented(&mut self, frame: u64, number: u64) {
        if let Some(way) = self.ways.iter_mut().find(|w| w.frame == frame) {
            way.present = number;
        }
        self.finish();
    }

    /// The present of `frame` returned after `took`.
    fn returned(&mut self, frame: u64, took: i64) {
        keep(&mut self.presents, (frame, took), 8);
    }

    /// The card is done with submission `number`, sent at `sent`.
    fn landed(&mut self, number: u64, sent: i64, now: i64) {
        // Several that land together: each was done at the latest now, and
        // not before it was sent.
        let ahead = if self.free == 0 { sent } else { self.free };
        self.free = now;
        keep(&mut self.flown, Flown { number, done: now, slack: ahead - sent }, FLIGHTS);
        self.finish();
    }

    /// Takes the frames whose present the card is done with.
    fn finish(&mut self) {
        while let Some(at) = self.ways.iter().position(|w| w.present != 0) {
            let mut way = self.ways[at];
            let Some(end) = self.flown.iter().position(|f| f.number >= way.present) else { return };
            // Ticks without a present (a change of the game's state).
            self.ways.drain(..=at);
            way.done = self.flown[end].done;
            let least = self.flown.iter().take(end + 1).map(|f| f.slack).min();
            let dry: i64 = self.flown.iter().take(end + 1).map(|f| (-f.slack).max(0)).sum();
            let ahead = self.last;
            self.flown.drain(..=end);
            self.last = Some(way);
            let (Some(least), Some(ahead)) = (least, ahead) else { continue };
            if way.frame <= ahead.frame || way.frame - ahead.frame > AHEAD || way.done - ahead.done > 250_000 {
                self.forget();
                self.last = Some(way);
                continue;
            }
            let (took, frames) = (way.done - ahead.done, (way.frame - ahead.frame) as i64);
            if frames == 1 && self.strays.len() < 1 << 12 {
                self.strays.push((took - (way.began - ahead.began), took - self.periods.back().copied().unwrap_or(took)));
            }
            note(&way, least, dry);
            if frames == 1 && let Some(usual) = middle(&self.periods) && let Some(line) = way.hitch(&ahead, usual, dry) && self.hitches.next(way.done) {
                tracing::info!("{line}");
            }
            self.lend.done(dry);
            keep(&mut self.periods, took / frames, PERIODS);
            keep(&mut self.works, (took - dry).max(0) / frames, PERIODS);
            // Its lists stood behind the present before it, and its
            // recording behind the one before that.
            let pressed = self.presents.iter().any(|&(f, took)| f < way.frame && f + 2 >= way.frame && took >= STOOD);
            let mut need = (ahead.done - way.began) - least;
            // Behind a line that the title itself waits for (its render
            // thread at the card's fence) a need reads too large as well. A
            // frame that was early enough by what was counted for it does
            // not show that more is needed.
            if let Some(counted) = way.counted && least >= self.margin {
                need = need.min(counted);
            }
            keep(&mut self.needs, (!pressed).then_some(need), WINDOW);
            let c = &mut self.counts;
            c.frames += 1;
            c.pressed += u32::from(pressed);
            c.slack_us += least;
            c.late_us += way.done - way.began;
            if least < 0 {
                c.dry += 1;
                c.dry_us += dry;
            }
        }
    }
}

/// `LARP_TICK_HOLD_TIMES=<file>`: a line there for every frame the card is done
/// with: its number, when its tick began, when the card was done with it, by how
/// much its most urgent submission was early, how long the card stood without
/// work before its lists, the need it was planned by, when the render thread
/// could have it and when it took it; in microseconds.
fn note(way: &Way, least: i64, dry: i64) {
    static OUT: OnceLock<Option<Mutex<std::io::BufWriter<std::fs::File>>>> = OnceLock::new();
    let out = OUT.get_or_init(|| {
        let path = std::env::var_os("LARP_TICK_HOLD_TIMES").filter(|p| !p.is_empty())?;
        let file = std::fs::OpenOptions::new().create(true).append(true).open(&path);
        let file = file.inspect_err(|e| tracing::warn!(error = %e, "LARP_TICK_HOLD_TIMES: the file could not be opened")).ok()?;
        Some(Mutex::new(std::io::BufWriter::new(file)))
    });
    if let Some(out) = out {
        use std::io::Write;
        let mut out = out.lock().unwrap_or_else(PoisonError::into_inner);
        let counted = way.counted.unwrap_or(0);
        let _ = writeln!(
            out,
            "{} {} {} {least} {dry} {counted} {} {}",
            way.frame, way.began, way.done, way.built, way.taken
        );
        if way.frame % 64 == 0 {
            let _ = out.flush();
        }
    }
}

/// A switch that is on unless it is turned off.
fn by_default(name: &str) -> bool {
    !std::env::var(name).is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

fn now_ms() -> u64 {
    us(Instant::now()) as u64 / 1_000
}

fn origin() -> Instant {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    *ORIGIN.get_or_init(Instant::now)
}

fn us(at: Instant) -> i64 {
    // One more, so that no time is 0.
    at.saturating_duration_since(origin()).as_micros() as i64 + 1
}

fn hold() -> std::sync::MutexGuard<'static, Hold> {
    static HOLD: OnceLock<Mutex<Hold>> = OnceLock::new();
    HOLD.get_or_init(|| {
        origin();
        let margin = std::env::var("LARP_TICK_HOLD_MARGIN_US").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(MARGIN_US);
        let on = by_default;
        let mut hold = Hold::new(margin.clamp(0, 20_000));
        (hold.keep, hold.by_frame, hold.by_clock) = (on("LARP_TICK_HOLD_KEEP"), on("LARP_TICK_HOLD_BY_FRAME"), by_clock());
        hold.steady = std::env::var("LARP_TICK_HOLD_STEADY").map_or(Some(STEP), |v| steps(&v));
        hold.ready = match std::env::var("LARP_TICK_HOLD_TURN").ok().and_then(|v| v.trim().parse().ok()) {
            Some(0) => None,
            Some(us @ 2..=20_000) => Some(us),
            _ => Some(READY_US),
        };
        Mutex::new(hold)
    })
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
}

/// What a frame is early by beyond the largest recent need.
const MARGIN_US: i64 = 2_000;
/// The same for the render thread ([`Hold::turn`]).
const READY_US: i64 = 2_000;

/// `LARP_TICK_HOLD_STEADY`'s value.
fn steps(value: &str) -> Option<[i64; 2]> {
    let mut parts = value.split(',').map(|v| v.trim().parse::<i64>().ok().filter(|v| (0..=50_000).contains(v)));
    match (parts.next().flatten(), parts.next().flatten()) {
        (Some(sooner), Some(later)) => Some([sooner, later]),
        (Some(0), None) => None,
        _ => Some(STEP),
    }
}

/// Until when, on [`us`]'s clock in milliseconds, the hold leaves the pacing
/// to the driver.
static REST_UNTIL: AtomicU64 = AtomicU64::new(0);

/// How often the hold gave up, and where. A loading screen and the front end
/// draw next to nothing, so their presents pile up in front of the screen, and
/// what that tells says nothing of the world: such a rest ends as the world
/// comes, and does not make the next one longer. It lasted half a minute of
/// play and more before. (COROQ 1.5.1 `bc35c60` and `68c7dc7`, whose automatic
/// mode kept such verdicts too, rad:z4UZCHMaBaq3yLXwHoG1q5DXVQL5U,
/// GPL-3.0-or-later. `LARP_TICK_HOLD_LOADING=0`: as before.)
struct Rests {
    times: u32,
    /// The world is drawn, and the rest that lasts is not of it.
    world: bool,
    elsewhere: bool,
}

static RESTS: Mutex<Rests> = Mutex::new(Rests { times: 0, world: true, elsewhere: false });

impl Rests {
    /// Another tick, of the world or not: whether what was found out before
    /// counts no more.
    fn seen(&mut self, world: bool) -> bool {
        let comes = world && !self.world;
        self.world = world;
        comes && std::mem::take(&mut self.elsewhere)
    }

    /// The hold gives up: for how long, in milliseconds.
    fn begins(&mut self) -> u64 {
        self.elsewhere = !self.world;
        let rest = rest_ms(self.times);
        self.times += u32::from(self.world);
        rest
    }
}

/// Whether our own process owns the foreground window. While another app is
/// in front, DWM/Streamline can pause or throttle presents; counting those
/// stalls would falsely trigger a 30–60 s driver-pacing backoff after Alt-Tab.
fn window_focused() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0;
    // SAFETY: plain Win32 query.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
    pid == std::process::id()
}

/// Whether the ticks are the world's: neither a loading screen's nor the front
/// end's, nor while another program's window is in front.
fn of_the_world() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    !*ON.get_or_init(|| by_default("LARP_TICK_HOLD_LOADING"))
        || super::frames::world_drawn() && !tequila_input::on_loading_screen() && window_focused()
}

/// How long the hold gives up for the `n`th time (from 0).
fn rest_ms(n: u32) -> u64 {
    REST_MS << n.min(8)
}

/// Whether the hold leaves the pacing to the driver for now.
pub(super) fn given_up() -> bool {
    let until = REST_UNTIL.load(Relaxed);
    until != 0 && now_ms() < until || blind()
}

/// Whether the card is not followed: there is nothing to hold a tick by.
pub(super) fn blind() -> bool {
    FOLLOWS.get().is_some_and(Option::is_none)
}

#[cold]
fn give_up() {
    let rest = RESTS.lock().unwrap_or_else(PoisonError::into_inner).begins();
    REST_UNTIL.store(now_ms() + rest, Relaxed);
    tracing::info!("tick hold: presents stand however late the ticks begin; the driver paces them for {} s", rest / 1_000);
}

/// From one refresh of a synced screen to the next, in microseconds (0: V-Sync
/// is off, or the screen did not say), and for how many pictures to a frame
/// [`Hold::roomy`] last found room (0: for none).
static REFRESH_US: AtomicU32 = AtomicU32::new(0);
static ROOM_FOR: AtomicU32 = AtomicU32::new(0);
/// [`Hold::useful`]'s last answer.
static USEFUL: AtomicBool = AtomicBool::new(false);
/// [`Lend::tick`]'s last answer.
static LENDS: AtomicBool = AtomicBool::new(false);

/// Whether the ticks are better held here than by the driver with frames
/// generated: always, but for the moments they are lent to it ([`Lend`]). Where
/// the title's threads are the limit the hold finds nothing to hold and a frame
/// is done a little later after its tick, but the driver's sleep costs frames and
/// evenness there. 2x in a city street, an RTX 4080 SUPER with an i5-14600KF:
/// 34.5 fps, 99 % of the frames within 33.7 ms, done 63 ms after their tick with
/// the driver's sleep, the card without work for 5.3 ms of each; 37.2 fps,
/// 30.6 ms and 70 ms with the hold, 3.3 ms. `LARP_TICK_HOLD_USEFUL=1`: only while
/// the hold has something to hold ([`Hold::useful`]); `=0`: always.
pub(super) fn useful() -> bool {
    const NAME: &str = "LARP_TICK_HOLD_USEFUL";
    static LOOK: OnceLock<(bool, bool)> = OnceLock::new();
    match *LOOK.get_or_init(|| (super::screen::on(NAME), by_default(NAME))) {
        (true, _) => USEFUL.load(Relaxed),
        (_, true) => !LENDS.load(Relaxed),
        _ => true,
    }
}

/// The refresh of the screen the title is on, with V-Sync on.
pub(super) fn synced_to(refresh: Option<Duration>) {
    REFRESH_US.store(refresh.map_or(0, |r| r.as_micros().try_into().unwrap_or(0)), Relaxed);
}

/// Whether the ticks can be the hold's with V-Sync on. `LARP_TICK_HOLD_VSYNC=0`:
/// never.
pub(super) fn roomy() -> bool {
    roomy_for(0)
}

/// [`roomy`] with `each` pictures generated to a frame: not by what was found
/// out with fewer.
pub(super) fn roomy_for(each: u32) -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    ROOM_FOR.load(Relaxed) > each && *ON.get_or_init(|| by_default("LARP_TICK_HOLD_VSYNC"))
}

/// Holds the title's update thread before the tick of `frame` as long as the
/// card can spare it: the microseconds it was held (`keep` false: none, but
/// the frame is followed all the same). `slept`: how long the driver or the
/// limit's clock ([`super::pace::before_input`]) just held it, in microseconds.
pub(super) fn tick(frame: u64, keep: bool, slept: u64) -> u64 {
    let ready = Instant::now();
    let before = us(ready);
    let world = of_the_world();
    if RESTS.lock().unwrap_or_else(PoisonError::into_inner).seen(world) {
        hold().stuck = 0;
        if REST_UNTIL.swap(0, Relaxed) > now_ms() {
            tracing::info!("tick hold: what presents did on the loading screen says nothing of the world; the ticks are held again");
        }
    }
    let each = super::generate::wanted().unwrap_or(0);
    let mut state = hold();
    if super::reflex::vsync_hold() {
        state.more_pictures(each);
    }
    if transitions() {
        state.cadence(each, super::vblanks::frame_us());
    } else {
        state.generated(each);
    }
    let xemfg = super::reflex::xemfg();
    state.xemfg = xemfg;
    let focused = window_focused();
    let at = if keep {
        // (With XeMFG the driver would not do better, but far worse: `reflex::xemfg`.)
        if focused && state.stuck() && !xemfg {
            give_up();
        }
        state.plan(frame, before)
    } else {
        None
    };
    if let Some(at) = at {
        drop(state);
        // (From when it was ready: what the plan took, or the wait for the hold's lock, is not held on top.)
        let from = if super::pace::opt2() { ready } else { Instant::now() };
        super::pace::hold_to(from + Duration::from_micros((at - before) as u64));
        state = hold();
    }
    let now = us(Instant::now());
    let held = if at.is_some() { now - before } else { 0 };
    let look = if keep { held } else { state.would(frame, before - slept as i64) };
    USEFUL.store(state.useful(look), Relaxed);
    LENDS.store(state.lend.tick(look), Relaxed);
    state.began(frame, now, held);
    if super::reflex::held_like_2x(each) && focused && world && state.halved(held) {
        super::reflex::halved();
    }
    if let Some(way) = state.ways.back_mut().filter(|way| way.frame == frame) {
        way.slept = slept as i64;
    }
    let refresh = REFRESH_US.load(Relaxed);
    if refresh != 0 {
        let room = state.roomy(i64::from(refresh), i64::from(each) + 1);
        ROOM_FOR.store(if room { each + 1 } else { 0 }, Relaxed);
    }
    held as u64
}

/// The tick of `frame` has it ready, and waits inside the title until the
/// render thread takes it.
pub(super) fn built(frame: u64) {
    let now = us(Instant::now());
    hold().built(frame, now);
}

/// The render thread takes the frame `frame`'s tick made.
pub(super) fn taken(frame: u64) {
    let now = us(Instant::now());
    hold().taken(frame, now);
}

/// The present of `frame` (0: none a tick made) goes to the card as
/// submission `number`.
pub(super) fn presented(frame: u64, number: u64) {
    if frame != 0 && number != 0 {
        hold().presented(frame, number);
    }
}

/// `LARP_PC_TICKHOLD_TRANSITIONS`: the hold learns of the limit ([`Hold::cadence`]), and starts anew where it changes.
fn transitions() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| by_default("LARP_PC_TICKHOLD_TRANSITIONS"))
}

/// Whether the hold goes by the clock of the frame rate's limit, so that nobody else has to where that is what holds the pictures. It cannot where it does
/// not learn of the limit.
pub(super) fn by_clock() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| by_default("LARP_TICK_HOLD_CAP") && transitions())
}

/// Whether the ticks begin later over some frames where the limit holds the pictures, and not at once: with 3x and 4x of DLSS's own.
const fn gradual(each: u32, xemfg: bool) -> bool {
    each > 1 && !xemfg
}

/// A picture waits `wait` for the clock of the frame rate's limit.
pub(super) fn flipped(wait: Duration) {
    hold().flipped(wait.as_micros() as i64);
}

/// The swap chain's present of `frame` returned after `us` microseconds.
pub(super) fn blocked(frame: u64, us: u64) {
    if frame != 0 {
        hold().returned(frame, us as i64);
    }
}

/// What the graphics queue was sent and when the card is done with it.
struct Follows {
    fence: ID3D12Fence,
    /// The last number, and those the card is not known to be done with: when each was sent.
    sent: Mutex<(u64, VecDeque<(u64, i64)>)>,
    more: Condvar,
}

static FOLLOWS: OnceLock<Option<Follows>> = OnceLock::new();

/// So many are followed at the most: with more on their way the card stands still, or is gone.
const FOLLOWED: usize = 4 * FLIGHTS;

/// The graphics queue was just given something, at `at`: its number (0: nobody follows it, for low latency is off).
pub(super) fn sent(queue: &ID3D12CommandQueue, at: Instant) -> u64 {
    if super::reflex::now() == 0 {
        super::input_wait::sent(queue, at);
        return 0;
    }
    numbered(queue, at)
}

/// The number of what the graphics queue was given last (0: as for [`sent`]).
pub(super) fn last() -> u64 {
    let follows = FOLLOWS.get().and_then(Option::as_ref).filter(|_| super::reflex::now() != 0);
    follows.map_or(0, |f| f.sent.lock().unwrap_or_else(PoisonError::into_inner).0)
}

fn numbered(queue: &ID3D12CommandQueue, at: Instant) -> u64 {
    let made = FOLLOWS.get_or_init(|| {
        let mut device: Option<ID3D12Device> = None;
        // SAFETY: plain questions and a creation, on a live queue.
        let fence = unsafe { queue.GetDevice(&mut device).and_then(|()| device.ok_or_else(windows::core::Error::empty)?.CreateFence(0, D3D12_FENCE_FLAG_NONE)) };
        let fence: ID3D12Fence = fence.inspect_err(|e| tracing::warn!("tick hold: the card is not followed: {e}")).ok()?;
        std::thread::Builder::new().name("pc-tick-hold".into()).spawn(follow).ok()?;
        Some(Follows { fence, sent: Mutex::default(), more: Condvar::new() })
    });
    let Some(f) = made else { return 0 };
    let mut s = f.sent.lock().unwrap_or_else(PoisonError::into_inner);
    let number = s.0 + 1;
    // (Under the lock: the queue gets the numbers in their order.)
    // SAFETY: a fence of the queue's device.
    if s.1.len() >= FOLLOWED || unsafe { queue.Signal(&f.fence, number) }.is_err() {
        return 0;
    }
    s.0 = number;
    let wake = s.1.is_empty();
    s.1.push_back((number, us(at)));
    drop(s);
    // The single follower only waits on the condition variable when the queue is empty.
    if wake {
        f.more.notify_one();
    }
    number
}

/// Tells the hold what the card is done with, for as long as there is a card.
fn follow() {
    // SAFETY: this thread's own. (How late it is, the hold takes for the card's.)
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    let Some(f) = FOLLOWS.wait() else { return };
    let mut through = Vec::new();
    loop {
        let next = {
            let mut s = f.sent.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                match s.1.front() {
                    Some(&(number, _)) => break number,
                    None => s = f.more.wait(s).unwrap_or_else(PoisonError::into_inner),
                }
            }
        };
        // SAFETY: a fence that lives as long as the process. (Without an event the call itself waits.)
        let done = unsafe { f.fence.SetEventOnCompletion(next, Default::default()).map_or(u64::MAX, |()| f.fence.GetCompletedValue()) };
        let now = us(Instant::now());
        if done == u64::MAX {
            // (The device is gone.)
            return;
        }
        let mut s = f.sent.lock().unwrap_or_else(PoisonError::into_inner);
        through.extend(std::iter::from_fn(|| s.1.pop_front_if(|s| s.0 <= done)));
        drop(s);
        let mut hold = hold();
        through.drain(..).for_each(|(number, sent)| hold.landed(number, sent, now));
    }
}

/// How long the card works on a frame lately, less what it stands without work (none: nobody follows it).
pub(super) fn worked() -> Option<Duration> {
    if super::reflex::now() == 0 {
        return None;
    }
    middle(&hold().works).map(|us| Duration::from_micros(us.max(0) as u64))
}

/// The log's line of what was counted since the last.
pub(super) fn line() -> Option<String> {
    let mut hold = hold();
    let c = std::mem::take(&mut hold.counts);
    if c.frames == 0 {
        return None;
    }
    let (need, period) = (hold.need().unwrap_or(0), hold.period().unwrap_or(0));
    let strays = std::mem::take(&mut hold.strays);
    drop(hold);
    let ms = |us: i64, n: u32| us as f64 / 1e3 / f64::from(n.max(1));
    let (motion, card): (Vec<_>, Vec<_>) = strays.into_iter().unzip();
    let ([motion, motion95], [card, card95]) = (spread(motion), spread(card));
    Some(format!(
        "tick hold since the last line: {} of {} ticks held, {:.1} ms each, the longest {:.1} ms; {} frames, {} behind a present that \
         stood, from the tick to the card being done {:.1} ms each; the most urgent submission early by {:.1} ms on average; the card without work in {} frames, \
         {:.2} ms per frame; needed {:.1} ms before the card is free, a frame every {:.1} ms; a picture off the world's time by {:.2} ms, 95th \
         percentile {:.2}; the card's time from one frame to the next off by {:.2} ms, 95th percentile {:.2}",
        c.held,
        c.ticks,
        ms(c.held_us, c.held),
        c.longest_us as f64 / 1e3,
        c.frames,
        c.pressed,
        ms(c.late_us, c.frames),
        ms(c.slack_us, c.frames),
        c.dry,
        ms(c.dry_us, c.frames),
        need as f64 / 1e3,
        period as f64 / 1e3,
        motion,
        motion95,
        card,
        card95,
    ))
}

/// The middle one and the 95th percentile of how far these are from 0, in
/// milliseconds.
fn spread(mut of: Vec<i64>) -> [f64; 2] {
    of.iter_mut().for_each(|v| *v = v.abs());
    of.sort_unstable();
    [50, 95].map(|share| of.get(of.len().saturating_sub(1) * share / 100).map_or(0.0, |&v| v as f64 / 1e3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hitch_says_whether_the_card_worked_or_waited() {
        let ahead = Way { frame: 7, began: 1_000, done: 80_000, ..Way::default() };
        let way = Way { frame: 8, began: 61_000, built: 71_000, taken: 73_000, done: 170_000, slept: 20_000, ..Way::default() };
        let line = way.hitch(&ahead, 45_000, 30_000).unwrap();
        assert!(line.contains("frame 8 90.0 ms after the one before, usual 45.0: it worked 60.0 and stood without work 30.0"), "{line}");
        assert!(line.ends_with("began 60.0 after the one before (the driver or the limit held it 20.0), took 10.0, waited 2.0 for the render thread, and 97.0 later the card was done"), "{line}");
        assert_eq!(Way { done: 130_000, ..way }.hitch(&ahead, 45_000, 0), None);
        let mut hitches = Hitches::default();
        assert_eq!([1, 400_000, 500_001].map(|at| hitches.next(at)), [true, false, true]);
    }

    #[test]
    fn only_known_needs_count_even_when_negative() {
        let mut hold = Hold::new(0);
        hold.needs.extend([None; WINDOW]);
        assert_eq!(hold.need(), None);
        for n in [-9000, -8000, -7000, 9000, 12000] {
            keep(&mut hold.needs, Some(n), WINDOW);
        }
        assert_eq!(hold.need(), Some(-7000));
    }

    /// What a queue of the card's was given is told in its order, with when it was sent and when the card was done with it.
    #[test]
    fn the_card_is_followed() {
        use windows::Win32::Graphics::Direct3D12::*;
        let Some(device) = crate::d3d::tests::device() else { return };
        // SAFETY: a plain creation.
        let queue: ID3D12CommandQueue = unsafe { device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }) }.unwrap();
        let began = us(Instant::now());
        assert_eq!([(); 3].map(|()| numbered(&queue, Instant::now())), [1, 2, 3]);
        let until = Instant::now() + Duration::from_secs(5);
        while hold().flown.back().is_none_or(|f| f.number < 3) {
            assert!(Instant::now() < until, "nobody follows it");
            std::thread::sleep(Duration::from_millis(1));
        }
        let hold = hold();
        assert_eq!(hold.flown.iter().map(|f| f.number).collect::<Vec<_>>(), [1, 2, 3]);
        assert!(hold.flown.iter().all(|f| f.done >= began) && hold.free >= began);
    }

    /// A title and a card: a tick, then the render thread's and the submit
    /// thread's part, one frame at a time in each, the frame's work sent in
    /// `PIECES` as it is ready, and the card running one after the other.
    struct Title {
        hold: Hold,
        /// When the update, the render and the submit thread and the card
        /// are free.
        free: [i64; 4],
        number: u64,
        /// Landings the relay has not told yet.
        air: Vec<(u64, i64, i64)>,
        shown: Vec<i64>,
        begun: Vec<i64>,
        /// The limit's shortest frame (0: none), and when its clock last ticked.
        limit: i64,
        clock: i64,
    }

    const PIECES: i64 = 10;

    impl Title {
        fn new(margin: i64) -> Self {
            Self { hold: Hold::new(margin), free: [1; 4], number: 0, air: Vec::new(), shown: Vec::new(), begun: Vec::new(), limit: 0, clock: 0 }
        }

        /// Everything the relay saw up to `now`.
        fn tell(&mut self, now: i64) {
            let (told, air) = std::mem::take(&mut self.air).into_iter().partition(|a: &(u64, i64, i64)| a.2 <= now);
            self.air = air;
            for (number, sent, done) in told {
                self.hold.landed(number, sent, done);
            }
        }

        /// One frame of these lengths. `keep`: with the hold.
        fn frame(&mut self, tick: i64, render: i64, card: i64, keep: bool) {
            let frame = self.begun.len() as u64 + 1;
            let ready = self.free[0];
            self.tell(ready);
            let began = if keep { self.hold.plan(frame, ready).unwrap_or(ready) } else { ready };
            assert!(began - ready <= self.hold.most());
            self.hold.began(frame, began, began - ready);
            self.begun.push(began);
            // The tick ends once the render thread took the frame before.
            let built = (began + tick).max(self.free[1]);
            self.free[0] = built;
            self.hold.built(frame, began + tick);
            self.hold.taken(frame, built);
            for piece in 1..=PIECES {
                self.number += 1;
                let sent = (built + render * piece / PIECES).max(self.free[2]);
                let done = sent.max(self.free[3]) + card / PIECES;
                self.free[3] = done;
                self.air.push((self.number, sent, done));
            }
            if self.limit == 0 {
                self.hold.presented(frame, self.number);
            }
            // The submit thread is in a present until the card is done with
            // the frame before; the render thread ends a frame once the
            // present before it was made.
            let ahead = self.shown.last().copied().unwrap_or(0);
            let mut call = (built + render).max(self.free[2]);
            // The render thread is a picture ahead of the one that waits for the clock.
            let handed = call;
            if self.limit != 0 {
                let due = self.clock + self.limit;
                self.hold.flipped((due - call).max(0));
                call = call.max(due);
                self.clock = call;
                // The present is sent once the clock ticks.
                self.number += 1;
                self.free[3] = self.free[3].max(call);
                self.air.push((self.number, call, self.free[3]));
                self.hold.presented(frame, self.number);
            }
            self.free[1] = handed;
            self.free[2] = call.max(ahead);
            self.hold.returned(frame, self.free[2] - call);
            self.shown.push(self.free[3]);
        }

        fn period(&self, last: usize) -> i64 {
            let s = &self.shown[self.shown.len() - last - 1..];
            (s[last] - s[0]) / last as i64
        }

        /// How far nineteen of twenty pictures are at most off the time the
        /// title's world moved on by, from one to the next.
        fn uneven(&self, last: usize) -> i64 {
            let n = self.shown.len();
            let mut off: Vec<i64> = (n - last..n)
                .map(|i| ((self.shown[i] - self.shown[i - 1]) - (self.begun[i] - self.begun[i - 1])).abs())
                .collect();
            off.sort_unstable();
            off[last * 19 / 20]
        }

        /// From the ticks' beginnings to their frames' ends.
        fn age(&self, last: usize) -> i64 {
            let n = self.shown.len();
            (n - last..n).map(|i| self.shown[i] - self.begun[i]).sum::<i64>() / last as i64
        }
    }

    fn jitter(i: usize, of: i64) -> i64 {
        (i as i64 * 7919 + 13) % (2 * of + 1) - of
    }

    #[test]
    fn a_busy_card_keeps_its_pace_and_frames_get_younger() {
        let run = |keep: bool| {
            let mut t = Title::new(3_000);
            for i in 0..600 {
                t.frame(11_000 + jitter(i, 800), 9_000 + jitter(i * 3, 800), 26_000, keep);
            }
            (t.period(300), t.age(300))
        };
        let (free, held) = (run(false), run(true));
        assert!((free.0 - 26_000).abs() < 50, "{free:?}");
        assert!((held.0 - 26_000).abs() < 50, "{held:?}");
        assert!(held.1 + 12_000 < free.1, "{held:?} {free:?}");
    }

    /// A limit holds the pictures while the card has time to spare: the frames do
    /// not line up before its clock, and none is late for it.
    #[test]
    fn frames_do_not_line_up_before_a_limit() {
        for card in [15_000, 20_000, 23_000, 25_000, 26_000] {
            let run = |by_clock: bool| {
                let mut t = Title::new(2_000);
                (t.hold.by_clock, t.hold.each, t.hold.interval, t.limit) = (by_clock, 2, 26_316, 26_316);
                for i in 0..900 {
                    t.frame(11_000 + jitter(i, 800), 9_000 + jitter(i * 3, 800), card, true);
                }
                (t.period(400), t.age(400))
            };
            let (before, now) = (run(false), run(true));
            assert!((now.0 - 26_316).abs() < 60, "{card}: {before:?} {now:?}");
            assert!(now.1 < card + 14_000 && now.1 + 20_000 < before.1, "{card}: {before:?} {now:?}");
        }
        // The scene gets heavy and light again, and the card's work differs from frame to frame.
        let mut t = Title::new(2_000);
        (t.hold.each, t.hold.interval, t.limit) = (2, 26_316, 26_316);
        for round in 0..4 {
            for (card, period) in [(22_000, 26_316), (29_000, 29_000)] {
                for i in 0..300 {
                    t.frame(11_000 + jitter(i, 1_500), 9_000 + jitter(i * 3, 1_500), card + jitter(i * 7, 1_000), true);
                }
                assert!((t.period(150) - period).abs() < 150, "{round} {card}: {}", t.period(150));
                assert!(t.age(150) < card + 17_000, "{round} {card}: {}", t.age(150));
            }
        }
        // Even work keeps the clock's beat, and a new start (a cut) makes no picture much too late.
        for card in [20_000, 24_000] {
            let mut t = Title::new(2_000);
            (t.hold.each, t.hold.interval, t.limit) = (2, 26_316, 26_316);
            for i in 0..900 {
                if i == 600 {
                    t.hold.forget();
                    t.hold.interval = 26_316;
                }
                t.frame(11_000, 9_000, card, true);
            }
            let longest = |of: std::ops::Range<usize>| t.shown[of].windows(2).map(|w| w[1] - w[0]).max().unwrap();
            assert!(longest(300..600) < 26_316 + 500, "{card}: {}", longest(300..600));
            assert!(longest(600..900) < 26_316 + 4_000, "{card}: {}", longest(600..900));
        }
        // So does another limit, once the frames of the old one are through.
        for (from, to) in [(26_316, 33_333), (33_333, 26_316)] {
            let mut t = Title::new(2_000);
            t.hold.cadence(2, from as u32);
            t.limit = from;
            for i in 0..900 {
                if i == 600 {
                    t.hold.cadence(2, to as u32);
                    t.limit = to;
                }
                t.frame(11_000, 9_000, 20_000, true);
            }
            let longest = t.shown[600..].windows(2).map(|w| w[1] - w[0]).max().unwrap();
            assert!(longest < from.max(to) + 4_000, "{from} {to}: {longest}");
            assert!((t.period(100) - to).abs() < 60, "{from} {to}: {}", t.period(100));
        }
        // With nothing generated, in 2x and with XeMFG all of the wait is made up for at once, as before.
        assert_eq!([0, 1, 2, 3].map(|each| gradual(each, false)), [false, false, true, true]);
        assert_eq!([0, 1, 2, 3].map(|each| gradual(each, true)), [false; 4]);
        let at = |each: u32, xemfg: bool, waits: usize, paced: bool| {
            let mut hold = Hold { each, xemfg, by_clock: true, interval: 26_316, beat: Some((1, 100_000)), ..Hold::new(2_000) };
            (0..waits).for_each(|_| hold.flipped(10_000));
            hold.periods = std::iter::repeat_n(26_316, if paced { PERIODS } else { 0 }).collect();
            hold.clocked(2)
        };
        for (each, xemfg) in [(0, false), (1, false), (1, true), (2, true), (3, true)] {
            assert_eq!([(7, true), (8, true), (8, false)].map(|(n, paced)| at(each, xemfg, n, paced)), [None, Some(134_316), Some(134_316)], "{each} {xemfg}");
        }
        for each in [2, 3] {
            assert_eq!([(4, true), (5, true), (8, false)].map(|(n, paced)| at(each, false, n, paced)), [None, Some(130_316), None], "{each}");
        }
        // A limit the card does not reach changes nothing.
        let run = |by_clock: bool| {
            let mut t = Title::new(3_000);
            (t.hold.by_clock, t.hold.each, t.hold.interval, t.limit) = (by_clock, 2, 26_316, 26_316);
            for i in 0..900 {
                t.frame(11_000 + jitter(i, 800), 9_000 + jitter(i * 3, 800), 29_000, true);
            }
            (t.period(400), t.age(400))
        };
        let (before, now) = (run(false), run(true));
        assert!((now.0 - 29_000).abs() < 60 && (now.1 - before.1).abs() < 1_500, "{before:?} {now:?}");
    }

    /// The title's threads take longer or shorter from frame to frame, now and
    /// then a lot: the ticks keep their beat, the card its work.
    #[test]
    fn held_ticks_keep_a_beat() {
        let run = |keep: bool, steady: Option<[i64; 2]>| {
            let mut t = Title::new(2_000);
            t.hold.steady = steady;
            for i in 0..900 {
                let long = if i % 31 == 0 { 5_000 } else { 0 };
                t.frame(9_000 + jitter(i, 1_500) + long, 8_000 + jitter(i * 3, 1_500), 23_000 + jitter(i * 7, 600), keep);
            }
            (t.period(400), t.age(400), t.uneven(400))
        };
        let (free, loose, steady) = (run(false, None), run(true, None), run(true, Some(STEP)));
        assert!((steady.0 - free.0).abs() < 100, "{free:?} {steady:?}");
        assert!(steady.1 + 8_000 < free.1, "{free:?} {steady:?}");
        assert!(steady.2 < loose.2 && steady.2 <= 2_000, "{loose:?} {steady:?}");
    }

    /// The render thread is the limit: its frames get younger as well, and no
    /// fewer.
    #[test]
    fn ticks_that_would_wait_for_the_render_thread_begin_later() {
        let run = |keep: bool, ready: Option<i64>| {
            let mut t = Title::new(2_000);
            t.hold.ready = ready;
            for i in 0..600 {
                t.frame(13_000 + jitter(i, 700), 22_500 + jitter(i * 3, 700), 19_000, keep);
            }
            (t.period(300), t.age(300), t.uneven(300))
        };
        let (free, card, both) = (run(false, None), run(true, None), run(true, Some(READY_US)));
        // The card alone shows no use for a hold there.
        assert_eq!(free, card);
        assert!((both.0 - free.0).abs() < 60, "{free:?} {both:?}");
        assert!(both.1 + 4_000 < free.1 && both.2 <= free.2, "{free:?} {both:?}");
        // Where the ticks themselves are, nothing is held.
        let mut t = Title::new(2_000);
        for i in 0..600 {
            t.frame(24_000 + jitter(i, 700), 9_000, 19_000, true);
        }
        assert!((t.period(300) - 24_000).abs() < 60, "{}", t.period(300));
    }

    #[test]
    fn a_line_that_is_there_is_let_out_without_losing_the_card() {
        let mut t = Title::new(3_000);
        for i in 0..200 {
            t.frame(11_000 + jitter(i, 800), 9_000, 26_000, false);
        }
        let (old, from) = (t.age(50), t.shown.len());
        for i in 0..200 {
            t.frame(11_000 + jitter(i, 800), 9_000, 26_000, true);
        }
        // Not one frame later for it.
        let worst = t.shown[from - 1..].windows(2).map(|w| w[1] - w[0]).max().unwrap();
        assert!(worst < 26_050, "{worst}");
        assert!(t.age(50) + 25_000 < old, "{} {old}", t.age(50));
    }

    /// A line of `card` frames, then the hold for `held` more: how long before
    /// the card is free each of their ticks began, and how often it would
    /// have given up.
    fn let_out(t: &mut Title, card: i64, held: usize) -> (Vec<i64>, u32) {
        for i in 0..200 {
            t.frame(12_800 + jitter(i, 800), 17_000, card, false);
        }
        let mut stuck = 0;
        let leads = (0..held).map(|i| {
            t.frame(12_800 + jitter(i, 800), 17_000, card, true);
            stuck += u32::from(t.hold.stuck());
            t.hold.lead.unwrap()
        });
        (leads.collect(), stuck)
    }

    #[test]
    fn a_line_that_was_let_out_does_not_come_back() {
        for card in [26_000, 34_000, 41_500] {
            let mut t = Title::new(3_000);
            let from = 200;
            let (leads, stuck) = let_out(&mut t, card, 400);
            // Later and later, but for what the ticks differ by.
            let back = leads.windows(2).map(|l| l[1] - l[0]).max().unwrap();
            assert!(back < 3_000, "{card}: {back} {leads:?}");
            assert_eq!(stuck, 0, "{card}");
            let worst = t.shown[from - 1..].windows(2).map(|w| w[1] - w[0]).max().unwrap();
            assert!(worst < card + 50, "{card}: {worst}");
            assert!(t.age(100) < card + 25_000, "{card}: {}", t.age(100));
        }
    }

    #[test]
    fn a_tick_nothing_is_known_for_is_never_held_past_the_card() {
        // Presents stood in all of the last frames and do no more. The card
        // is done with the frame ahead at 100 ms, the title ready at 60.
        let plan = |lead: i64, keep: bool| {
            let last = Way { frame: 40, done: 100_000, ..Way::default() };
            let mut hold = Hold { last: Some(last), lead: Some(lead), keep, ..Hold::new(2_000) };
            hold.needs.extend([None; WINDOW]);
            hold.works.extend([42_000; PERIODS]);
            hold.presents.extend([(38, 9_000), (39, 100), (40, 100)]);
            hold.plan(41, 60_000)
        };
        assert_eq!(plan(25_000, true), Some(75_000));
        // The last tick took long and the next one is to catch up.
        assert_eq!((plan(0, true), plan(-15_000, true)), (None, None));
        assert_eq!(plan(25_000, false), None);
    }

    #[test]
    fn a_line_of_slow_frames_is_let_out_as_well() {
        for card in [56_000, 60_000, 80_000] {
            let mut t = Title::new(3_000);
            let (leads, stuck) = let_out(&mut t, card, 200);
            let out = leads.iter().position(|&l| l < 40_000);
            assert!(out.is_some_and(|n| n < 60), "{card}: {out:?}");
            assert_eq!(stuck, 0, "{card}");
            assert!((t.period(100) - card).abs() < 50, "{card}: {}", t.period(100));
            assert!(t.age(100) < card + 25_000, "{card}: {}", t.age(100));
        }
    }

    #[test]
    fn the_longest_hold_goes_by_the_frames() {
        let of = |period: i64, by_frame: bool| {
            let mut hold = Hold { by_frame, ..Hold::new(0) };
            hold.periods.extend([period; PERIODS]);
            hold.most()
        };
        assert_eq!(Hold::new(0).most(), Hold::MOST);
        assert_eq!((of(26_000, true), of(60_000, true), of(240_000, true)), (Hold::MOST, 60_000, Hold::EVER));
        assert_eq!(of(60_000, false), Hold::MOST);
    }

    #[test]
    fn a_line_built_behind_slow_threads_is_let_out_again() {
        let mut t = Title::new(3_000);
        for round in 0..6 {
            // The title's threads are the limit, then the card is.
            for i in 0..100 {
                t.frame(33_000 + jitter(i, 1_000), 12_000, 20_000, true);
            }
            for i in 0..200 {
                t.frame(11_000 + jitter(i, 800), 9_000, 26_000, true);
            }
            assert!(t.age(50) < 55_000, "{round}: {}", t.age(50));
            assert!((t.period(100) - 26_000).abs() < 60, "{round}: {}", t.period(100));
        }
    }

    #[test]
    fn presents_that_stand_whatever_it_does_make_it_give_up() {
        let mut h = Hold::new(2_000);
        let mut ticks = 0;
        for frame in 1.. {
            h.returned(frame, 8_000);
            ticks += 1;
            if h.stuck() {
                break;
            }
        }
        assert_eq!(ticks, STUCK);
        // A line that is let out in time never does, nor a present now and then.
        for frame in 0..20_000 {
            h.returned(frame, if frame % 400 < 130 || frame % 7 == 0 { 8_000 } else { 100 });
            assert!(!h.stuck(), "{frame}");
        }
        assert_eq!((rest_ms(0), rest_ms(1), rest_ms(200)), (30_000, 60_000, 7_680_000));
    }

    #[test]
    fn held_ticks_at_half_the_titles_rate_are_told() {
        let of = |interval: u32, period: i64| {
            let mut hold = Hold { interval, ..Hold::new(0) };
            hold.periods.extend([period; PERIODS]);
            hold
        };
        // 2x in the report: 15 frames a second of 30, most ticks held some 45 ms, a few not at all.
        let mut h = of(33_333, 66_700);
        let told = (1..=4 * HALVES).find(|i| h.halved(if i % 16 == 0 { 0 } else { 45_000 }));
        assert!(told.is_some_and(|n| (HALVES..2 * HALVES).contains(&n)), "{told:?}");
        assert_eq!(h.half, 0);
        // At the title's rate, above half of it, with nothing held, and half of 60: never.
        for (interval, period, held) in [(33_333, 33_333, 11_000), (33_333, 50_000, 30_000), (33_333, 66_700, 0), (16_667, 33_333, 20_000)] {
            let mut h = of(interval, period);
            assert!((0..20 * HALVES).all(|_| !h.halved(held)), "{interval} {period} {held}");
        }
        // With a limit above 30 it is the same lock: 15 frames a second, most ticks held some 45 ms.
        for interval in [16_667, 25_000, 8_333] {
            let mut h = of(interval, 65_500);
            let told = (1..=4 * HALVES).find(|i| h.halved(if i % 16 == 0 { 0 } else { 45_000 }));
            assert!(told.is_some_and(|n| (HALVES..2 * HALVES).contains(&n)), "{interval} {told:?}");
        }
        // A card that is the limit at 17 or 20 a second (as in the reports), and a limit nobody has said: never.
        for (interval, period, held) in [(16_667, 57_000, 40_000), (16_667, 50_000, 30_000), (0, 66_700, 45_000)] {
            let mut h = of(interval, period);
            assert!((0..20 * HALVES).all(|_| !h.halved(held)), "{interval} {period} {held}");
        }
        // Nor where only every other tick says so.
        let mut h = of(33_333, 66_700);
        assert!((0..20 * HALVES).all(|i| !h.halved(if i % 2 == 0 { 45_000 } else { 0 })));
    }

    #[test]
    fn what_a_loading_screen_showed_ends_as_the_world_comes() {
        let mut rests = Rests { times: 0, world: true, elsewhere: false };
        // Before the first world, and on a loading screen between two: any number of them, each as short as the first.
        for _ in 0..3 {
            assert!(!rests.seen(false));
            assert_eq!([rests.begins(), rests.begins()], [30_000; 2]);
            assert!(!rests.seen(false));
            assert!(rests.seen(true), "the world comes");
            assert!(!rests.seen(true), "and is there");
        }
        // Those of the world itself are as they were, also behind a loading screen that said nothing.
        assert_eq!([rests.begins(), rests.begins()], [30_000, 60_000]);
        assert!(!rests.seen(false) && !rests.seen(true));
        assert_eq!(rests.begins(), 120_000);
    }

    #[test]
    fn the_need_leaves_out_a_long_frame_but_not_what_the_scene_does() {
        let of = |needs: &[i64]| {
            let mut hold = Hold::new(0);
            hold.needs.extend(needs.iter().map(|&n| Some(n)));
            hold.need()
        };
        assert_eq!(of(&[]), None);
        assert_eq!(of(&[9_000]), Some(9_000));
        assert_eq!(of(&[9_000, 9_100, 40_000, 35_000, 9_300]), Some(9_300));
        assert_eq!(of(&[9_000, 9_100, 12_000, 9_300]), Some(12_000));
        // Three of them are how it is now.
        assert_eq!(of(&[9_000, 40_000, 41_000, 39_000]), Some(41_000));
    }

    #[test]
    fn one_long_frame_leaves_the_hold_to_those_behind_it() {
        // The tick's part and the render thread's, in turn.
        for (tick, render) in [(30_000, 0), (0, 30_000)] {
            let mut t = Title::new(3_000);
            for i in 0..300 {
                t.frame(11_000 + jitter(i, 800), 9_000 + jitter(i * 3, 800), 26_000, true);
            }
            let calm = t.age(100);
            t.frame(11_000 + tick, 9_000 + render, 26_000, true);
            for i in 0..8 {
                t.frame(11_000 + jitter(i, 800), 9_000 + jitter(i * 3, 800), 26_000, true);
            }
            for i in 0..WINDOW {
                t.frame(11_000 + jitter(i, 800), 9_000 + jitter(i * 3, 800), 26_000, true);
            }
            let after = t.age(WINDOW);
            assert!(after < calm + 2_000, "{after} after {calm}");
        }
    }

    /// One frame the card takes long for is late itself; the hold makes none behind it late as well.
    #[test]
    fn one_slow_frame_of_the_card_is_not_paid_for_twice() {
        // As without a limit, and at 60, 30 and 25 frames a second.
        for card in [9_000, 16_667, 33_333, 40_000] {
            let mut t = Title::new(MARGIN_US);
            for i in 0..300 {
                t.frame(card / 3 + jitter(i, 300), card / 4, card, true);
            }
            let (calm, from) = (t.age(50), t.shown.len());
            t.frame(card / 3, card / 4, 2 * card, true);
            for i in 0..100 {
                t.frame(card / 3 + jitter(i, 300), card / 4, card, true);
            }
            let after: Vec<_> = t.shown[from..].windows(2).map(|w| w[1] - w[0]).collect();
            assert!(after.iter().all(|a| (a - card).abs() < 50), "{card}: {after:?}");
            assert!(t.age(50) < calm + 1_000, "{card}: {} after {calm}", t.age(50));
        }
    }

    #[test]
    fn slow_threads_are_not_held() {
        let run = |keep: bool| {
            let mut t = Title::new(3_000);
            for i in 0..600 {
                t.frame(33_000 + jitter(i, 1_000), 12_000, 20_000, keep);
            }
            t.period(300)
        };
        assert!((run(true) - run(false)).abs() < 100, "{} {}", run(true), run(false));
    }

    #[test]
    fn a_scene_that_gets_heavier_takes_the_hold_back_at_once() {
        let mut t = Title::new(3_000);
        for i in 0..300 {
            t.frame(8_000 + jitter(i, 500), 6_000, 26_000, true);
        }
        let before = t.shown.len();
        for i in 0..200 {
            t.frame(17_000 + jitter(i, 500), 9_000, 27_000, true);
        }
        // What the card stood without work for in all, in milliseconds.
        let lost: i64 = t.shown[before - 1..].windows(2).map(|w| w[1] - w[0] - 27_000).sum();
        assert!(lost < 30_000, "{lost}");
        assert!((t.period(100) - 27_000).abs() < 50, "{}", t.period(100));
    }

    #[test]
    fn a_scene_that_gets_lighter_keeps_the_card_busy() {
        let mut t = Title::new(3_000);
        for i in 0..300 {
            t.frame(11_000 + jitter(i, 800), 9_000 + jitter(i * 3, 800), 35_000, true);
        }
        let before = t.shown.len();
        for i in 0..100 {
            t.frame(11_000 + jitter(i, 800), 9_000 + jitter(i * 3, 800), 22_000, true);
        }
        let lost: i64 = t.shown[before - 1..].windows(2).map(|w| w[1] - w[0] - 22_000).sum();
        assert!(lost < 30_000, "{lost}");
        assert!((t.period(50) - 22_000).abs() < 50, "{}", t.period(50));
    }

    #[test]
    fn a_long_frame_or_a_stop_never_holds_for_long() {
        let mut t = Title::new(3_000);
        for i in 0..300 {
            let long = if i % 50 == 49 { 90_000 } else { 26_000 };
            t.frame(9_000, 7_000, long, true);
        }
        // The title stood in a menu for a minute: `frame` checks every hold.
        for f in &mut t.free {
            *f += 60_000_000;
        }
        for _ in 0..100 {
            t.frame(9_000, 7_000, 26_000, true);
        }
        assert!((t.period(50) - 26_000).abs() < 50, "{}", t.period(50));
    }

    #[test]
    fn presents_told_after_their_landing_count_too() {
        let mut h = Hold::new(3_000);
        for f in 1..=40u64 {
            let t = f as i64 * 20_000;
            h.began(f, t, 0);
            h.landed(2 * f, t + 10_000, t + 15_000);
            h.landed(2 * f + 1, t + 11_000, t + 28_000);
            h.presented(f, 2 * f + 1);
        }
        assert_eq!(h.last.map(|w| w.frame), Some(40));
        assert_eq!(h.period(), Some(20_000));
        assert_eq!(h.needs.len(), WINDOW);
        // Nothing but the last frame is known of a much later one.
        assert_eq!(h.plan(41 + AHEAD, 0), None);
    }

    #[test]
    fn a_synced_screen_with_room_leaves_the_ticks_to_the_hold() {
        let run = |hold: &mut Hold, period: i64, pictures: i64, frames: u32| {
            hold.periods = [period; PERIODS].into();
            (0..frames).map(|_| hold.roomy(6_667, pictures)).last().unwrap()
        };
        let mut hold = Hold::new(0);
        // 42 frames a second on a screen of 150 Hz, then with one more
        // generated to each.
        assert!(!run(&mut hold, 23_800, 1, ROOM_FRAMES[0] - 1) && run(&mut hold, 23_800, 1, 1));
        assert!(run(&mut hold, 23_800, 2, 200));
        // Three more to each take all of the refreshes: the driver's.
        assert!(run(&mut hold, 27_000, 4, ROOM_FRAMES[1] - 1) && !run(&mut hold, 27_000, 4, 1));
        // Between the two bounds it stays as it is.
        let between = 6_667 * 100 / 85;
        assert!(!run(&mut hold, between, 1, 200));
        assert!(run(&mut hold, 23_800, 1, 200) && run(&mut hold, between, 1, 200));
        // One long or short frame says nothing, nor does a title that stood
        // still, whose next frames are not known yet.
        assert!(run(&mut hold, 7_000, 1, 1) && run(&mut hold, 23_800, 1, 1) && run(&mut hold, 7_000, 1, ROOM_FRAMES[1] - 1));
        hold.forget();
        assert!(hold.roomy(6_667, 1));
    }

    /// V-Sync with 2x, 3x and 4x: the ticks are the hold's only while all the
    /// pictures leave the screen room, and the driver's again before they line up.
    #[test]
    fn generated_pictures_need_room_of_their_own() {
        let run = |hold: &mut Hold, period: i64, refresh: i64, each: u32, frames: u32| {
            hold.more_pictures(each);
            hold.generated(each);
            hold.periods = [period; PERIODS].into();
            (0..frames).map(|_| hold.roomy(refresh, i64::from(each) + 1)).last().unwrap()
        };
        for each in 1..=3 {
            let pictures = i64::from(each) + 1;
            let mut hold = Hold::new(0);
            // Three quarters of a 240 Hz screen's refreshes.
            let roomy = 4_167 * pictures * 100 / 75;
            assert!(!run(&mut hold, roomy, 4_167, each, ROOM_FRAMES[0] - 1) && run(&mut hold, roomy, 4_167, each, 1), "{each}");
            // As many as it shows, and a few less: the driver has them within eight frames, and keeps them.
            for near in [100, 97, 92] {
                let period = 4_167 * pictures * 100 / near;
                assert!(run(&mut hold, roomy, 4_167, each, 200), "{each} {near}");
                assert!(!run(&mut hold, period, 4_167, each, ROOM_FRAMES[1]), "{each} {near}");
                assert!(!run(&mut hold, period, 4_167, each, 500), "{each} {near}");
            }
        }
        // From nothing generated to 2x and to 4x: the old room does not count until it was seen anew.
        let mut hold = Hold::new(0);
        assert!(run(&mut hold, 33_333, 6_944, 0, 200));
        for each in [1, 3] {
            assert!(!run(&mut hold, 40_000, 6_944, each, ROOM_FRAMES[0] - 1), "{each}");
            assert!(run(&mut hold, 40_000, 6_944, each, 1) || each == 3, "{each}");
        }
        // Fewer leave more of it.
        assert!(run(&mut hold, 40_000, 6_944, 1, 200) && run(&mut hold, 40_000, 6_944, 0, 1));
    }

    #[test]
    fn the_ticks_are_the_drivers_until_the_hold_would_hold_them() {
        let run = |hold: &mut Hold, held: i64, ticks: u32| (0..ticks).map(|_| hold.useful(held)).last().unwrap();
        let mut hold = Hold::new(0);
        // The title's threads are the limit: nothing to hold.
        assert!(!run(&mut hold, 0, 10 * LOOKS) && !run(&mut hold, TAKES.1 - 1, LOOKS));
        // The card is, and it has to be for a while.
        assert!(!run(&mut hold, 8_000, LOOKS - 1) && run(&mut hold, 8_000, 1));
        // A short hold in some of them keeps them; none gives them back.
        for _ in 0..3 {
            assert!(run(&mut hold, KEEPS.1, KEEPS.0) && run(&mut hold, 0, LOOKS - KEEPS.0));
        }
        // A cut or a load changes nothing by itself.
        hold.forget();
        assert!(hold.useful && !run(&mut hold, 0, LOOKS));
        // Every now and then is not enough to take them.
        assert!(!run(&mut hold, 8_000, TAKES.0 - 1) && !run(&mut hold, 0, LOOKS + 1 - TAKES.0));
    }

    #[test]
    fn a_hold_that_had_nothing_to_hold_waits_longer_each_time() {
        let run = |hold: &mut Hold, held: i64, looks: u32| (0..looks * LOOKS).map(|_| hold.useful(held)).last().unwrap();
        // The title's threads are the limit, and only the driver's sleep makes
        // the hold look useful: it takes the ticks and gives them back.
        let mut hold = Hold::new(0);
        let mut pause = PAUSES[0];
        for _ in 0..10 {
            assert!(run(&mut hold, 7_000, 1) && !run(&mut hold, 0, 1));
            assert!(!run(&mut hold, 7_000, pause), "{pause}");
            pause = (pause * 2).min(PAUSES[1]);
        }
        assert_eq!(pause, PAUSES[1]);
        // Useful for long, it is asked again soon after the next time.
        assert!(run(&mut hold, 7_000, 1 + SETTLED) && !run(&mut hold, 0, 1));
        assert!(!run(&mut hold, 7_000, PAUSES[0]) && run(&mut hold, 7_000, 1));
        // Another number of generated frames is another matter.
        assert!(!run(&mut hold, 0, 1));
        hold.generated(1);
        assert!(run(&mut hold, 7_000, 1));
        assert!(!run(&mut hold, 0, 1));
        hold.generated(1);
        assert!(!run(&mut hold, 7_000, PAUSES[0]));
    }

    #[test]
    fn a_change_of_film_rate_or_generation_does_not_sleep_on_the_old_prediction() {
        for (before, after) in [((1, 16_666), (0, 16_666)), ((0, 33_333), (0, 16_667)), ((0, 16_667), (1, 33_333))] {
            let mut title = Title::new(MARGIN_US);
            title.hold.cadence(before.0, before.1);
            for _ in 0..80 {
                title.frame(6_000, 6_000, 20_000, true);
            }
            let frame = title.begun.len() as u64 + 1;
            let now = title.free[0];
            let h = &mut title.hold;
            h.cadence(before.0, before.1 + 1);
            assert!(h.plan(frame, now).is_some(), "rounding kept the prediction");
            h.cadence(after.0, after.1);
            assert_eq!(h.plan(frame, now), None);
            assert_eq!(h.would(frame, now), 0);
            assert_eq!(h.counts.ticks, 80);
            for _ in 0..80 {
                title.frame(6_000, 6_000, 20_000, true);
            }
            assert!(title.hold.plan(frame + 80, title.free[0]).is_some());
        }
    }

    #[test]
    fn what_a_tick_would_have_been_held_changes_nothing() {
        let mut title = Title::new(2_000);
        for _ in 0..80 {
            title.frame(6_000, 6_000, 20_000, true);
        }
        let frame = title.begun.len() as u64 + 1;
        let now = title.free[0];
        let (lead, ways) = (title.hold.lead, title.hold.ways.len());
        let would = title.hold.would(frame, now);
        title.hold.steady = None;
        assert_eq!(would, title.hold.plan(frame, now).map_or(0, |at| at - now));
        assert!(would > 0, "{would}");
        title.hold.would(frame, now);
        assert!(title.hold.counted.is_none() && title.hold.lead == lead && title.hold.ways.len() == ways);
    }

    #[test]
    fn a_tick_without_a_present_is_left_out() {
        let mut h = Hold::new(3_000);
        h.began(1, 1, 0);
        h.began(2, 20_000, 0);
        h.presented(2, 5);
        h.landed(5, 30_000, 40_000);
        assert_eq!(h.last.map(|w| w.frame), Some(2));
        assert!(h.ways.is_empty());
    }

    /// A look's ticks, all held `held`, with the card without work for `dry`
    /// before each frame: whether the driver has the ticks after it.
    fn look(lend: &mut Lend, held: i64, dry: i64) -> bool {
        let mut has = false;
        for _ in 0..LOOKS {
            lend.done(dry);
            has = lend.tick(held);
        }
        has
    }

    #[test]
    fn a_line_nothing_can_be_held_for_is_lent_to_the_driver_until_the_hold_holds() {
        let mut lend = Lend::default();
        assert!(!look(&mut lend, 3_000, 200));
        assert!(look(&mut lend, 0, 200));
        // The driver's sleep has taken the line away.
        assert!(!look(&mut lend, 4_000, 200));
        for _ in 0..50 {
            assert!(!look(&mut lend, 4_000, 200));
        }
        // After that long the next pause is the shortest again.
        assert_eq!((lend.rest, lend.rests), (0, PAUSES[0]));
    }

    #[test]
    fn nothing_is_lent_where_the_card_stands_without_work() {
        let mut lend = Lend::default();
        assert!((0..500).all(|_| !look(&mut lend, 0, 3_300)));
        // Nor before enough frames were done to know.
        let mut lend = Lend::default();
        assert!((0..LOOKS * 9).all(|_| !lend.tick(0)));
    }

    #[test]
    fn ticks_the_driver_does_not_help_are_lent_ever_more_seldom() {
        let mut lend = Lend::default();
        let had: Vec<bool> = (0..2_000).map(|_| look(&mut lend, 0, 0)).collect();
        assert_eq!(had[..12], [true, true, true, false, false, false, false, false, true, true, true, false]);
        assert!(had[1_000..].iter().filter(|&&h| h).count() <= 16);
        // More or fewer generated frames are another matter.
        let mut hold = Hold::new(1_000);
        hold.lend = lend;
        hold.forget();
        assert_eq!(hold.lend.rests, PAUSES[1]);
        hold.generated(3);
        assert_eq!(hold.lend.rests, PAUSES[0]);
    }
}
