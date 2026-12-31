//! The title's update thread looks on for a moment before it sleeps for a graph of jobs.
//!
//! A tick of the update is a list of systems, one after another, and many of them wait for a graph of jobs the workers run. All of these waits are
//! one function, `TaskGraph_WaitAndReset` (+0x5098940, called or jumped to at 17 places). It reads how much of the graph is not done yet, and if that is anything
//! it sets the word's top bit and sleeps at an event. Whoever does the last job sees the bit and signals the event. On a PC that takes the thread about
//! 5 microseconds to get up again and the worker about 3 to signal, however little was left to do.
//!
//! So it looks at that word for up to 30 microseconds first. If the graph is done by then, nobody sleeps and nobody signals. Nothing of the title's
//! own protocol is changed for that: we only read, before its function does, and then its function runs as it is. To the title it is as if the thread
//! had come a little later. The workers are woken first (`joinwake.rs`, whose hook this uses, so there is no further place in the title that is changed).
//!
//! Most graphs take longer than that, and looking for nothing only takes a processor from others. So each place that waits is judged by itself
//! ([`Site`]): after [`MISSES`] looks for nothing, one behind the other, only one wait in [`EVERY`] is looked at there, until one of those is short.
//!
//! How long the update thread looks is `LARP_UPDATE_SPIN_US=<microseconds>`, 30 by itself and 200 at most; `0` leaves the wait as the title has it. By
//! itself it is off where the frame's threads have fewer than [`ENOUGH`] processors: there a look for nothing was seen to hold up the workers it waits
//! for. It is also off where the join wake is (a mod that changes this code turns that off), and where that only reports.
//!
//! With `LARP_UPDATE_WAITS=1` the log says every ten seconds how many such waits a frame has, how long they are, and what the looks were good for. Off by
//! default, for this one needs a second hook, at the end of the wait.
//!
//! The idea is EngineHook's (GPL-3.0-or-later, `crates/enginehook-adapter/src/job_wake`), which has the title's job workers look on so before they
//! sleep. Here those did already (`jobs.rs`); this is the thread that waits for them.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::time::{Duration, Instant};

use super::joinwake::WAIT_RESET as WAIT;

/// The title's function, all of it: read the count, and if it is not nought, set the top bit, wait and make it nought.
const WAIT_CODE: [u8; 97] = [
    0x56, 0x48, 0x83, 0xEC, 0x20, 0x8B, 0x41, 0x48, 0x85, 0xC0, 0x75, 0x24, 0xC6, 0x81, 0xC1, 0x00, 0x00, 0x00, 0x00, 0x48, 0x8D, 0x15, 0x56, 0x00, 0x00,
    0x00, 0x48, 0x8B, 0x01, 0x48, 0x8B, 0x40, 0x40, 0x48, 0x39, 0xD0, 0x75, 0x33, 0x48, 0x83, 0xC4, 0x20, 0x5E, 0xE9, 0x40, 0x00, 0x00, 0x00, 0xB8, 0x00,
    0x00, 0x00, 0x80, 0xF0, 0x0F, 0xC1, 0x41, 0x48, 0x85, 0xC0, 0x74, 0x12, 0x48, 0x8B, 0x41, 0x50, 0x48, 0x89, 0xCE, 0x48, 0x89, 0xC1, 0xE8, 0x43, 0xFB,
    0x0D, 0xFB, 0x48, 0x89, 0xF1, 0xC7, 0x41, 0x48, 0x00, 0x00, 0x00, 0x00, 0xEB, 0xB3, 0x48, 0x83, 0xC4, 0x20, 0x5E, 0x48, 0xFF, 0xE0,
];
/// In a graph: how much of it is not done.
const COUNT: usize = 0x48;

const USUAL_US: u32 = 30;
const MOST_US: u32 = 200;
/// Processors for the frame's threads.
const ENOUGH: usize = 8;

/// So many looks for nothing in a row, and a place is only tried now and then.
const MISSES: u32 = 8;
/// Then one wait in so many is looked at.
const EVERY: u32 = 64;

/// Up to how many microseconds, for the lengths of the waits. (What is longer comes last.)
const LENGTHS: [u32; 12] = [2, 5, 10, 20, 30, 40, 60, 100, 200, 500, 1000, 3000];
const TOLD_EVERY: Duration = Duration::from_secs(10);

/// How long the update thread looks (nought: not at all), and whether its waits are measured.
static LOOK_US: AtomicU32 = AtomicU32::new(0);
static MEASURED: AtomicBool = AtomicBool::new(false);
static BASE: AtomicU64 = AtomicU64::new(0);

/// How long it looks if nobody says. `report_only`: nothing is to change unless it is asked for by name.
fn usual_us(report_only: bool, processors: usize) -> u32 {
    if report_only || processors < ENOUGH { 0 } else { USUAL_US }
}

fn look_us(raw: Option<&str>, usual: u32) -> u32 {
    let Some(raw) = raw.map(str::trim).filter(|raw| !raw.is_empty()) else { return usual };
    match raw.to_ascii_lowercase().as_str() {
        "off" | "false" | "no" => 0,
        "on" | "true" | "yes" => USUAL_US,
        number => match number.parse::<u32>() {
            Ok(us) => us.min(MOST_US),
            Err(_) => {
                tracing::warn!("update waits: LARP_UPDATE_SPIN_US={raw} is no number of microseconds, up to {MOST_US}");
                usual
            }
        },
    }
}

/// What became of one wait.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    /// The graph was done before the look was over.
    Over,
    /// It was not.
    Nothing,
    /// There was none, for the waits here are long.
    LeftOut,
}

/// A place in the title that waits. (Only the update thread writes here.)
struct Site {
    /// Where it goes on after the wait; nought: nobody's yet.
    from: AtomicU32,
    /// Looks for nothing in a row, and the waits since the last look.
    misses: AtomicU32,
    since: AtomicU32,
    /// For the log: by what became of them, by length, and all of their nanoseconds.
    looks: [AtomicU32; 3],
    lengths: [AtomicU32; LENGTHS.len() + 1],
    nanos: AtomicU64,
}

fn one_more(count: &AtomicU32) {
    count.store(count.load(Relaxed).wrapping_add(1), Relaxed);
}

impl Site {
    const fn new() -> Site {
        Site {
            from: AtomicU32::new(0),
            misses: AtomicU32::new(0),
            since: AtomicU32::new(0),
            looks: [const { AtomicU32::new(0) }; 3],
            lengths: [const { AtomicU32::new(0) }; LENGTHS.len() + 1],
            nanos: AtomicU64::new(0),
        }
    }

    /// Whether this wait is worth a look.
    fn worth(&self) -> bool {
        if self.misses.load(Relaxed) < MISSES {
            return true;
        }
        let since = self.since.load(Relaxed) + 1;
        self.since.store(since % EVERY, Relaxed);
        since == EVERY
    }

    /// Looks at `count` until it is nought, for `most` at the longest.
    fn look(&self, count: &AtomicU32, most: Duration) -> Look {
        if !self.worth() {
            return Look::LeftOut;
        }
        if nought_within(count, most) {
            self.misses.store(0, Relaxed);
            Look::Over
        } else {
            self.misses.store((self.misses.load(Relaxed) + 1).min(MISSES), Relaxed);
            Look::Nothing
        }
    }

    fn note(&self, look: Look, took: Duration) {
        one_more(&self.looks[look as usize]);
        let at = LENGTHS.iter().position(|&us| took <= Duration::from_micros(us.into())).unwrap_or(LENGTHS.len());
        one_more(&self.lengths[at]);
        self.nanos.store(self.nanos.load(Relaxed) + took.as_nanos() as u64, Relaxed);
    }
}

/// (`Acquire`, for what the jobs wrote is read next.)
fn nought_within(count: &AtomicU32, most: Duration) -> bool {
    /// Between two looks at the clock: about a tenth of a microsecond.
    const PAUSES: u32 = 4;
    let begun = Instant::now();
    loop {
        for _ in 0..PAUSES {
            std::hint::spin_loop();
            if count.load(Acquire) == 0 {
                return true;
            }
        }
        if begun.elapsed() >= most {
            return false;
        }
    }
}

/// Twice as many as there are; where they are all taken, the rest share the last one tried.
static SITES: [Site; 32] = [const { Site::new() }; 32];

/// The one that goes on at `from`.
fn site(sites: &'static [Site; 32], from: u32) -> &'static Site {
    let first = (from.wrapping_mul(0x9E37_79B9) >> 27) as usize;
    let mut found = &sites[first % sites.len()];
    for i in 0..sites.len() {
        found = &sites[(first + i) % sites.len()];
        match found.from.load(Relaxed) {
            0 => {
                found.from.store(from, Relaxed);
                break;
            }
            other if other == from => break,
            _ => {}
        }
    }
    found
}

/// A wait that is measured and not over yet.
#[derive(Clone, Copy)]
struct Open {
    graph: u64,
    site: &'static Site,
    begun: Instant,
    look: Look,
    /// When the title's own part of the wait began.
    looked: Duration,
}

thread_local! {
    static OPEN: Cell<Option<Open>> = const { Cell::new(None) };
}

/// The update thread is about to wait for `graph` and to go on at `back`; whoever can help is awake.
///
/// # Safety
/// `graph` is one of the title's, which its own function reads next.
pub(super) unsafe fn before(graph: u64, back: u64) {
    let (us, measured) = (LOOK_US.load(Relaxed), MEASURED.load(Relaxed));
    if us == 0 && !measured {
        return;
    }
    // SAFETY: by contract; the title changes it with locked instructions only while jobs run.
    let count = unsafe { &*((graph as usize + COUNT) as *const AtomicU32) };
    if count.load(Acquire) == 0 {
        return;
    }
    let site = site(&SITES, back.wrapping_sub(BASE.load(Relaxed)) as u32);
    let begun = measured.then(Instant::now);
    let look = if us == 0 { Look::LeftOut } else { site.look(count, Duration::from_micros(us.into())) };
    if let Some(begun) = begun {
        let looked = begun.elapsed();
        let open = Open { graph, site, begun, look, looked };
        // (One that is still there was over right behind its look: the title had no wait to end.)
        let before = OPEN.try_with(|o| o.replace((look != Look::Over).then_some(open))).ok().flatten();
        if super::jobs::plays() {
            if let Some(before) = before {
                before.site.note(before.look, before.looked);
            }
            if look == Look::Over {
                site.note(look, looked);
            }
        }
    }
}

/// The title's wait for `graph` is over (only where it slept, and only where [`install`] asked for this).
pub(super) fn after(graph: u64) {
    if !MEASURED.load(Relaxed) {
        return;
    }
    let Ok(Some(open)) = OPEN.try_with(Cell::get) else { return };
    if open.graph == graph {
        let _ = OPEN.try_with(|o| o.set(None));
        if super::jobs::plays() {
            open.site.note(open.look, open.begun.elapsed());
        }
    }
}

/// What there is to say after so many `frames`: all of them, their lengths, and each place, the one that waits longest first.
fn lines(sites: &[Site], frames: u64, us: u32) -> Vec<String> {
    let each = |n: f64| n / frames.max(1) as f64;
    let read = |n: &AtomicU32| u64::from(n.load(Relaxed));
    let mut there: Vec<_> = sites
        .iter()
        .map(|s| (s.from.load(Relaxed), s.nanos.load(Relaxed), s.looks.each_ref().map(read), s.lengths.each_ref().map(read)))
        .filter(|s| s.2 != [0; 3])
        .collect();
    if there.is_empty() {
        return Vec::new();
    }
    there.sort_by_key(|s| std::cmp::Reverse(s.1));
    let looks = [0, 1, 2].map(|i| there.iter().map(|s| s.2[i]).sum::<u64>() as f64);
    let lengths: Vec<String> = (0..=LENGTHS.len())
        .map(|i| {
            let n = each(there.iter().map(|s| s.3[i]).sum::<u64>() as f64);
            LENGTHS.get(i).map_or_else(|| format!("longer {n:.2}"), |us| format!("{us} us {n:.2}"))
        })
        .collect();
    let mut lines = vec![
        format!(
            "update waits: {frames} frames, each with {:.1} waits of {:.0} us together; with a look of {us} us {:.2} were over in it, {:.2} were not, {:.2} \
             had none",
            each(looks.iter().sum()),
            each(there.iter().map(|s| s.1).sum::<u64>() as f64 / 1000.0),
            each(looks[0]),
            each(looks[1]),
            each(looks[2]),
        ),
        format!("update waits: a frame has, up to {}", lengths.join(", ")),
    ];
    lines.extend(there.iter().map(|(from, nanos, looks, lengths)| {
        let all = looks.iter().sum::<u64>() as f64;
        let short = LENGTHS.iter().zip(lengths).filter(|(us, _)| **us <= USUAL_US).map(|(_, n)| n).sum::<u64>() as f64;
        format!(
            "update waits: before +{from:#x} {:.2} a frame of {:.0} us, {:.1} % within {USUAL_US} us; {} over in the look, {} not, {} without",
            each(all),
            *nanos as f64 / 1000.0 / all,
            100.0 * short / all,
            looks[0],
            looks[1],
            looks[2],
        )
    }));
    lines
}

/// Says it every ten seconds while the world is drawn, each time for all of it so far.
fn tell() {
    let mut told = 0;
    loop {
        std::thread::sleep(TOLD_EVERY);
        let frames = super::jobs::frames();
        if frames != told {
            told = frames;
            lines(&SITES, frames, LOOK_US.load(Relaxed)).iter().for_each(|line| tracing::info!("{line}"));
        }
    }
}

/// Whether the end of the wait has to be hooked too, for [`after`].
///
/// # Safety
/// The program is mapped at `base`, and nothing of it runs or is changed at [`WAIT`] yet.
pub(super) unsafe fn install(base: usize, report_only: bool) -> bool {
    let usual = usual_us(report_only, super::placement::frame_threads());
    let us = look_us(std::env::var("LARP_UPDATE_SPIN_US").ok().as_deref(), usual);
    let measured = larp_core::switch::on("LARP_UPDATE_WAITS");
    if us == 0 && !measured {
        tracing::info!("update waits: the update thread sleeps for its jobs at once (LARP_UPDATE_SPIN_US, by itself {usual} here)");
        return false;
    }
    if !super::image::matches(base, WAIT, &WAIT_CODE) {
        tracing::warn!("update waits: the wait at +{WAIT:#x} is not the one known, left as it is");
        return false;
    }
    BASE.store(base as u64, Relaxed);
    LOOK_US.store(us, Relaxed);
    let measured = measured
        && match std::thread::Builder::new().name("update waits".into()).spawn(tell) {
            Ok(_) => true,
            Err(error) => {
                tracing::warn!(%error, "update waits: not measured");
                false
            }
        };
    MEASURED.store(measured, Relaxed);
    tracing::info!(measured, "update waits (LARP_UPDATE_SPIN_US={us}): the update thread looks on so long before it sleeps for its jobs");
    measured
}

#[cfg(test)]
mod tests;
