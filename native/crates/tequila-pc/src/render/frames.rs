//! The engine's frames as the rest of the program counts them: which one it is at, how many a second the player wants at the most, whether the world
//! is drawn yet, and how fast they are shown.
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::System::Threading::{WaitOnAddress, WakeByAddressAll};

use super::slow::Slow;

/// Films, menus and the pictures while the game loads have a few hundred draws; the world has thousands.
const WORLD: u64 = 1000;
/// How often the log hears of the rate.
const SAID: Duration = Duration::from_secs(5);

/// Nought: as many as the engine likes.
static MOST: AtomicU32 = AtomicU32::new(0);
static BEGUN: AtomicU64 = AtomicU64::new(0);
static IN_THE_WORLD: AtomicBool = AtomicBool::new(false);
static IN_WORLD_FRAME: AtomicBool = AtomicBool::new(false);

/// At most so many frames a second from here on; none: as many as the engine likes.
pub fn limit(most: Option<u32>) {
    let before = MOST.swap(most.unwrap_or(0), Relaxed);
    if before != most.unwrap_or(0) {
        let mut changed = CHANGED.lock().unwrap_or_else(PoisonError::into_inner);
        *changed = most.map(|to| Changed::to(to, before, *changed, now()));
    }
}

/// `LARP_PC_MAP_FPS_FIX=0`: a frame rate that was raised stays at the old one until the engine asks again, and `LARP_FRAME_CAP` counts generated pictures
/// where there are none (the map, the menus).
pub(super) fn map_fix() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::pace::on("LARP_PC_MAP_FPS_FIX"))
}

/// The limit the engine itself begins with.
const ENGINES: u32 = 30;
/// So many frames after a change the engine may still ask for the length of before. (Players' logs have it up to the fourth.)
const STALE_FOR: u64 = 8;

/// The player's limit was another one a moment ago. The engine reads its settings just before it takes the new ones, asks for frames as long as the old
/// ones said, and not again until something else makes it: from 30 to 60 the game, its map and its menus stayed at 30. (Tequila's
/// `crates/larp-gpu/src/frame.rs` leaves such a request out too.)
#[derive(Clone, Copy)]
struct Changed {
    before: u32,
    now: u32,
    until: u64,
}

static CHANGED: Mutex<Option<Changed>> = Mutex::new(None);

impl Changed {
    /// From `before` (nought: the engine's own) to `to`. Who goes through 40 to 60 is there before the engine has asked for the last time for the 30 of
    /// before: that one is still the one to look for.
    fn to(to: u32, before: u32, last: Option<Changed>, frame: u64) -> Changed {
        let before = if before == 0 { ENGINES } else { before };
        let before = last.filter(|last| frame <= last.until).map_or(before, |last| last.before.min(before));
        Changed { before, now: to, until: frame.saturating_add(STALE_FOR) }
    }

    /// Whether frames of `asked` are what the limit of before asked for. Any other length is the engine's own wish, a film of 30 pictures say.
    fn is_stale(self, asked: Duration, frame: u64) -> bool {
        let before = self.before;
        // (Above 30 the engine asks for a sixtieth, and that is as short as the player likes anyway.)
        frame <= self.until && before <= ENGINES && self.now > before && asked.abs_diff(Duration::from_secs(1) / before) <= Duration::from_micros(2)
    }
}

/// Whether the engine asks for frames as long as the player no longer wants them.
pub(super) fn stale(asked: Duration) -> bool {
    map_fix() && CHANGED.lock().unwrap_or_else(PoisonError::into_inner).is_some_and(|changed| changed.is_stale(asked, now()))
}

pub(crate) fn most() -> Option<u32> {
    if super::idle::rests() {
        return Some(super::idle::RATE);
    }
    let said = Some(MOST.load(Relaxed)).filter(|&n| n > 0);
    [said, caps::shown(), caps::behind()].into_iter().flatten().min()
}

/// Limits from Tequila's `crates/larp-gpu/src/pacing.rs` (GPL-3.0-or-later). Both are off unless somebody asks.
mod caps {
    use super::*;
    use std::sync::OnceLock;

    /// What `LARP_FRAME_CAP` asks for, of all pictures shown, the generated ones too.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub(super) enum Shown {
        /// So many thousandths a second.
        Fixed(u32),
        /// Somewhat below the screen's refresh, so that one of variable refresh follows.
        Auto,
    }

    pub(super) fn asks(said: &str) -> Result<Option<Shown>, ()> {
        let said = said.trim();
        if said.is_empty() || said.eq_ignore_ascii_case("off") {
            return Ok(None);
        }
        if said.eq_ignore_ascii_case("auto") {
            return Ok(Some(Shown::Auto));
        }
        let rate: f64 = said.parse().map_err(|_| ())?;
        if (10.0..=1000.0).contains(&rate) { Ok(Some(Shown::Fixed((rate * 1000.0).round() as u32))) } else { Err(()) }
    }

    /// The engine's own frames a second, when each comes with `each` generated ones. (Whole ones, and never more than was asked for.)
    pub(super) fn own(asked: Shown, refresh: Option<Duration>, each: u32) -> Option<u32> {
        let shown = match asked {
            Shown::Fixed(thousandths) => f64::from(thousandths) / 1000.0,
            Shown::Auto => {
                let hz = 1.0 / refresh.filter(|r| !r.is_zero())?.as_secs_f64();
                hz - hz * hz / 3600.0
            }
        };
        Some((shown / f64::from(each + 1) + 1e-6).floor() as u32).filter(|&n| n > 0)
    }

    pub(super) fn shown() -> Option<u32> {
        static ASKED: OnceLock<Option<Shown>> = OnceLock::new();
        static REFRESH: Mutex<Option<(Instant, Option<Duration>)>> = Mutex::new(None);
        let asked = (*ASKED.get_or_init(|| {
            let said = std::env::var("LARP_FRAME_CAP").unwrap_or_default();
            asks(&said).unwrap_or_else(|()| {
                tracing::warn!("frame cap: LARP_FRAME_CAP={said:?} is not off, auto or a rate of 10 to 1000: there is none");
                None
            })
        }))?;
        let refresh = (asked == Shown::Auto).then(|| {
            if super::super::pace::opt2() {
                return crate::system::window::handle().and_then(super::super::vblanks::cap_refresh);
            }
            // (Windows is asked once a second: the window may be on another screen.)
            let mut known = REFRESH.lock().unwrap_or_else(PoisonError::into_inner);
            if known.is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(1)) {
                *known = Some((Instant::now(), crate::system::window::handle().and_then(super::super::refresh::refresh_of)));
            }
            known.and_then(|(_, refresh)| refresh)
        });
        own(asked, refresh.flatten(), each(super::super::generate::wanted().unwrap_or(0), map_fix(), || with_generated().is_some()))
    }

    /// How many generated pictures come with each of the engine's: none where nothing is generated although it is on. (On the map and in the menus 60
    /// pictures were 30 frames, and nothing between them.)
    pub(super) fn each(wanted: u32, fix: bool, generates: impl FnOnce() -> bool) -> u32 {
        if wanted > 0 && fix && !generates() { 0 } else { wanted }
    }

    /// `LARP_UNFOCUSED_FPS`: so many while another program's window is in front.
    pub(super) fn behind() -> Option<u32> {
        static ASKED: OnceLock<Option<u32>> = OnceLock::new();
        let asked = (*ASKED.get_or_init(|| std::env::var("LARP_UNFOCUSED_FPS").ok()?.trim().parse().ok().filter(|fps| (1..=1000).contains(fps))))?;
        (!in_front()).then_some(asked)
    }

    pub(super) fn in_front() -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
        let mut of = 0;
        // SAFETY: plain questions.
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut of)) };
        of == std::process::id()
    }
}

/// Whether this program's window is the one in front.
pub(crate) fn in_front() -> bool {
    caps::in_front()
}

/// All draws since the start, up to the frame that ended last.
pub(super) fn drawn() -> u64 {
    DRAWN.load(Relaxed)
}

/// The number of the frame the engine is at.
pub fn now() -> u64 {
    BEGUN.load(Relaxed)
}

/// The world has been drawn: the game is past its menus.
pub fn world_drawn() -> bool {
    IN_THE_WORLD.load(Relaxed)
}

/// Whether the most recently completed engine frame drew the active 3D world (not a pause menu or loading screen).
pub(super) fn in_world_now() -> bool {
    IN_WORLD_FRAME.load(Relaxed)
}

static WORLD_SINCE: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// ... and since when.
pub(super) fn world_for() -> Option<Duration> {
    WORLD_SINCE.get().map(Instant::elapsed)
}

/// A frame begins: its number.
pub(super) fn begins(_: Duration) -> u64 {
    BEGUN.fetch_add(1, Relaxed) + 1
}

/// All draws since the start.
static DRAWN: AtomicU64 = AtomicU64::new(0);

/// A frame is over; `draws`: all since the start.
pub(super) fn ends(draws: u64) {
    crate::mods::late_plugins::refresh();
    let of_it = draws.saturating_sub(DRAWN.swap(draws, Relaxed));
    let in_world = of_it >= WORLD;
    IN_WORLD_FRAME.store(in_world, Relaxed);
    if in_world {
        IN_THE_WORLD.store(true, Relaxed);
        WORLD_SINCE.get_or_init(|| {
            let now = Instant::now();
            loading("first world frame");
            #[cfg(windows)]
            if std::env::var("TEQUILA_FMP_V7_WORLD").as_deref() == Ok("loading") {
                // SAFETY: Windows serializes environment access. Signal only
                // our process. SixM resumes on its own script thread.
                unsafe { std::env::set_var("TEQUILA_FMP_V7_WORLD", "drawn") };
                tracing::info!("FasterMP V7: first world frame signalled to adapter");
            }
            super::objects::report_loading();
            now
        });
    }
    super::cardawake::frame(of_it);
}

/// Cumulative worker times. Sample without resetting any of the frame or renderer reports.
pub(crate) fn loading(phase: &str) {
    use super::slow::{On, sums};
    let times = sums();
    let ms = |on: On| times[on as usize] / 1_000_000;
    let (awake_sent, awake_busy) = super::cardawake::counted();
    // SAFETY: a question about this thread.
    let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    tracing::info!(thread, frame = now(), presented = so_far(), queue_ms = ms(On::Card), draw_wait_ms = ms(On::Programs),
        texture_wait_ms = ms(On::Textures), heap_ms = ms(On::Heaps), awake_sent, awake_busy, "loading: {phase}");
}

/// How many the window has shown.
pub(crate) fn so_far() -> u64 {
    SHOWN.all.load(Relaxed)
}

/// Sleeps until it has shown more than `shown`, for `time` at the most; how many then (none: no more than that).
pub(crate) fn next(shown: u64, time: Duration) -> Option<u64> {
    let until = Instant::now() + time;
    loop {
        let now = so_far();
        if now != shown {
            return Some(now);
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        // (In whole milliseconds, and none would be no wait at all.)
        let left = (left.as_micros().div_ceil(1000)).min(1000) as u32;
        // SAFETY: the word, and what it was, for as long as the call takes. (It comes back at once if that is not what is there any more.)
        let _ = unsafe { WaitOnAddress(SHOWN.all.as_ptr().cast(), (&raw const shown).cast(), 8, Some(left)) };
    }
}

/// What the window was given in the last second, and whether it was generated.
static GIVEN: Mutex<Given> = Mutex::new(Given(VecDeque::new()));

struct Given(VecDeque<(Instant, bool)>);

impl Given {
    fn one(&mut self, now: Instant, generated: bool) {
        self.0.push_back((now, generated));
        self.old(now);
    }

    fn old(&mut self, now: Instant) {
        while self.0.front().is_some_and(|&(at, _)| now.saturating_duration_since(at) >= Duration::from_secs(1)) {
            self.0.pop_front();
        }
    }

    fn rate(&mut self, now: Instant) -> Option<u32> {
        self.old(now);
        self.0.iter().any(|&(_, generated)| generated).then_some(self.0.len() as u32)
    }
}

/// How far apart the window was given its pictures since the log last said so, in microseconds.
static STEPS: Mutex<Steps> = Mutex::new(Steps::new());

struct Steps {
    last: Option<Instant>,
    all: Vec<u32>,
    /// The card has made the last one, as far as anybody knows.
    made: bool,
}

impl Steps {
    const MOST: usize = 1 << 13;

    const fn new() -> Steps {
        Steps { last: None, all: Vec::new(), made: true }
    }

    fn one(&mut self, now: Instant) {
        if let Some(last) = self.last.replace(now)
            && self.all.len() < Self::MOST
        {
            self.all.push(now.saturating_duration_since(last).as_micros().min(u128::from(u32::MAX)) as u32);
        }
    }

    /// The last one was handed over before the card had made it, and is there only now.
    fn made(&mut self, now: Instant) {
        if let Some(last) = self.last.filter(|&last| !self.made && now > last) {
            if let Some(step) = self.all.last_mut() {
                *step = step.saturating_add((now - last).as_micros() as u32);
            }
            self.last = Some(now);
        }
        self.made = true;
    }

    /// The steps so far, and from here on new ones. How uneven they are says how much one differs from the one before it.
    fn said(&mut self) -> Option<String> {
        let mut all = std::mem::take(&mut self.all);
        if all.len() < 8 {
            return None;
        }
        let uneven = all.windows(2).map(|w| f64::from(w[0].abs_diff(w[1]))).sum::<f64>() / (all.len() - 1) as f64 / 1000.0;
        all.sort_unstable();
        let of = |part: usize| ms(all[(all.len() * part / 100).min(all.len() - 1)]);
        Some(format!("a picture every {:.1} ms, 95 of 100 within {:.1}, 99 within {:.1}, the longest step {:.1}, one step to the next {uneven:.1} apart", of(50), of(95), of(99), of(100)))
    }
}

/// The window was given a picture: one of the engine's, or a generated one between two of them.
pub(super) fn given(generated: bool) {
    // (The panels count them as they come.)
    if generated { tequila_overlay::generated_frame() } else { tequila_overlay::frame(DRAWN.load(Relaxed)) }
    crate::journal::given(u32::from(!generated), u32::from(generated));
    let now = Instant::now();
    GIVEN.lock().unwrap_or_else(PoisonError::into_inner).one(now, generated);
    let mut steps = STEPS.lock().unwrap_or_else(PoisonError::into_inner);
    steps.one(now);
    steps.made = !generated;
}

/// The window was given one of the engine's and `count` generated ones before it, which whoever made them shows (Intel's library, NVIDIA's Streamline): when
/// each comes is nothing we know, and the log does not say how far apart they are.
pub(super) fn given_with(count: u32) {
    if count == 0 {
        return given(false);
    }
    (0..count).for_each(|_| tequila_overlay::generated_frame());
    crate::journal::given(1, count);
    tequila_overlay::frame(DRAWN.load(Relaxed));
    let now = Instant::now();
    let mut given = GIVEN.lock().unwrap_or_else(PoisonError::into_inner);
    (0..=count).for_each(|i| given.one(now, i < count));
    *STEPS.lock().unwrap_or_else(PoisonError::into_inner) = Steps::new();
}

/// The card has made the first of a frame's generated pictures, which the window got before it was made. (The others and the engine's own wait for it.)
pub(super) fn first_made(now: Instant) {
    STEPS.lock().unwrap_or_else(PoisonError::into_inner).made(now);
}

/// How many pictures it was given in the last second, the generated ones too (none: there were none of those).
pub fn with_generated() -> Option<u32> {
    GIVEN.lock().unwrap_or_else(PoisonError::into_inner).rate(Instant::now())
}

/// How long one takes lately (nought: nobody knows yet).
pub(crate) fn usual() -> Duration {
    SHOWN.usual()
}

/// How long the last presented frame took (zero before two frames have been shown).
pub(super) fn last() -> Duration {
    SHOWN.back().next().map_or(Duration::ZERO, |us| Duration::from_micros(u64::from(us)))
}

/// It shows another one.
pub(super) fn shown() {
    static RATE: Mutex<Option<Rate>> = Mutex::new(None);
    let (now, drawn) = (Instant::now(), DRAWN.load(Relaxed));
    let (past, slow, felt) = {
        let mut rate = RATE.lock().unwrap_or_else(PoisonError::into_inner);
        let rate = rate.get_or_insert_with(|| {
            loading("first present");
            Rate::from(now, Duration::ZERO, drawn)
        });
        let (took, usual) = (now.saturating_duration_since(rate.last), SHOWN.usual());
        SHOWN.one(took);
        crate::engine::guards::say_stops();
        if world_drawn() {
            super::sides::shown(took, usual);
            super::pressure::presented(took.as_micros().min(u128::from(u32::MAX)) as u32);
        }
        if world_drawn() {
            crate::engine::jobs::frame(took);
        }
        let felt = rate.slow.frame(so_far(), took, usual).filter(|_| world_drawn());
        let past = rate.one(now, drawn);
        let slow = if past.is_some() { rate.slow.told() } else { Vec::new() };
        (past, slow, felt)
    };
    if let Some(line) = felt {
        let memory = super::card::memory().map_or(String::new(), |memory| format!("; {}", super::card::memory_line(memory)));
        tracing::info!("{line}{memory}; the driver's own threads worked {:.1} ms a second lately", super::driver::lately());
    }
    if let Some(past) = past {
        let memory = super::card::memory();
        let all = with_generated().map_or(String::new(), |n| format!("; {n} fps with generated ones"));
        tracing::info!("{past}{all}{}", memory.map_or(String::new(), |memory| format!("; {}", super::card::memory_line(memory))));
        if let Some(steps) = STEPS.lock().unwrap_or_else(PoisonError::into_inner).said().filter(|_| !all.is_empty()) {
            tracing::info!("with the generated ones {steps}");
        }
        slow.iter().for_each(|long| tracing::info!("{long}"));
        times_out(past.frames as usize);
        let fps = f64::from(past.frames) / past.gone.as_secs_f64().max(1e-6);
        let draws_per_frame = past.draws as f64 / f64::from(past.frames.max(1));
        crate::engine::draw_distance::observe_rate(fps, draws_per_frame, most().unwrap_or(0));
        let mut times: Vec<_> = SHOWN.back().take(past.frames as usize).map(ms).collect();
        crate::session::figures(&mut times, past.gone, past.draws, memory);
    }
}

/// For tests of who goes along with the frames: one of the world is over and shown.
#[cfg(test)]
pub(crate) fn pretend() {
    ends(DRAWN.load(Relaxed) + 2 * WORLD);
    shown();
}

/// `LARP_FRAME_TIMES=<file>`: how long each frame took goes there, in microseconds and in their order, a line for the frames of some seconds, behind the
/// time of day in milliseconds. (For benchmarks, as in Tequila's `crates/larp-gpu/src/host.rs`.)
fn times_out(frames: usize) {
    use std::io::Write;
    static TO: std::sync::OnceLock<Option<Mutex<std::fs::File>>> = std::sync::OnceLock::new();
    let to = TO.get_or_init(|| {
        let path = std::env::var_os("LARP_FRAME_TIMES").filter(|p| !p.is_empty())?;
        let file = std::fs::OpenOptions::new().create(true).append(true).open(&path);
        file.inspect_err(|why| tracing::warn!("LARP_FRAME_TIMES: {} cannot be written: {why}", path.display())).ok().map(Mutex::new)
    });
    let Some(to) = to else { return };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |gone| gone.as_millis());
    let mut times: Vec<u32> = SHOWN.back().take(frames).collect();
    times.reverse();
    if !times.is_empty() {
        // (One write, so that a line is whole.)
        let _ = to.lock().unwrap_or_else(PoisonError::into_inner).write_all(times_line(now, &times).as_bytes());
    }
}

fn times_line(now: u128, times: &[u32]) -> String {
    let mut line = now.to_string();
    times.iter().for_each(|time| line.extend([" ", &time.to_string()]));
    line + "\n"
}

fn ms(microseconds: u32) -> f32 {
    microseconds as f32 / 1000.0
}

/// The frames the window has shown: how many, and how long the last of them took (microseconds), each in the place its number leaves over.
struct Shown {
    all: AtomicU64,
    took: [AtomicU32; 1 << 14],
}

static SHOWN: Shown = Shown { all: AtomicU64::new(0), took: [const { AtomicU32::new(0) }; 1 << 14] };

impl Shown {
    /// One more. (One thread shows them.)
    fn one(&self, took: Duration) {
        let n = self.all.load(Relaxed);
        self.took[n as usize % self.took.len()].store(took.as_micros().try_into().unwrap_or(u32::MAX), Relaxed);
        self.all.store(n + 1, Relaxed);
        // SAFETY: only the address counts.
        unsafe { WakeByAddressAll(self.all.as_ptr().cast()) };
    }

    /// The one in the middle of the last ninety, by how long they took: a few long ones do not change that.
    fn usual(&self) -> Duration {
        let mut last = [0; 90];
        let n = self.back().zip(&mut last).map(|(took, to)| *to = took).count();
        if n < last.len() / 3 {
            return Duration::ZERO;
        }
        Duration::from_micros(u64::from(*last[..n].select_nth_unstable(n / 2).1))
    }

    /// How long they took, from the last one back. (The first is left out: nobody knows how long it took. So is the one whose place the next gets.)
    fn back(&self) -> impl Iterator<Item = u32> {
        let all = self.all.load(Relaxed);
        (all.saturating_sub(self.took.len() as u64 - 1).max(1)..all).rev().map(|n| self.took[n as usize % self.took.len()].load(Relaxed))
    }

    fn last_minute(&self) -> Vec<f32> {
        let mut gone = 0;
        let within = |&t: &u32| {
            let within = gone < 60_000_000u64;
            gone += u64::from(t);
            within
        };
        let mut times: Vec<_> = self.back().take_while(within).map(ms).collect();
        times.reverse();
        times
    }
}

/// How long the frames of the last minute took, in milliseconds, the oldest first. (Of very many the last.)
pub fn last_minute() -> Vec<f32> {
    SHOWN.last_minute()
}

/// How fast frames come.
struct Rate {
    since: Instant,
    last: Instant,
    /// The draws there had been when it began.
    drawn: u64,
    frames: u32,
    longest: Duration,
    /// How long one took in the time before (nought: nobody knows), and how many have taken more than twice that since: what a player feels.
    usual: Duration,
    long: u32,
    slow: Slow,
}

/// Some seconds of frames.
struct Past {
    frames: u32,
    gone: Duration,
    longest: Duration,
    long: u32,
    draws: u64,
}

impl std::fmt::Display for Past {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (each, longest) = (self.gone.as_secs_f64() / f64::from(self.frames), self.longest.as_secs_f64());
        write!(f, "{:.1} fps, {:.1} ms a frame, the longest {:.1} ms", 1.0 / each, each * 1000.0, longest * 1000.0)?;
        if self.long > 0 { write!(f, ", {} long", self.long) } else { Ok(()) }
    }
}

impl Rate {
    fn from(now: Instant, usual: Duration, drawn: u64) -> Rate {
        Rate { since: now, last: now, drawn, frames: 0, longest: Duration::ZERO, usual, long: 0, slow: Slow::default() }
    }

    /// Another frame, with so many draws since the start; what the last seconds were like, if it is time to say so.
    fn one(&mut self, now: Instant, drawn: u64) -> Option<Past> {
        let took = now.saturating_duration_since(self.last);
        // (The one it begins with took no time that anybody knows of.)
        self.frames += u32::from(now != self.since);
        self.last = now;
        self.longest = self.longest.max(took);
        self.long += u32::from(!self.usual.is_zero() && took > 2 * self.usual);
        let gone = now.saturating_duration_since(self.since);
        if gone < SAID || self.frames == 0 {
            return None;
        }
        let past = Past { frames: self.frames, gone, longest: self.longest, long: self.long, draws: drawn.saturating_sub(self.drawn) };
        *self = Rate { slow: std::mem::take(&mut self.slow), ..Rate::from(now, gone / past.frames, drawn) };
        Some(past)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rate_is_said_every_few_seconds_with_the_longest_frame() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut rate = Rate::from(start, Duration::ZERO, 700);
        // (Each frame has five draws.)
        let mut drawn = 700;
        let mut one = |rate: &mut Rate, now| {
            drawn += 5;
            rate.one(now, drawn).map(|past| (past.to_string(), past.frames, past.draws))
        };
        assert_eq!(one(&mut rate, start), None);
        // Twenty a second, one of them late. (Nobody knows yet what is usual.)
        let said: Vec<_> = (1..=97).map(|i| i * 50).chain([4990, 5000, 5050]).filter_map(|ms| one(&mut rate, at(ms))).collect();
        assert_eq!(said, [("19.8 fps, 50.5 ms a frame, the longest 140.0 ms".to_owned(), 99, 500)]);
        // The next count begins where that one ended, and knows what is usual.
        assert_eq!((rate.since, rate.frames, rate.usual), (at(5000), 1, Duration::from_millis(5000) / 99));
        let said: Vec<_> = [5140, 5200, 5310].into_iter().chain((7..=100).map(|i| 5010 + i * 50)).filter_map(|ms| one(&mut rate, at(ms))).collect();
        assert_eq!(said, [("19.6 fps, 51.1 ms a frame, the longest 110.0 ms, 1 long".to_owned(), 98, 490)]);
        assert_eq!(one(&mut rate, at(17000)), Some(("0.1 fps, 6990.0 ms a frame, the longest 6990.0 ms, 1 long".to_owned(), 1, 5)));
    }

    #[test]
    fn a_line_of_frame_times_begins_with_the_time_of_day() {
        assert_eq!(times_line(1_766_000_000_123, &[16_667, 8_333]), "1766000000123 16667 8333\n");
    }

    #[test]
    fn generated_ones_are_counted_beside_the_engine_s() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut given = Given(VecDeque::new());
        (0..100).for_each(|i| given.one(at(i * 20), false));
        assert_eq!(given.rate(at(1980)), None, "none of them is generated");
        (0..200).for_each(|i| given.one(at(2000 + i * 10), i % 2 == 0));
        assert_eq!(given.rate(at(3990)), Some(100));
        assert_eq!(given.rate(at(9000)), None);
    }

    #[test]
    fn how_evenly_pictures_come_is_said_and_begins_anew() {
        let start = Instant::now();
        let mut steps = Steps::new();
        assert_eq!(steps.said(), None);
        // Steps of 10 and 20 ms in turn, and one of 100.
        let mut at = start;
        for i in 0..101u64 {
            at += Duration::from_millis(if i == 50 { 100 } else { 10 + 10 * (i % 2) });
            steps.one(at);
        }
        let said = steps.said().expect("a hundred steps");
        assert!(said.contains("within 20.0, 99 within") && said.contains("the longest step 100.0") && said.contains("to the next 11.4 apart"), "{said}");
        assert_eq!(steps.said(), None, "they were told");
        steps.one(at + Duration::from_millis(5));
        assert_eq!(steps.all, [5000], "the first step goes on from the last picture");
        // One that the card makes 8 ms after it was handed over counts from there; one that was made already, as it is.
        let last = steps.last.unwrap();
        steps.made(last + Duration::from_millis(8));
        assert_eq!(steps.all, [5000]);
        steps.made = false;
        steps.made(last + Duration::from_millis(8));
        steps.one(last + Duration::from_millis(18));
        assert_eq!(steps.all, [13_000, 10_000]);
    }

    #[test]
    fn the_last_minute_is_kept_frame_by_frame() {
        let shown = Shown { all: AtomicU64::new(0), took: [const { AtomicU32::new(0) }; 1 << 14] };
        let one = |ms| shown.one(Duration::from_millis(ms));
        assert!(shown.last_minute().is_empty());
        one(9000);
        assert!(shown.last_minute().is_empty(), "nobody knows how long the first took");
        [16, 17, 300].into_iter().for_each(one);
        assert_eq!(shown.last_minute(), [16.0, 17.0, 300.0]);
        // Seconds long each: no more of them than a minute has.
        (0..100).for_each(|_| one(7000));
        assert_eq!(shown.last_minute(), [7000.0; 9]);
        // Very fast ones: the last there is room for.
        (0..40_000).for_each(|i| one(1 + i / 39_999));
        let fast = shown.last_minute();
        assert_eq!((fast.len(), fast[0], fast[fast.len() - 1]), ((1 << 14) - 1, 1.0, 2.0));
    }

    #[test]
    fn what_is_usual_a_few_long_ones_do_not_change() {
        let shown = Shown { all: AtomicU64::new(0), took: [const { AtomicU32::new(0) }; 1 << 14] };
        let some = |n, ms| (0..n).for_each(|_| shown.one(Duration::from_millis(ms)));
        some(30, 16);
        assert_eq!(shown.usual(), Duration::ZERO, "too few");
        some(1, 16);
        assert_eq!(shown.usual(), Duration::from_millis(16));
        some(20, 300);
        some(60, 17);
        assert_eq!(shown.usual(), Duration::from_millis(17));
        // It follows when they get longer for good.
        some(44, 40);
        assert_eq!(shown.usual(), Duration::from_millis(17));
        some(2, 40);
        assert_eq!(shown.usual(), Duration::from_millis(40));
    }

    #[test]
    fn who_waits_for_the_next_wakes_when_it_is_shown_or_late() {
        let shown = so_far();
        let began = Instant::now();
        assert_eq!(next(shown, Duration::from_millis(30)), None);
        assert!(began.elapsed() >= Duration::from_millis(30));
        let waits = std::thread::spawn(move || next(shown, Duration::from_secs(20)));
        std::thread::sleep(Duration::from_millis(20));
        SHOWN.one(Duration::from_millis(16));
        assert_eq!(waits.join().unwrap(), Some(shown + 1));
        assert_eq!(next(shown, Duration::ZERO), Some(shown + 1));
    }

    #[test]
    fn the_old_limits_length_is_stale_for_some_frames_after_a_higher_one() {
        let us = Duration::from_micros;
        let changed = |before, to| Changed::to(to, before, None, 100);
        // As in players' logs: 30 to 40 and 20 to 30, each asked for once more; and from the engine's own 30.
        assert!(changed(30, 40).is_stale(us(33_333), 103) && changed(20, 30).is_stale(us(50_000), 103) && changed(0, 120).is_stale(us(33_333), 108));
        assert!(!changed(30, 40).is_stale(us(33_333), 109), "a film later on");
        // A film right after 60 became 120, or another length than before.
        assert!(!changed(60, 120).is_stale(us(33_333), 101) && !changed(30, 60).is_stale(us(50_000), 101));
        // What the engine asks for as ever, and a lower limit.
        assert!(!changed(30, 60).is_stale(us(16_667), 101) && !changed(30, 20).is_stale(us(33_333), 101));
        // 30, 40 and 60 one right after the other; and with time between them.
        assert!(Changed::to(60, 40, Some(changed(30, 40)), 104).is_stale(us(33_333), 110));
        assert!(!Changed::to(60, 40, Some(changed(30, 40)), 109).is_stale(us(33_333), 110));
    }

    #[test]
    fn a_cap_of_all_pictures_is_the_engines_where_none_is_generated() {
        use caps::{Shown::Fixed, each, own};
        let frames = |wanted, fix, generates| own(Fixed(60_000), None, each(wanted, fix, || generates));
        assert_eq!([frames(1, true, true), frames(1, true, false), frames(1, false, false)], [Some(30), Some(60), Some(30)]);
        assert_eq!(own(Fixed(60_000), None, each(0, true, || unreachable!())), Some(60));
    }

    #[test]
    fn the_world_is_a_frame_of_many_draws() {
        for draws in [300, 900, 1899] {
            ends(draws);
            assert!(!world_drawn());
        }
        ends(2899);
        ends(2900);
        assert!(world_drawn());
        limit(Some(75));
        assert_eq!(most(), Some(75));
        // (It was the engine's own 30 until now.)
        assert_eq!((stale(Duration::from_micros(33_333)), stale(Duration::from_micros(16_667))), (map_fix(), false));
        use caps::{Shown::*, asks, own};
        assert_eq!([asks(""), asks(" off "), asks("AUTO"), asks("117.5"), asks("5"), asks("NaN"), asks("fast")], [Ok(None), Ok(None), Ok(Some(Auto)), Ok(Some(Fixed(117_500))), Err(()), Err(()), Err(())]);
        assert_eq!([own(Fixed(120_000), None, 1), own(Fixed(117_500), None, 1), own(Fixed(60_000), None, 0)], [Some(60), Some(58), Some(60)]);
        // 144 Hz: 138.2 shown.
        let screen = Some(Duration::from_secs_f64(1.0 / 144.0));
        assert_eq!([own(Auto, screen, 0), own(Auto, screen, 1), own(Auto, None, 1)], [Some(138), Some(69), None]);
        limit(None);
        assert_eq!((most(), stale(Duration::from_micros(33_333))), (None, false));
    }
}
