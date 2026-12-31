//! The performance panel, in the output's top left corner
//! ([`super::show_in_corner`]): the title's frame rate and frame time over
//! the last second (with the rate frame generation presents at, while it
//! runs, in brackets after the title's) and a graph of the last frames'
//! times, the same pair
//! for the slowest hundredth and thousandth of the last minute's gameplay
//! frames and for its longest frame (loading screens, pauses and the warm-up
//! after them left out: [`StallFilter`]), how busy the card is and what a frame copies, how
//! busy the processors are (this process and the whole PC), the
//! process's and the card's memory (VRAM use, streaming target and DXGI
//! budget), what of the card's memory each of the layer's
//! pools holds (`crate::hostmem`), the host pipelines made and being
//! made, and a problem that holds the frames back (`super::advisor`; in the
//! simple panel only a memory problem). Toggled with F9 (`larp_hle`'s
//! gameinput), shown from the start with `LARP_PERF_OVERLAY=1`. The
//! settings menu, in the middle, shows beside it.
//!
//! Hidden, a present reads one atomic here. Shown, each of the title's
//! frames at the host's present notes its time ([`frame`]), and four times a
//! second a worker makes and draws the panel from the recorded times, the
//! frame line's figures ([`second`]), and the system's memory queries.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

#[cfg(test)]
#[path = "panel.rs"]
mod panel_tests;

/// The panel's size: off, mini (the thin [`super::minibar`]), simple (the small card), or full.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size {
    Off = 0,
    Mini = 1,
    Simple = 2,
    Full = 3,
}

impl Size {
    pub fn of(n: u32) -> Size {
        if super::minibar::wanted() && !super::legacy_menu_forced() {
            match n % 4 {
                1 => Size::Mini,
                2 => Size::Simple,
                3 => Size::Full,
                _ => Size::Off,
            }
        } else {
            match n % 3 {
                1 => Size::Simple,
                2 => Size::Full,
                _ => Size::Off,
            }
        }
    }
}

/// Presses of F9 so far (`Size::of(TOGGLES)` cycles Off -> Mini -> Simple -> Full -> Off);
/// [`UNREAD`] until the environment was read.
static TOGGLES: AtomicU32 = AtomicU32::new(UNREAD);
const UNREAD: u32 = u32::MAX;

/// [`TOGGLES`], read from the environment the first time.
fn toggles() -> u32 {
    let t = TOGGLES.load(Ordering::Acquire);
    if t != UNREAD {
        return t;
    }
    let _ = TOGGLES.compare_exchange(UNREAD, start(), Ordering::AcqRel, Ordering::Acquire);
    TOGGLES.load(Ordering::Acquire)
}

/// What the environment says of the start, as presses of F9.
fn start() -> u32 {
    let has_mini = super::minibar::wanted() && !super::legacy_menu_forced();
    match std::env::var("LARP_PERF_OVERLAY").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "" | "0" | "off" => 0,
        "mini" => 1,
        "small" | "simple" => if has_mini { 2 } else { 1 },
        _ => if has_mini { 3 } else { 2 },
    }
}

/// How large the panel is now.
pub fn size() -> Size {
    Size::of(toggles())
}

/// Shows the panel at `size`, or hides it, as so many presses of F9 would. (Without the strip the small card stands in for it.)
pub fn set_size(size: Size) {
    let size = if size == Size::Mini && !(0..4).any(|n| Size::of(n) == size) { Size::Simple } else { size };
    let now = toggles();
    if let Some(presses @ 1..) = (0..4).find(|&n| Size::of(now.wrapping_add(n)) == size) {
        press(presses);
    }
}

/// Back to the size the environment says the panel starts at. Before it was ever asked for that is what happens anyway.
pub fn reset_size() {
    if TOGGLES.load(Ordering::Acquire) != UNREAD {
        set_size(Size::of(start()));
    }
}

/// Whether what shows at `size` is the thin strip.
fn is_mini(size: Size) -> bool {
    size == Size::Mini && super::minibar::wanted() && !super::legacy_menu_forced()
}

/// Whether the panel shows (mini, simple or full).
pub(super) fn panel_open() -> bool {
    Size::of(toggles()) != Size::Off
}

/// Whether the panel as it shows now names `d`: problems, the simple one only
/// those of memory. The strip has no room for words: the advisor's own alert says them.
pub(super) fn names(d: &super::advisor::Diagnosis) -> bool {
    match Size::of(toggles()) {
        Size::Off | Size::Mini => false,
        Size::Simple => d.is_memory(),
        Size::Full => d.is_problem(),
    }
}

/// Cycles the performance overlay: Off -> mini bar -> small card -> Full -> Off.
pub fn toggle() {
    press(1);
}

fn press(times: u32) {
    toggles();
    // Under the sampler's lock, so that a panel being made as it is hidden
    // is not shown after.
    let mut held = sampler::lock();
    let next = TOGGLES.fetch_add(times, Ordering::AcqRel).wrapping_add(times);
    match Size::of(next) {
        Size::Off => {
            *held = None;
            sampler::clear();
            super::tequila_perf::clear_backdrop_cache();
            LATEST_RATE.store(0, Ordering::Relaxed);
            super::hide_corner();
        }
        Size::Mini | Size::Simple | Size::Full => {
            // Preserve collected frame history when switching Mini -> Simple -> Full
            // and force an immediate redraw on the next frame.
            if let Some(s) = held.as_mut() {
                s.switch_session(next);
            }
        }
    }
}

/// Swap chain presents so far, on either path (the title's frames, and
/// frame generation's own with them).
static PRESENTS: AtomicU64 = AtomicU64::new(0);

/// A swap chain present was made.
pub(crate) fn presented() {
    PRESENTS.fetch_add(1, Ordering::Relaxed);
}

/// Frames shown by a present beyond the one it was given: those Streamline's
/// frame generation adds to it.
pub(crate) fn presented_more(n: u64) {
    PRESENTS.fetch_add(n, Ordering::Relaxed);
}

/// The frame line's figures of its last second, as f32 bits (NaN before
/// the first): the card's busy share in percent, and the megabytes of title
/// memory a frame copied.
static BUSY: AtomicU32 = AtomicU32::new(u32::MAX);
static COPIED: AtomicU32 = AtomicU32::new(u32::MAX);
/// Latest smoothed `(fps, frame_ms)` published by the F9 sampler as packed f32
/// bits (`(fps << 32) | ms`), `0` while unknown or F9 hidden.
static LATEST_RATE: AtomicU64 = AtomicU64::new(0);

/// Latest smoothed `(fps, frame_ms)` from the F9 sampler when active.
pub(super) fn latest_rate() -> Option<(f32, f32)> {
    let bits = LATEST_RATE.load(Ordering::Relaxed);
    if bits == 0 {
        return None;
    }
    let fps = f32::from_bits((bits >> 32) as u32);
    let ms = f32::from_bits(bits as u32);
    (fps.is_finite() && ms.is_finite() && fps > 0.0).then_some((fps, ms))
}

/// The frame line's figures of the second just counted (`host`'s meter).
/// Starts the advisor's worker the first time.
pub(crate) fn second(busy_percent: f64, copied_mb: f64) {
    BUSY.store((busy_percent as f32).to_bits(), Ordering::Relaxed);
    COPIED.store((copied_mb as f32).to_bits(), Ordering::Relaxed);
    super::advisor::start();
}

/// The card's busy share of the last second, percent; `None` before the
/// first.
pub(super) fn gpu_busy() -> Option<f32> {
    Some(f32::from_bits(BUSY.load(Ordering::Relaxed))).filter(|b| !b.is_nan())
}

/// Thread IDs and kernel + user times from a Windows x64 SystemProcessInformation snapshot.
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
fn process_threads(mut buf: &[u8], me: u32) -> Vec<(u32, u64)> {
    const HEADER: usize = 0x100;
    const THREAD: usize = 0x50;
    while buf.len() >= HEADER {
        let next = u32::from_le_bytes(buf[..4].try_into().unwrap()) as usize;
        let end = if next == 0 { buf.len() } else { next };
        if !(HEADER..=buf.len()).contains(&end) {
            break;
        }
        // UniqueProcessId is at +0x50. +0x68 is the process key (#315).
        let pid = u64::from_le_bytes(buf[0x50..0x58].try_into().unwrap());
        if pid == u64::from(me) {
            let count = u32::from_le_bytes(buf[4..8].try_into().unwrap()) as usize;
            let mut out = Vec::with_capacity(count.min((end - HEADER) / THREAD));
            for thread in buf[HEADER..end].chunks_exact(THREAD).take(count) {
                let tid = u64::from_le_bytes(thread[0x30..0x38].try_into().unwrap()) as u32;
                if tid != 0 {
                    let kernel = i64::from_le_bytes(thread[..8].try_into().unwrap()).max(0) as u64;
                    let user = i64::from_le_bytes(thread[8..16].try_into().unwrap()).max(0) as u64;
                    out.push((tid, kernel + user));
                }
            }
            return out;
        }
        buf = &buf[end..];
    }
    Vec::new()
}

#[cfg(test)]
#[test]
fn thread_sample_matches_the_process_id_and_stays_within_its_record() {
    let mut buf = [0u8; 0x350];
    buf[..4].copy_from_slice(&0x100u32.to_le_bytes());
    buf[0x68..0x70].copy_from_slice(&42u64.to_le_bytes()); // Decoy process key.
    let process = &mut buf[0x100..];
    process[..4].copy_from_slice(&0x150u32.to_le_bytes());
    process[4..8].copy_from_slice(&2u32.to_le_bytes()); // Only one complete thread fits.
    process[0x50..0x58].copy_from_slice(&42u64.to_le_bytes());
    process[0x100..0x108].copy_from_slice(&7i64.to_le_bytes());
    process[0x108..0x110].copy_from_slice(&11i64.to_le_bytes());
    process[0x130..0x138].copy_from_slice(&17u64.to_le_bytes());
    process[0x180..0x188].copy_from_slice(&99u64.to_le_bytes()); // In the next process.
    assert_eq!(process_threads(&buf, 42), [(17, 18)]);
    assert!(process_threads(&buf, 43).is_empty());
}

type CpuPercentages = (f32, f32, Option<f32>);

/// The parts of `total`, the time of all the PC's logical processors, that this
/// process had and that were not idle, in percent. Time alone: processors that
/// run above or below their base clock meanwhile change nothing, so the figure
/// compares with an earlier one, another PC's and other programs'.
fn cpu_shares(process: u64, idle: u64, total: u64) -> Option<(f32, f32)> {
    let pct = |part: u64| (part as f64 * 100.0 / total as f64).clamp(0.0, 100.0) as f32;
    (total > 0).then(|| (pct(process), pct(total.saturating_sub(idle))))
}

#[cfg(test)]
#[test]
fn cpu_shares_are_busy_time_of_all_the_time_there_was() {
    assert_eq!(cpu_shares(200, 600, 1000), Some((20.0, 40.0)));
    assert_eq!(cpu_shares(1000, 0, 1000), Some((100.0, 100.0)));
    // Counted one after the other: a part can come out a little more than the whole.
    assert_eq!(cpu_shares(1001, 1001, 1000), Some((100.0, 0.0)));
    assert_eq!(cpu_shares(0, 0, 0), None);
}

/// CPU use over the last second or more: this process's and the whole PC's,
/// in percent of all the PC's logical processors, and the busiest thread of
/// this process, in percent of one processor (near 100% that thread is what
/// holds the frame rate back). `None` until two readings a second apart.
/// The thread percentage needs at least one thread common to both readings.
fn cpu_percent() -> Option<CpuPercentages> {
    use std::sync::Mutex;
    use std::time::Instant;

    /// One reading: when, this process's kernel + user time, and the PC's
    /// idle and kernel + user time (all in 100 ns units).
    #[derive(Clone, Copy)]
    struct Reading {
        at: Instant,
        process: u64,
        idle: u64,
        total: u64,
    }
    /// The last reading, the figures of the last full second, and each
    /// thread's kernel + user time at the last reading.
    static LAST: Mutex<(Option<Reading>, Option<CpuPercentages>, Vec<(u32, u64)>)> = Mutex::new((None, None, Vec::new()));

    /// Each thread of this process: its id and kernel + user time (100 ns units).
    /// Uses `NtQuerySystemInformation(SystemProcessInformation)` directly instead
    /// of `CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD)` so it avoids mapping and
    /// unmapping a kernel section (`ZwUnmapViewOfSection`) and ~100 OpenThread
    /// syscalls every second while the F9 overlay is open.
    #[cfg(all(windows, target_arch = "x86_64"))]
    fn threads() -> Vec<(u32, u64)> {
        use std::ffi::c_void;
        use windows_sys::Win32::System::Threading::GetCurrentProcessId;

        #[link(name = "ntdll", kind = "raw-dylib")]
        unsafe extern "system" {
            fn NtQuerySystemInformation(
                class: u32,
                info: *mut c_void,
                len: u32,
                ret_len: *mut u32,
            ) -> i32;
        }

        const SYSTEM_PROCESS_INFORMATION: u32 = 5;
        const STATUS_INFO_LENGTH_MISMATCH: i32 = -1073741820; // 0xC0000004
        static BUF: Mutex<Vec<u8>> = Mutex::new(Vec::new());
        let mut buf = BUF.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if buf.len() < 256 * 1024 {
            buf.resize(256 * 1024, 0);
        }
        let mut ret_len = 0u32;
        for _ in 0..4 {
            // SAFETY: querying SystemProcessInformation into a reusable buffer.
            let st = unsafe {
                NtQuerySystemInformation(
                    SYSTEM_PROCESS_INFORMATION,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut ret_len,
                )
            };
            if st >= 0 {
                // SAFETY: plain process ID query.
                let me = unsafe { GetCurrentProcessId() };
                return process_threads(&buf[..ret_len as usize], me);
            }
            if st == STATUS_INFO_LENGTH_MISMATCH {
                let next_len = (ret_len as usize).max(buf.len() * 2).min(32 * 1024 * 1024);
                buf.resize(next_len, 0);
            } else {
                break;
            }
        }
        Vec::new()
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    fn threads() -> Vec<(u32, u64)> {
        Vec::new()
    }

    #[cfg(windows)]
    fn read() -> Option<Reading> {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes, GetSystemTimes};
        let ticks = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        let (mut idle, mut sys_kernel, mut sys_user) = (zero, zero, zero);
        // SAFETY: plain queries filling the FILETIMEs given.
        let ok = unsafe {
            GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user) != 0
                && GetSystemTimes(&mut idle, &mut sys_kernel, &mut sys_user) != 0
        };
        // The PC's kernel time includes its idle time.
        ok.then(|| Reading {
            at: Instant::now(),
            process: ticks(kernel) + ticks(user),
            idle: ticks(idle),
            total: ticks(sys_kernel) + ticks(sys_user),
        })
    }
    #[cfg(not(windows))]
    fn read() -> Option<Reading> {
        None
    }

    let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = read()?;
    match last.0 {
        Some(before) if now.at.duration_since(before.at).as_secs_f32() >= 1.0 => {
            let total = now.total.saturating_sub(before.total);
            let wall = now.at.duration_since(before.at).as_secs_f64() * 1e7;
            let threads = threads();
            let idle = now.idle.saturating_sub(before.idle);
            let process = now.process.saturating_sub(before.process);
            if let Some((own, pc)) = cpu_shares(process, idle, total) {
                let busiest = threads
                    .iter()
                    .filter_map(|&(id, t)| last.2.iter().find(|p| p.0 == id).map(|p| t.saturating_sub(p.1)))
                    .max();
                let one_core = busiest.map(|t| (t as f64 * 100.0 / wall).clamp(0.0, 100.0) as f32);
                last.1 = Some((own, pc, one_core));
            }
            last.0 = Some(now);
            last.2 = threads;
        }
        Some(_) => {}
        None => {
            last.0 = Some(now);
            last.2 = threads();
        }
    }
    last.1
}

/// A frame this long is a loading or pause stall, not gameplay.
const STALL_MS: f32 = 500.0;
/// Fewer host draws than this in a frame: a loading screen or a menu.
const LOADING_DRAWS: u64 = 20;
/// Frames after a stall (shader and streaming warm-up) left out of the lows.
const WARMUP: std::time::Duration = std::time::Duration::from_secs(2);

/// Which frames count toward the 1% / 0.1% lows and the longest frame: a
/// loading screen or pause (a frame of [`STALL_MS`] or more, or one of fewer
/// than [`LOADING_DRAWS`] draws once the world has drawn) and the
/// [`WARMUP`] after it do not, so the lows show gameplay smoothness instead
/// of a minute poisoned by a load. After larp-more-better (GPL-3.0-or-later).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct StallFilter {
    warm_until: Option<std::time::Instant>,
    /// A frame drew the world: the draw count is a usable loading signal.
    seen_world: bool,
}

impl StallFilter {
    /// Whether a frame of `ms` (with `draws` host draws, `None` unknown)
    /// ending at `now` counts toward the lows.
    pub(super) fn keep(&mut self, now: std::time::Instant, ms: f32, draws: Option<u64>) -> bool {
        let loading = match draws {
            Some(n) if n >= LOADING_DRAWS => {
                self.seen_world = true;
                false
            }
            Some(_) => self.seen_world,
            None => false,
        };
        if ms >= STALL_MS || loading {
            self.warm_until = Some(now + WARMUP);
            return false;
        }
        self.warm_until.is_none_or(|until| now >= until)
    }
}

/// The frame generation row's value: the backend, the multiplier measured
/// from what was presented over the title's own rate, and the presented rate.
fn frame_gen_value(backend: &str, presented: f64, title: f64) -> Option<String> {
    // Real multipliers are 2x to 4x; the clamp keeps an odd window in the row.
    (title > 0.0 && presented > 0.0)
        .then(|| format!("{backend} {:.1}x  {presented:.0} fps", (presented / title).clamp(0.0, 9.9)))
}

pub(crate) use sampler::frame;
pub(super) use sampler::{drawn, off_present};

/// Frame times (ms) for the 1% low, 0.1% low, and longest frame. Uses
/// `select_nth_unstable_by` for the mean duration of the slowest fraction.
pub(super) fn frame_lows(times: impl ExactSizeIterator<Item = f32>) -> Option<[f32; 3]> {
    let count = times.len();
    if count < 100 {
        return None;
    }
    let mut samples: Vec<_> = times.collect();
    let one = count.div_ceil(100);
    let tenth = count.div_ceil(1000);
    let descending = |a: &f32, b: &f32| b.total_cmp(a);
    samples.select_nth_unstable_by(one - 1, descending);
    let tail = &mut samples[..one];
    tail.sort_unstable_by(descending);
    Some([
        tail.iter().sum::<f32>() / one as f32,
        tail[..tenth].iter().sum::<f32>() / tenth as f32,
        tail[0],
    ])
}

#[cfg(test)]
#[test]
fn frame_lows_match_the_sorted_tail_across_cutoffs_and_ties() {
    for n in [0usize, 99, 100, 101, 200, 999, 1000, 1001, 3600] {
        let mut times: Vec<_> = (0..n).map(|i| (i * 37 % 53 + 5) as f32).collect();
        let got = frame_lows(times.iter().copied());
        if n < 100 {
            assert_eq!(got, None);
            continue;
        }
        times.sort_by(|a, b| b.total_cmp(a));
        let mean = |k: usize| times[..k].iter().sum::<f32>() / k as f32;
        assert_eq!(got, Some([mean(n.div_ceil(100)), mean(n.div_ceil(1000)), times[0]]));
    }
}

mod sampler {
    use std::collections::VecDeque;
    use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
    use std::time::{Duration, Instant};

    use super::super::tequila_perf::{
        FrameWarpInfo, HudMode, LimiterInfo, PerfSnapshot, VramInfo, compute_jitter_ms,
    };
    use super::super::{
        Band, CornerOutput, Panel, Place as OverlayPlace, Prepared, Row, Span, Tone,
        legacy_menu_forced, mark_shown, minibar, prepare_corner, prepare_corner_tequila,
    };
    use crate::console::Console;
    use crate::hostmem::{self, NoPoolHint, Place, Pool};
    use super::{BUSY, COPIED, Ordering, PRESENTS, Size, StallFilter, TOGGLES, frame_gen_value, toggles};

    /// The panel's width in characters. The graph has a bar for each three
    /// pixels of it before scaling ([`GRAPH`] frames).
    const COLUMNS: u16 = 30;
    const GRAPH: usize = COLUMNS as usize * 4;
    /// How often the legacy monospace panel is made anew (4 Hz).
    const REFRESH_LEGACY: Duration = Duration::from_millis(250);
    /// How often the Tequila Glassmorphism HUD is painted anew (2 Hz: crisp
    /// readability + minimal 1–2 MB/s background VRAM copy bandwidth).
    const REFRESH_TEQUILA: Duration = Duration::from_millis(500);
    /// The frames the rate and the time are of: the last second's.
    const RATE_OVER_MS: f32 = 1000.0;
    /// The frames the lows and the longest frame are of: the last minute's.
    const LOWS_OVER_MS: f32 = 60_000.0;
    /// The samples of the presents' count the presented rate is over (~1 s).
    const PRESENT_SAMPLES_LEGACY: usize = 5;
    const PRESENT_SAMPLES_TEQUILA: usize = 3;

    #[inline]
    fn refresh_interval() -> Duration {
        if legacy_menu_forced() {
            REFRESH_LEGACY
        } else {
            REFRESH_TEQUILA
        }
    }

    #[inline]
    fn present_samples_cap() -> usize {
        if legacy_menu_forced() {
            PRESENT_SAMPLES_LEGACY
        } else {
            PRESENT_SAMPLES_TEQUILA
        }
    }

    /// What the panel is made from, kept while it shows.
    pub(super) struct Sampler {
        /// The [`TOGGLES`] it was started at: shown again, it starts anew.
        toggles: u32,
        last: Instant,
        /// The last frames' times, milliseconds, oldest first.
        times: VecDeque<f32>,
        /// The times of the last [`LOWS_OVER_MS`] of frames, oldest first,
        /// and their sum.
        minute: VecDeque<f32>,
        minute_ms: f32,
        refreshed: Option<Instant>,
        /// The presents' count at the last refreshes, oldest first.
        presents: VecDeque<(Instant, u64)>,
        /// The last minute's gameplay frames for the lows ([`StallFilter`]),
        /// oldest first, and their sum.
        lows: VecDeque<f32>,
        lows_ms: f32,
        stalls: StallFilter,
        /// The host's draws so far at the last frame.
        drawn: u64,
        /// The draws of the last presents, newest first.
        draws: [u64; 8],
    }

    impl Sampler {
        fn new(toggles: u32, now: Instant) -> Self {
            Self {
                toggles,
                last: now,
                times: VecDeque::with_capacity(GRAPH + 1),
                minute: VecDeque::new(),
                minute_ms: 0.0,
                refreshed: None,
                presents: VecDeque::with_capacity(PRESENT_SAMPLES_LEGACY + 1),
                lows: VecDeque::new(),
                lows_ms: 0.0,
                stalls: StallFilter::default(),
                drawn: crate::draw::drawn(),
                draws: [0; 8],
            }
        }

        /// Notes a frame of `ms` with `draws` host draws for the lows.
        fn note_low(&mut self, now: Instant, ms: f32, draws: Option<u64>) {
            if !self.stalls.keep(now, ms, draws) {
                return;
            }
            self.lows.push_back(ms);
            self.lows_ms += ms;
            while self.lows.len() > 1 && self.lows_ms - self.lows[0] >= LOWS_OVER_MS {
                self.lows_ms -= self.lows.pop_front().unwrap_or(0.0);
            }
        }

        pub(super) fn switch_session(&mut self, toggles: u32) {
            self.toggles = toggles;
            // Force refresh on the very next present without discarding samples.
            let refresh = refresh_interval();
            self.refreshed = Some(self.last.checked_sub(refresh).unwrap_or(self.last));
        }

        /// Copies into previously used buffers when the worker has returned them.
        fn copy_from(&mut self, from: &Self) {
            self.toggles = from.toggles;
            self.last = from.last;
            self.minute_ms = from.minute_ms;
            self.refreshed = from.refreshed;
            self.times.clone_from(&from.times);
            self.minute.clone_from(&from.minute);
            self.presents.clone_from(&from.presents);
            self.lows.clone_from(&from.lows);
            self.lows_ms = from.lows_ms;
            self.stalls = from.stalls;
            self.drawn = from.drawn;
            self.draws = from.draws;
        }
    }

    static SAMPLER: Mutex<Option<Sampler>> = Mutex::new(None);

    pub(super) fn lock() -> MutexGuard<'static, Option<Sampler>> {
        SAMPLER.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The latest work and last prepared upload for the current show of F9.
    /// Rasterization, memory queries, and D3D12 allocation all run outside
    /// this lock.
    #[derive(Default)]
    struct Work {
        session: u32,
        output: Option<CornerOutput>,
        pending: Option<Sampler>,
        spare: Option<Sampler>,
        drawn: Option<Prepared>,
        changed: bool,
    }

    static WORK: Mutex<Work> = Mutex::new(Work {
        session: 0,
        output: None,
        pending: None,
        spare: None,
        drawn: None,
        changed: false,
    });
    static WAKE: Condvar = Condvar::new();
    static WORKER: OnceLock<bool> = OnceLock::new();

    pub(in crate::overlay) fn off_present() -> bool {
        WORKER.get().copied().unwrap_or(false)
    }

    fn start_worker() -> bool {
        *WORKER.get_or_init(|| {
            match std::thread::Builder::new().name("larp-perf-overlay".into()).spawn(draw_panels) {
                Ok(_) => true,
                Err(error) => {
                    tracing::warn!(%error, "performance overlay: falling back to drawing on present");
                    false
                }
            }
        })
    }

    pub(in crate::overlay) fn drawn(output: CornerOutput) -> Option<Prepared> {
        let mut work = WORK.lock().unwrap_or_else(|e| e.into_inner());
        if Size::of(work.session) == Size::Off {
            return None;
        }
        if work.output == Some(output) {
            return work.drawn.clone();
        }
        let previous_output = work.output.replace(output);
        work.changed = true;
        WAKE.notify_one();
        if previous_output.is_some_and(|old| old.only_white_changed(output)) {
            return work.drawn.clone();
        }
        let previous = work.drawn.take();
        drop(work);
        drop(previous);
        None
    }

    pub(super) fn clear() {
        let previous = {
            let mut work = WORK.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *work)
        };
        drop(previous);
    }

    fn stage(sampler: &Sampler) {
        let mut work = WORK.lock().unwrap_or_else(|e| e.into_inner());
        let new_session = work.session != sampler.toggles;
        work.session = sampler.toggles;
        let mut figures = work.pending.take().or_else(|| work.spare.take())
            .unwrap_or_else(|| Sampler::new(sampler.toggles, sampler.last));
        figures.copy_from(sampler);
        work.pending = Some(figures);
        work.changed = true;
        WAKE.notify_one();
        drop(work);
        if new_session {
            mark_shown(OverlayPlace::Corner);
        }
    }

    fn draw_panels() {
        let mut legacy_panel: Option<(u32, Panel)> = None;
        let mut tequila_snap: Option<(u32, PerfSnapshot)> = None;
        // What the strip that is up says, and for which output.
        let mut strip: Option<(u32, CornerOutput, minibar::Key)> = None;
        loop {
            let (session, output, figures) = {
                let work = WORK.lock().unwrap_or_else(|e| e.into_inner());
                let mut work = WAKE.wait_while(work, |work| !work.changed).unwrap_or_else(|e| e.into_inner());
                work.changed = false;
                (work.session, work.output, work.pending.take())
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let use_legacy = legacy_menu_forced();
                if let Some(figures) = &figures {
                    if use_legacy {
                        legacy_panel = Some((session, figures.panel()));
                    } else {
                        tequila_snap = Some((session, figures.snapshot()));
                    }
                }
                let out = output?;
                if use_legacy {
                    let (made_for, panel) = legacy_panel.as_ref()?;
                    if *made_for != session {
                        return None;
                    }
                    prepare_corner(panel, out)
                } else {
                    let (made_for, snap) = tequila_snap.as_ref()?;
                    if *made_for != session {
                        return None;
                    }
                    let says = (snap.mode == HudMode::Mini).then(|| (session, out, minibar::key(snap)));
                    if says.is_some() && says == strip {
                        let up = WORK.lock().unwrap_or_else(|e| e.into_inner()).drawn.clone();
                        if up.is_some() {
                            return up;
                        }
                    }
                    strip = says;
                    prepare_corner_tequila(snap, out)
                }
            }));
            let ready = result.unwrap_or_else(|_| {
                tracing::warn!("performance overlay: drawing panicked");
                None
            });
            let previous = {
                let mut work = WORK.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(figures) = figures
                    && work.spare.is_none()
                {
                    work.spare = Some(figures);
                }
                // A larger panel can fail to fit at the same output size.
                // Clear the previous upload even when preparation returns None.
                if work.session == session && work.output == output {
                    std::mem::replace(&mut work.drawn, ready)
                } else {
                    ready
                }
            };
            drop(previous);
        }
    }

    /// One of the title's frames reached the host's present (on either
    /// path). Hidden, this is a counter add and one atomic read.
    pub(crate) fn frame() {
        super::super::advisor::frame();
        if Size::of(toggles()) == Size::Off {
            return;
        }
        let mut held = lock();
        let t = TOGGLES.load(Ordering::Acquire);
        if Size::of(t) == Size::Off {
            return;
        }
        let now = Instant::now();
        if held.as_ref().is_none_or(|s| s.toggles != t) {
            *held = Some(Sampler::new(t, now));
        }
        let s = held.as_mut().expect("made above");
        if s.refreshed.is_some() {
            let ms = now.duration_since(s.last).as_secs_f32() * 1000.0;
            s.times.push_back(ms);
            if s.times.len() > GRAPH {
                s.times.pop_front();
            }
            s.minute.push_back(ms);
            s.minute_ms += ms;
            while s.minute.len() > 1 && s.minute_ms - s.minute[0] >= LOWS_OVER_MS {
                s.minute_ms -= s.minute.pop_front().unwrap_or(0.0);
            }
            let drawn = crate::draw::drawn();
            // In the native version the draws are counted by another thread than the one that presents: a present may come before its frame's draws
            // are counted, and the next one sees both. Few draws over eight presents is a loading screen; none at a single one is not.
            s.draws.rotate_right(1);
            s.draws[0] = drawn.saturating_sub(s.drawn);
            let draws = s.draws.iter().copied().max();
            s.drawn = drawn;
            s.note_low(now, ms, draws);
        } else {
            s.drawn = crate::draw::drawn();
        }
        s.last = now;
        if s.refreshed.is_some_and(|at| now.duration_since(at) < refresh_interval()) {
            return;
        }
        s.refreshed = Some(now);
        s.presents.push_back((now, PRESENTS.load(Ordering::Relaxed)));
        while s.presents.len() > present_samples_cap() {
            s.presents.pop_front();
        }
        if start_worker() {
            stage(s);
        } else {
            super::super::show_in_corner(s.panel());
        }
    }

    fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
        Span {
            column,
            text: text.into(),
            tone,
        }
    }

    /// A span that ends at the panel's right edge.
    fn right(text: impl Into<String>, tone: Tone) -> Span {
        let text = text.into();
        span(COLUMNS.saturating_sub(text.chars().count() as u16), text, tone)
    }

    /// A row of a label at the left and its value at the right.
    fn line(label: &str, value: impl Into<String>, tone: Tone) -> Row {
        Row {
            band: Band::Plain,
            spans: vec![span(0, label, Tone::Dim), right(value, tone)],
        }
    }

    /// A frame time as the rate it makes and itself, in the columns every
    /// such row shares: "<rate> fps  <time> ms", the time with a decimal
    /// under 100 ms.
    fn rate_and_time(ms: f32) -> String {
        let time = if ms < 99.95 { format!("{ms:.1}") } else { format!("{ms:.0}") };
        format!("{:>3.0} fps {time:>6} ms", 1000.0 / ms.max(0.001))
    }

    fn gb(bytes: u64) -> f64 {
        bytes as f64 / f64::from(1u32 << 30)
    }

    fn vram_rows(used: u64, target: Option<u64>, budget: u64) -> [Row; 2] {
        let tone = if used > budget { Tone::Fixed } else { Tone::Value };
        let used = gb(used);
        let usage = match target.map(gb) {
            Some(target) => {
                let figure = |gb: f64| {
                    if gb < 100.0 { format!("{gb:.1}") } else { format!("{gb:.0}") }
                };
                let used = figure(used);
                let target = figure(target);
                // A value just below 100 GB can round to five characters ("100.0").
                let label = if used.len() + target.len() > 8 { "tgt" } else { "target" };
                format!("used {used}  {label} {target} GB")
            }
            None => format!("used {used:.1} GB"),
        };
        [line("VRAM", usage, tone), line("DXGI budget", format!("{:.1} GB", gb(budget)), Tone::Value)]
    }

    /// A size as the pools' rows give it: GB with a decimal from 1 GB on,
    /// else MB.
    fn size(bytes: u64) -> String {
        if bytes >= 1 << 30 { format!("{:.1} GB", gb(bytes)) } else { format!("{} MB", bytes >> 20) }
    }

    const NO_POOL_DETAIL: u64 = 512 << 20;

    // Same breakdown as the card memory summary, using this refresh's account and
    // PSO count so we don't acquire the allocator budget lock a second time.
    fn pool_hint(account: &hostmem::Account, used: u64, budget: u64, pipelines: u64) -> Option<NoPoolHint> {
        (used.saturating_sub(account.total(Place::Card)) >= NO_POOL_DETAIL)
            .then(|| hostmem::nopool_hint(account, used, budget, pipelines))
    }

    fn top_contributor(hint: &NoPoolHint) -> String {
        let tags = &hint.breakdown;
        let (name, bytes) = hostmem::NO_POOL_KINDS
            .iter()
            .map(|&k| (k.name(), tags.bytes[k as usize], tags.counts[k as usize]))
            .filter(|&(_, bytes, _)| bytes > 0)
            .max_by_key(|&(_, bytes, count)| (bytes, count))
            .map(|(name, bytes, _)| (name, bytes))
            .unwrap_or(("unattributed", hint.unattributed_bytes.max(0) as u64));
        if bytes < 1 << 20 {
            format!("{name} <1MB")
        } else if bytes < 1 << 30 {
            format!("{name} {}MB", bytes >> 20)
        } else {
            format!("{name} {:.1}GB", gb(bytes))
        }
    }

    fn counter(n: u64) -> String {
        if n > 99_999 { "99999+".into() } else { n.to_string() }
    }

    // What a memory problem's block says besides it, for a report. Keep the
    // advisor's own words and advice. Reclaim totals are historical, so they
    // never contribute to the live VRAM stack or displace a pool.
    fn memory_notes(info: &mut LimiterInfo, hint: Option<&NoPoolHint>, counts: [u64; 5]) {
        use std::fmt::Write;

        let [cycles, _, bytes, fallbacks, failures] = counts;
        if hint.is_none() && cycles == 0 {
            return;
        }
        info.headline.push_str("  ·  ");
        if let Some(hint) = hint {
            let tip = info.tip.get_or_insert_default();
            if !tip.is_empty() {
                tip.push_str("  ·  ");
            }
            let _ = write!(tip, "NoPool: {}", top_contributor(hint));
            // The pipelines tile always shows this count. Give recovery
            // priority in the headline once it has run.
            if cycles == 0 {
                let _ = write!(info.headline, "{} PSOs", hint.pipelines);
            }
        }
        if cycles > 0 {
            let _ = write!(info.headline, "WDDM {}x {}", counter(cycles), size(bytes));
            if failures > 0 {
                let _ = write!(info.headline, ", {} failed", counter(failures));
            } else if fallbacks > 0 {
                let _ = write!(info.headline, ", {} fallback", counter(fallbacks));
            } else {
                // Live sampling refreshes priorities without evicting. The
                // byte count covers the selected objects, not memory freed.
                info.headline.push_str(" processed");
            }
        }
    }

    fn reclaim_rows(rows: &mut Vec<Row>, [cycles, objects, bytes, fallbacks, failures]: [u64; 5]) {
        if cycles == 0 {
            return;
        }
        let pair = |a, b| format!("{} / {}", counter(a), counter(b));
        rows.push(line("WDDM updates", size(bytes), Tone::Value));
        rows.push(line("cycles / objs", pair(cycles, objects), Tone::Dim));
        if fallbacks > 0 || failures > 0 {
            rows.push(line("fallback/fail", pair(fallbacks, failures), Tone::Fixed));
        }
    }

    /// A pool's colour, harmonized with the VODKA launcher theme palette.
    fn colour(pool: Pool) -> [u8; 3] {
        match pool {
            Pool::Streamed => [0xf9, 0x73, 0x16],   // Ember orange
            Pool::Textures => [0xfb, 0xbf, 0x24],   // Warm amber
            Pool::Copies => [0x4a, 0xde, 0x80],     // Ready green
            Pool::FedHeap => [0x38, 0xbd, 0xf8],    // Crisp sky
            Pool::Geometry => [0xc0, 0x84, 0xfc],   // Soft violet
            Pool::RayTracing => [0xf8, 0x71, 0x71], // Coral red
            Pool::Bind => [0x2d, 0xd4, 0xbf],       // Teal
            Pool::FrameGen => [0xf4, 0x72, 0xb6],   // Rose
            Pool::Sharpen => [0x86, 0xef, 0xac],    // Mint
            Pool::RayReconstruction => [0x81, 0x8c, 0xf8], // Periwinkle
            Pool::Upload => [0xa3, 0xe6, 0x35],     // Lime
            Pool::ReadBack => [0xd6, 0xb2, 0x8a],   // Sand
            Pool::Diagnostics => [0xa8, 0x9f, 0x96],// Warm stone
            Pool::AliasPool => [0xfd, 0xe0, 0x47],  // Bright gold
        }
    }

    /// A pool with less than this on the card has no row of its own.
    const ROW_LEAST: u64 = 64 << 20;

    /// The card's memory by the layer's pools, under the `VRAM` row: a bar
    /// of the pools and the free space of the layer's heaps stacked,
    /// largest first, and the memory no pool names after them, on a scale
    /// whose whole width is the larger of `budget` and `used` (or of what
    /// the pools hold), with a mark at the budget; then, largest first, a
    /// row for each of these of [`ROW_LEAST`] or more, its name in its
    /// colour and its size, with a bar of its share of the same scale
    /// under it; the smaller ones, whatever they are, in one row.
    fn memory(rows: &mut Vec<Row>, budget: u64, used: u64, pipelines: u64) {
        let free = super::super::free_rgb();
        let other = super::super::other_rgb();
        let unnamed_c = super::super::unnamed_rgb();
        let a = crate::hostmem::now();
        let mut parts: Vec<(&str, u64, [u8; 3])> =
            a.largest(Place::Card).into_iter().map(|(p, bytes)| (p.name(), bytes, colour(p))).collect();
        if a.free[Place::Card as usize] > 0 {
            parts.push(("heaps' free space", a.free[Place::Card as usize], free));
        }
        parts.sort_by_key(|&(_, bytes, _)| std::cmp::Reverse(bytes));
        let named = a.total(Place::Card);
        let unnamed = used.saturating_sub(named);
        let scale = budget.max(used).max(named).max(1);
        let share = |bytes: u64| (u128::from(bytes) * u128::from(u16::MAX) / u128::from(scale)) as u16;
        let meter = |parts: Vec<(u16, [u8; 3])>, mark: Option<u16>, thick: u8| Row {
            band: Band::Meter { parts, mark, thick },
            spans: Vec::new(),
        };
        let stacked = parts.iter().map(|&(_, bytes, c)| (share(bytes), c)).chain([(share(unnamed), unnamed_c)]).collect();
        rows.push(meter(stacked, Some(share(budget)), 4));
        if unnamed > 0 {
            let at = parts.iter().position(|p| p.1 < unnamed).unwrap_or(parts.len());
            parts.insert(at, ("named by no pool", unnamed, unnamed_c));
        }
        let small: u64 = parts.iter().filter(|p| p.1 < ROW_LEAST).map(|p| p.1).sum();
        parts.retain(|p| p.1 >= ROW_LEAST);
        if small > 0 {
            parts.push(("the smaller ones", small, other));
        }
        for (name, bytes, c) in parts {
            // The remainder's name in the panel's dim tone: its colour is
            // dimmer, as its bar's place is.
            let tone = if c == unnamed_c { Tone::Dim } else { Tone::Rgb(c) };
            let spans = vec![span(0, name, tone), right(size(bytes), Tone::Text)];
            rows.push(Row { band: Band::Plain, spans });
            rows.push(meter(vec![(share(bytes), c)], None, 2));
        }
        if let Some(hint) = pool_hint(&a, used, budget, pipelines) {
            rows.push(line("NoPool", top_contributor(&hint), Tone::Value));
        }
    }

    impl Sampler {
        fn panel(&self) -> Panel {
            // The title's frames: the last second's rate, large, and its
            // frame time; after the rate, in brackets, what the swap chain
            // was given while frame generation runs.
            let each = crate::dlssfg::generated_each();
            let xess = crate::xefg::status().map(|(_, shown_each)| shown_each);
            let backend = if xess.is_some() {
                "XeSS"
            } else {
                crate::dlssfg::running().map_or("FG", crate::dlssfg::Generator::name)
            };
            let shown = match (self.presents.front(), self.presents.back()) {
                (Some(&(t0, c0)), Some(&(t1, c1))) if (each > 0 || xess.is_some()) && t1 > t0 => {
                    let rate = (c1 - c0) as f64 / t1.duration_since(t0).as_secs_f64();
                    Some(match xess {
                        Some(shown_each) => rate * f64::from(shown_each),
                        None => rate,
                    })
                }
                _ => None,
            };
            let (mut n, mut sum) = (0u32, 0.0f32);
            // At high frame rates the graph covers less than one second.
            for &ms in self.minute.iter().rev() {
                if sum >= RATE_OVER_MS {
                    break;
                }
                (n, sum) = (n + 1, sum + ms);
            }
            let longest = self.times.iter().copied().fold(0.0f32, f32::max);
            let title_rate = if n > 0 { f64::from(n) * 1000.0 / f64::from(sum) } else { 0.0 };
            if n > 0 && sum > 0.0 {
                let fps = (n as f32 * 1000.0 / sum).to_bits();
                let ms = (sum / n as f32).to_bits();
                super::LATEST_RATE.store((u64::from(fps) << 32) | u64::from(ms), Ordering::Relaxed);
            }
            let mut head = Vec::new();
            if n > 0 {
                let rate = format!("{:.0}", n as f32 * 1000.0 / sum);
                let mut after = rate.chars().count() as u16 * 2 + 1;
                head.push(span(0, rate, Tone::Heading));
                if let Some(shown) = shown {
                    let shown = format!("({shown:.0})");
                    let width = shown.chars().count() as u16;
                    head.push(span(after, shown, Tone::Rgb(super::super::ok_rgb())));
                    after += width + 1;
                }
                head.push(span(after, "fps", Tone::Dim));
                head.push(right(format!("{:.1} ms", sum / n as f32), Tone::Value));
            } else {
                head.push(span(0, "-", Tone::Dim));
                head.push(span(3, "fps", Tone::Dim));
            }
            let mut rows = vec![Row { band: Band::Head, spans: head }];
            if let Some([rw, rh, ow, oh]) = crate::dlss::dispatch_sizes() {
                rows.push(line("Render", format!("{rw}x{rh} > {ow}x{oh}"), Tone::Value));
            }
            let limiter = super::super::advisor::panel_diagnosis();
            if matches!(Size::of(self.toggles), Size::Mini | Size::Simple) {
                if let Some([one, _, _]) = super::frame_lows(self.lows.iter().copied()) {
                    rows.push(line("1% low", rate_and_time(one), Tone::Value));
                } else {
                    rows.push(line("1% low", "-", Tone::Dim));
                }
                // The simple panel stays small: only a memory problem.
                if let Some(d) = limiter.filter(|d| d.is_memory()) {
                    limiter_rows(&mut rows, &d);
                }
                return Panel { columns: COLUMNS, rows, tabs: Vec::new(), active_tab: 0 };
            }
            // The frames' times, a bar each, the top of the graph the
            // longest (at least 33.3 ms, a frame at 30 fps); one more than
            // half again as long as the median is a hitch.
            let mut sorted: Vec<f32> = self.times.iter().copied().collect();
            sorted.sort_by(f32::total_cmp);
            let median = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
            let top = longest.max(1000.0 / 30.0);
            let bars = self
                .times
                .iter()
                .map(|&ms| {
                    let tone = if ms > 1.5 * median { Tone::Fixed } else { Tone::Value };
                    ((ms / top * 255.0).clamp(0.0, 255.0) as u8, tone)
                })
                .collect();
            rows.push(Row {
                band: Band::Bars(bars),
                spans: Vec::new(),
            });
            // The last minute's frames: the slowest hundredth and the
            // slowest thousandth of them, each as the mean of those
            // frames' times (at least one frame), and the longest.
            if let Some([one, tenth, longest]) = super::frame_lows(self.lows.iter().copied()) {
                rows.push(line("1% low", rate_and_time(one), Tone::Value));
                rows.push(line("0.1% low", rate_and_time(tenth), Tone::Value));
                rows.push(line("longest", rate_and_time(longest), Tone::Dim));
            } else {
                for label in ["1% low", "0.1% low", "longest"] {
                    rows.push(line(label, "-", Tone::Dim));
                }
            }
            // Frame generation: what presents it, the multiplier it reaches
            // (presented over the title's rate, as measured) and the rate shown.
            if let Some(value) = shown.and_then(|shown| frame_gen_value(backend, shown, title_rate)) {
                rows.push(line("frame gen", value, Tone::Rgb(super::super::ok_rgb())));
            }
            if let Some(d) = limiter.filter(|d| d.is_problem()) {
                limiter_rows(&mut rows, &d);
            }
            // The card's last second, from the frame line.
            let [busy, copied] = [&BUSY, &COPIED].map(|v| f32::from_bits(v.load(Ordering::Relaxed)));
            if !busy.is_nan() {
                rows.push(line("GPU", format!("{busy:.0}%  {copied:.0} MB/frame"), Tone::Value));
            }
            // The processors: this process's share of all of them, and the
            // whole PC's (near 100% the PC is the limit, not the card).
            if let Some((own, pc, busiest)) = super::cpu_percent() {
                let tone = if pc >= 90.0 { Tone::Fixed } else { Tone::Value };
                rows.push(line("CPU", format!("{own:.0}%  PC {pc:.0}%"), tone));
                if let Some(busiest) = busiest {
                    let tone = if busiest >= 90.0 { Tone::Fixed } else { Tone::Value };
                    rows.push(line("busiest thread", format!("{busiest:.0}%"), tone));
                } else {
                    rows.push(line("busiest thread", "-", Tone::Dim));
                }
            }
            // Memory: the process's private memory in the PC's physical
            // memory (`crate::host::private_resident`); the card's own memory in
            // use, the target the layer aims to stay under
            // (`crate::cardmem`) and the budget, then that memory by the
            // layer's pools ([`memory`]); and the PC's memory shared with
            // the card once it is used.
            rows.push(line("RAM", format!("{:.1} GB", gb(crate::host::private_resident())), Tone::Value));
            let [_, _, making, waiting] = crate::pipeline::host_counts();
            let ready = crate::pipeline::live_host_count();
            if let Some(g) = crate::host::host().and_then(|h| h.video_memory_groups()) {
                let target = crate::cardmem::figures().map(|f| f.target());
                rows.extend(vram_rows(g[0][1], target, g[0][0]));
                memory(&mut rows, g[0][0], g[0][1], ready);
                if g[1][1] >= 1 << 29 {
                    let tone = if g[1][1] > g[1][0] { Tone::Fixed } else { Tone::Value };
                    rows.push(line("shared", format!("{:.1} / {:.1} GB", gb(g[1][1]), gb(g[1][0])), tone));
                }
            }
            reclaim_rows(&mut rows, crate::residency::reclaim_counts());
            // Reflex 2 Frame Warp metrics (only shown in the expanded panel when enabled).
            if let Some(fw) = crate::framewarp::overlay_stats() {
                for (label, value, tone) in framewarp_rows(fw) {
                    rows.push(line(label, value, tone));
                }
            }
            // Host pipelines retained for use; and, while any is being
            // made, those being made now and those queued behind them (the
            // queue's count holds both).
            rows.push(line("pipelines (PSOs)", ready.to_string(), Tone::Value));
            if waiting > 0 {
                rows.push(line("compiling", format!("{making} now, {} queued", waiting.saturating_sub(making)), Tone::Fixed));
            }
            Panel { columns: COLUMNS, rows, tabs: Vec::new(), active_tab: 0 }
        }

        /// Builds a structured Tequila F9 [`PerfSnapshot`] off-present on the
        /// `larp-perf-overlay` background worker thread using only lock-free
        /// atomics and OS telemetry queries.
        fn snapshot(&self) -> PerfSnapshot {
            let mode = match Size::of(self.toggles) {
                Size::Full => HudMode::Full,
                size if super::is_mini(size) => HudMode::Mini,
                _ => HudMode::Simple,
            };

            // Headline 1-second rolling FPS & frame time.
            let (mut n, mut sum) = (0u32, 0.0f32);
            for &ms in self.minute.iter().rev() {
                if sum >= RATE_OVER_MS {
                    break;
                }
                (n, sum) = (n + 1, sum + ms);
            }
            let (fps, frame_ms) = if n > 0 && sum > 0.0 {
                let f = n as f32 * 1000.0 / sum;
                let ms = sum / n as f32;
                super::LATEST_RATE.store((u64::from(f.to_bits()) << 32) | u64::from(ms.to_bits()), Ordering::Relaxed);
                (Some(f), Some(ms))
            } else {
                (None, None)
            };

            // Frame generation presented FPS & measured multiplier.
            let each = crate::dlssfg::generated_each();
            let xess = crate::xefg::status().map(|(_, shown_each)| shown_each);
            let fg_active = each > 0 || xess.is_some();
            let fg_backend = fg_active.then(|| {
                if xess.is_some() {
                    "XeSS".to_owned()
                } else {
                    crate::dlssfg::running().map_or("FG", crate::dlssfg::Generator::name).to_owned()
                }
            });
            let fg_shown_fps = match (self.presents.front(), self.presents.back()) {
                (Some(&(t0, c0)), Some(&(t1, c1))) if fg_active && t1 > t0 => {
                    let rate = (c1 - c0) as f64 / t1.duration_since(t0).as_secs_f64();
                    let shown = match xess {
                        Some(shown_each) => rate * f64::from(shown_each),
                        None => rate,
                    };
                    (shown.is_finite() && shown > 0.0).then_some(shown as f32)
                }
                _ => None,
            };
            let fg_multiplier = match (fg_shown_fps, fps) {
                (Some(shown), Some(base)) if base > 0.0 => Some((shown / base).clamp(1.0, 9.9)),
                _ if xess.is_some_and(|m| m > 1) => xess.map(|m| m as f32),
                _ if each > 0 => Some((each + 1) as f32),
                _ => None,
            };

            let frame_times_ms: Vec<f32> = self.times.iter().copied().collect();
            let jitter_ms = compute_jitter_ms(&frame_times_ms);
            let (low_1pct_ms, low_01pct_ms, longest_ms) = match super::frame_lows(self.lows.iter().copied()) {
                Some([one, tenth, max]) => (Some(one), Some(tenth), Some(max)),
                None => (None, None, None),
            };

            // Resolution, upscaler, RT/RR/NR/HDR/Reflex config metadata.
            let (render_size, output_size) = match crate::dlss::dispatch_sizes() {
                Some([rw, rh, ow, oh]) => (Some((rw, rh)), Some((ow, oh))),
                None => (None, crate::dlss::output_size()),
            };
            let upscaler_id = crate::dlss::upscaler();
            let (upscaler, upscaler_preset) = match upscaler_id {
                crate::dlss::DLSS => (Some("DLSS".to_owned()), crate::dlss::active_preset()),
                crate::dlss::FSR => (
                    Some(crate::fsr::version().map_or_else(|| "FSR".to_owned(), |v| format!("FSR {v}"))),
                    None,
                ),
                crate::dlss::XESS => (
                    Some(crate::xess::version().map_or_else(|| "XeSS".to_owned(), |v| format!("XeSS {v}"))),
                    None,
                ),
                _ => (None, None),
            };
            let adv_sample = super::super::advisor::latest_sample();
            let ray_reconstruction = adv_sample.is_some_and(|s| s.ray_reconstruction)
                || (upscaler_id == crate::dlss::DLSS && crate::rr::ready());
            let neural_rendering = adv_sample.is_some_and(|s| s.neural_rendering)
                || crate::dlss::nr::epoch() != 0;
            let account = crate::hostmem::now();
            let rt_active = account.pools[Pool::RayTracing as usize][Place::Card as usize] > 0;
            let hdr_active = crate::hdr::hdr_active();
            let reflex_label = if crate::xefg::reserves_latency() {
                Some("XeLL".to_owned())
            } else if crate::reflex::presenting_frame() != 0
                || (crate::streamline::active() && each > 0)
            {
                Some("Reflex".to_owned())
            } else {
                None
            };
            let console_profile = match crate::console::current() {
                Console::SeriesX => "XSX",
                Console::SeriesS => "XSS",
            };

            let mut limiter = super::super::advisor::panel_diagnosis().and_then(|d| LimiterInfo::from_diagnosis(&d));

            // GPU busy & copy bus MB/frame.
            let [busy, copied] = [&BUSY, &COPIED].map(|v| f32::from_bits(v.load(Ordering::Relaxed)));
            let gpu_busy_pct = busy.is_finite().then_some(busy);
            let gpu_copied_mb = copied.is_finite().then_some(copied);

            // CPU game / whole PC / single busiest thread %.
            let (cpu_game_pct, cpu_pc_pct, cpu_busiest_pct) = match super::cpu_percent() {
                Some((own, pc, busiest)) => (Some(own), Some(pc), busiest),
                None => (None, None, None),
            };

            // RAM & VRAM.
            let (ram_used_gb, ram_free_gb) = if mode != HudMode::Simple {
                (
                    Some(gb(crate::host::private_resident()) as f32),
                    crate::host::available_physical_ram().map(|b| gb(b) as f32),
                )
            } else {
                (None, None)
            };
            let vram = crate::host::host()
                .and_then(|h| h.video_memory_groups())
                .map(|g| {
                    let target = crate::cardmem::figures().map(|f| f.target());
                    let pools = if mode == HudMode::Full {
                        account.largest(Place::Card)
                    } else {
                        Vec::new()
                    };
                    VramInfo::from_live(
                        g[0][1],
                        target,
                        g[0][0],
                        g[1][1],
                        g[1][0],
                        pools,
                        account.free[Place::Card as usize],
                        account.total(Place::Card),
                    )
                });

            let [_, _, making, waiting] = crate::pipeline::host_counts();
            let ready = crate::pipeline::live_host_count();
            if mode == HudMode::Full
                && let Some(info) = limiter.as_mut().filter(|l| l.is_memory)
            {
                let hint = vram.as_ref().and_then(|v| pool_hint(&account, v.used_bytes, v.budget_bytes, ready));
                memory_notes(info, hint.as_ref(), crate::residency::reclaim_counts());
            }
            let framewarp = (mode == HudMode::Full)
                .then(|| crate::framewarp::overlay_stats().map(FrameWarpInfo::from_stats))
                .flatten();

            PerfSnapshot {
                mode,
                fps,
                frame_ms,
                jitter_ms,
                fg_shown_fps,
                fg_backend,
                fg_multiplier,
                frame_times_ms,
                low_1pct_ms,
                low_01pct_ms,
                longest_ms,
                render_size,
                output_size,
                upscaler,
                upscaler_preset,
                ray_reconstruction,
                neural_rendering,
                rt_active,
                hdr_active,
                reflex_label,
                console_profile,
                build_version: env!("CARGO_PKG_VERSION"),
                limiter,
                gpu_busy_pct,
                gpu_copied_mb,
                gpu_clock_mhz: None,
                gpu_power_w: None,
                gpu_temp_c: None,
                cpu_game_pct,
                cpu_pc_pct,
                cpu_busiest_pct,
                ram_used_gb,
                ram_free_gb,
                vram,
                pipelines_total: ready,
                pipelines_making: making,
                pipelines_queued: waiting.saturating_sub(making),
                framewarp,
            }
        }
    }

    /// What limits the frame rate (`super::super::advisor`): the figure,
    /// and under it what helps.
    fn limiter_rows(rows: &mut Vec<Row>, d: &super::super::advisor::Diagnosis) {
        rows.push(line("Limiter", d.short(), d.tone()));
        if let Some(tip) = d.tip() {
            rows.push(Row { band: Band::Plain, spans: vec![right(tip, Tone::Dim)] });
        }
    }

    /// Formats 1–3 compact Reflex 2 Frame Warp rows guaranteed to fit in [`COLUMNS`] (30).
    /// A blocked or failed warp says why; only a mouse being learned says calibrating.
    fn framewarp_rows(fw: crate::framewarp::OverlayStats) -> Vec<(&'static str, String, Tone)> {
        use crate::framewarp::WarpState;
        let mut out = Vec::with_capacity(3);
        let blocked = match fw.state {
            WarpState::MissingDll => Some(("no latewarp DLL", Tone::Fixed)),
            WarpState::NgxFailed => Some(("NGX failed", Tone::Fixed)),
            WarpState::BlockedByFg if !fw.with_fg => Some(("off with FG (env)", Tone::Dim)),
            WarpState::BlockedByFg => Some(("FG unsupported", Tone::Fixed)),
            WarpState::FieldRefused => Some(("field refused", Tone::Fixed)),
            WarpState::Stretched => Some(("off: stretched", Tone::Dim)),
            WarpState::CalibratingMouse => Some(("calibrating mouse", Tone::Dim)),
            WarpState::Ready | WarpState::Active => None,
        };
        if let Some((text, tone)) = blocked {
            out.push(("frame warp", text.into(), tone));
            return out;
        }
        if fw.state == WarpState::Ready {
            out.push(("frame warp", "Reflex 2 ready".into(), Tone::Dim));
            return out;
        }
        out.push(("frame warp", "Reflex 2".into(), Tone::Rgb(super::super::ok_rgb())));
        out.push(("input age", format!("{:.1} ms", fw.age_ms), Tone::Value));
        let gpu_ms = fw.gpu_us as f64 / 1000.0;
        out.push(("warp gpu", format!("{gpu_ms:.2} ms  {:.1} deg", fw.warp_deg), Tone::Value));
        out
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::framewarp::{OverlayStats, WarpState};

        /// The advisor's block for a card past its budget.
        fn vram_full() -> LimiterInfo {
            use crate::overlay::advisor::{Diagnosis, Usage, VramFix};
            let usage = Usage { used: 12 << 30, budget: 11 << 30 };
            LimiterInfo::from_diagnosis(&Diagnosis::VramFull { usage, fix: VramFix::RayReconstruction }).unwrap()
        }

        #[test]
        fn full_memory_notes_start_at_512_mib_and_preserve_advice() {
            use crate::hostmem::NoPoolKind;

            let account = hostmem::now();
            let threshold = account.total(Place::Card) + NO_POOL_DETAIL;
            assert!(pool_hint(&account, threshold - 1, 12 << 30, 42).is_none());
            let mut hint = pool_hint(&account, threshold, 12 << 30, 42).unwrap();
            hint.breakdown = Default::default();
            hint.unattributed_bytes = hint.no_pool_bytes;
            assert_eq!(top_contributor(&hint), "unattributed 512MB");
            hint.breakdown.bytes[NoPoolKind::SwapChain as usize] = 96 << 20;
            hint.breakdown.bytes[NoPoolKind::DescriptorHeaps as usize] = 128 << 20;
            let said = vram_full();
            let mut info = said.clone();
            memory_notes(&mut info, None, [0; 5]);
            assert_eq!(info, said);
            memory_notes(&mut info, Some(&hint), [0; 5]);
            assert_eq!(info.headline, "VRAM 12.0/11.0 GB  ·  42 PSOs");
            assert_eq!(info.tip.unwrap(), format!("{}  ·  NoPool: descriptor heaps 128MB", said.tip.unwrap()));

            let mut rows = Vec::new();
            for kind in hostmem::NO_POOL_KINDS {
                hint.breakdown.bytes[kind as usize] = 12 << 30;
                rows.push(line("NoPool", top_contributor(&hint), Tone::Value));
                hint.breakdown.bytes[kind as usize] = 0;
            }
            reclaim_rows(&mut rows, [u64::MAX; 5]);
            for row in rows {
                assert!(row.spans[0].text.len() < row.spans[1].column as usize, "{row:?}");
            }
        }

        #[test]
        fn priority_refresh_reports_work_without_claiming_bytes_freed() {
            let mut info = vram_full();
            memory_notes(&mut info, None, [1, 2, 128 << 20, 0, 0]);
            assert_eq!(info.headline, "VRAM 12.0/11.0 GB  ·  WDDM 1x 128 MB processed");
        }

        #[test]
        fn recovery_is_visible_without_a_current_spill_or_pool_hint() {
            let counts = [3, 47, 768 << 20, 2, 1];
            let mut rows = Vec::new();
            reclaim_rows(&mut rows, [0; 5]);
            assert!(rows.is_empty());
            reclaim_rows(&mut rows, counts);
            assert_eq!(rows[0].spans[1].text, "768 MB");
            assert_eq!(rows[1].spans[1].text, "3 / 47");
            assert_eq!(rows[2].spans[1].text, "2 / 1");
            let said = vram_full();
            let mut info = said.clone();
            memory_notes(&mut info, None, counts);
            assert_eq!(info.headline, "VRAM 12.0/11.0 GB  ·  WDDM 3x 768 MB, 1 failed");
            assert_eq!(info.tip, said.tip);
        }

        #[test]
        fn full_memory_notes_fit_the_advisor_banner() {
            use crate::overlay::{
                canvas::{Canvas, FontStyle},
                tequila_perf::HudLayout,
                theme::glass_theme,
            };
            let account = hostmem::now();
            let mut hint = hostmem::nopool_hint(&account, 12 << 30, 11 << 30, 41234);
            hint.breakdown = Default::default();
            hint.breakdown.bytes[hostmem::NoPoolKind::DescriptorHeaps as usize] = 512 << 20;
            let mut info = vram_full();
            memory_notes(&mut info, Some(&hint), [123, 4567, 16 << 30, 12, 0]);
            let snap = PerfSnapshot { mode: HudMode::Full, limiter: Some(info.clone()), ..Default::default() };
            for (w, h) in [(1280, 720), (1920, 1080), (3840, 2160)] {
                let layout = HudLayout::compute(&snap, w, h, 96, h, 100, glass_theme()).unwrap();
                let s = layout.scale;
                // The advisor block: dot, title ("VRAM full"), headline; tip under them.
                // A headline this long takes its own line under the title.
                let head = Canvas::measure_text(FontStyle::Ui, 10.0 * s, &info.headline).0;
                // Each "  ·  " note of the tip takes a line of its own.
                let tip = info
                    .tip
                    .as_ref()
                    .unwrap()
                    .split("  \u{00B7}  ")
                    .map(|t| Canvas::measure_text(FontStyle::Ui, 10.0 * s, t).0)
                    .fold(0.0f32, f32::max);
                assert!(layout.limiter_two_line);
                assert!(head + 33.0 * s <= layout.limiter_card.w, "headline {head} at {w}");
                assert!(tip + 33.0 * s <= layout.limiter_card.w, "tip {tip} at {w}");
            }
        }

        #[test]
        fn vram_rows_distinguish_target_from_dxgi_budget() {
            let rows = vram_rows(104 << 30, Some(195 << 29), 199 << 29);
            assert_eq!(rows[0], line("VRAM", "used 104  target 97.5 GB", Tone::Fixed));
            assert_eq!(rows[1], line("DXGI budget", "99.5 GB", Tone::Value));
            let rows = vram_rows(10 << 30, Some(8 << 30), 9 << 30);
            assert_eq!(rows[0], line("VRAM", "used 10.0  target 8.0 GB", Tone::Fixed));
            assert_eq!(rows[1], line("DXGI budget", "9.0 GB", Tone::Value));
            let rows = vram_rows(9 << 30, Some(8 << 30), 9 << 30);
            assert_eq!(rows[0].spans[1].tone, Tone::Value);
            let rows = vram_rows(8 << 30, None, 9 << 30);
            assert_eq!(rows[0], line("VRAM", "used 8.0 GB", Tone::Value));
        }

        #[test]
        fn vram_rows_fit_columns() {
            let near_100 = (100 << 30) - 1;
            let rows = vram_rows(near_100, Some(near_100), near_100);
            assert_eq!(rows[0].spans[1].text, "used 100.0  tgt 100.0 GB");
            assert!(rows[0].spans[1].column > 4);
            for capacity in [96u64, 128, 192] {
                for row in vram_rows(capacity << 30, Some((capacity - 6) << 30), (capacity - 1) << 30) {
                    let value = &row.spans[1];
                    assert!(row.spans[0].text.len() < value.column as usize);
                    assert_eq!(value.column as usize + value.text.len(), COLUMNS as usize);
                }
            }
        }

        #[test]
        fn headline_uses_a_second_even_when_the_graph_holds_less() {
            let mut s = Sampler::new(Size::Simple as u32, Instant::now());
            // A 100 ms outlier immediately before the window must stay out.
            s.minute.push_back(100.0);
            s.minute.extend([10.0; 40]);
            s.minute.extend([5.0; 120]);
            s.times.extend([5.0; GRAPH]);
            let panel = s.panel();
            let head = &panel.rows[0].spans;
            assert_eq!(head[0].text, "160");
            assert_eq!(head.last().unwrap().text, "6.2 ms");

            // At startup only the available intervals contribute.
            s.minute = VecDeque::from([20.0, 30.0]);
            s.times.clone_from(&s.minute);
            let panel = s.panel();
            assert_eq!(panel.rows[0].spans[0].text, "40");
        }

        #[test]
        fn lows_leave_out_loading_stalls_and_their_warm_up() {
            let t0 = Instant::now();
            let mut s = Sampler::new(Size::Simple as u32, t0);
            let mut at = t0;
            let feed = |s: &mut Sampler, at: &mut Instant, ms: f32, draws: u64, n: usize| {
                for _ in 0..n {
                    *at += Duration::from_secs_f32(ms / 1000.0);
                    s.note_low(*at, ms, Some(draws));
                }
            };
            feed(&mut s, &mut at, 10.0, 2000, 300);
            // A loading screen: few draws, then a 3 s stall, then warm-up hitches.
            feed(&mut s, &mut at, 16.0, 3, 200);
            feed(&mut s, &mut at, 3000.0, 0, 1);
            feed(&mut s, &mut at, 40.0, 2000, 40);
            // Gameplay again after the warm-up.
            feed(&mut s, &mut at, 10.0, 2000, 300);
            // Both gameplay stretches, less the 2 s warm-up after the stall
            // (the 40 ms hitches and the first few gameplay frames).
            assert!((555..=565).contains(&s.lows.len()), "{}", s.lows.len());
            assert!(s.lows.iter().all(|&ms| ms == 10.0));
            let [one, tenth, longest] = super::super::frame_lows(s.lows.iter().copied()).unwrap();
            assert_eq!([one, tenth, longest], [10.0; 3]);
        }

        #[test]
        fn frame_gen_row_shows_measured_multiplier_and_fits() {
            assert_eq!(frame_gen_value("DLSS", 240.0, 60.0).as_deref(), Some("DLSS 4.0x  240 fps"));
            assert_eq!(frame_gen_value("XeSS", 119.0, 60.0).as_deref(), Some("XeSS 2.0x  119 fps"));
            assert_eq!(frame_gen_value("FSR", 120.0, 0.0), None);
            let widest = frame_gen_value("DLSS", 9999.0, 1.0).unwrap();
            assert!("frame gen".len() + 1 + widest.len() <= COLUMNS as usize, "{widest}");
        }

        #[test]
        fn limiter_rows_fit_columns_and_the_simple_panel_shows_only_memory() {
            use super::super::super::advisor::{Diagnosis, GpuFix, Usage, VramFix};
            let cases = [
                Diagnosis::Measuring,
                Diagnosis::VramFull {
                    usage: Usage { used: 9999 << 30, budget: 9999 << 30 },
                    fix: VramFix::NeuralRendering,
                },
                Diagnosis::VramFull {
                    usage: Usage { used: 9999 << 30, budget: 9999 << 30 },
                    fix: VramFix::RayReconstruction,
                },
                Diagnosis::LowMemory { left: 1 << 30, shared: true },
                Diagnosis::CompilingShaders { left: u64::MAX },
                Diagnosis::IdleSaver { cap: 5 },
                Diagnosis::FrameCap { cap: 240 },
                Diagnosis::GpuBound { busy: 100.0, fix: GpuFix::NeuralRendering },
                Diagnosis::CpuBound { busy: 54.0, frame_generation: false },
                Diagnosis::Fine { busy: 78.0 },
            ];
            for d in cases {
                let mut rows = Vec::new();
                limiter_rows(&mut rows, &d);
                assert_eq!(rows.len(), 1 + usize::from(d.tip().is_some()));
                let figure = &rows[0].spans[1];
                assert!(rows[0].spans[0].text.len() < figure.column as usize, "{d:?}");
                for row in &rows {
                    for span in &row.spans {
                        assert!(span.column as usize + span.text.chars().count() <= COLUMNS as usize, "{d:?}");
                    }
                }
            }
        }

        #[test]
        fn framewarp_overlay_rows_fit_columns() {
            let base = OverlayStats {
                state: WarpState::Ready,
                with_fg: true,
                gpu_us: 0,
                age_ms: 0.0,
                warp_deg: 0.0,
            };
            let mut cases = vec![
                OverlayStats { state: WarpState::Active, gpu_us: 120, age_ms: 21.6, warp_deg: 1.4, ..base },
                OverlayStats { state: WarpState::Active, gpu_us: 99_999, age_ms: 100.0, warp_deg: 15.0, ..base },
                OverlayStats { state: WarpState::Ready, gpu_us: 120, age_ms: 21.6, warp_deg: 1.4, ..base },
                OverlayStats { with_fg: false, state: WarpState::BlockedByFg, ..base },
            ];
            cases.extend((0..8).map(|v| OverlayStats { state: WarpState::from_u8(v), ..base }));
            for stats in cases {
                let rows = framewarp_rows(stats);
                assert!(!rows.is_empty());
                for (label, value, _) in &rows {
                    assert!(
                        label.len() + 1 + value.len() <= COLUMNS as usize,
                        "row too wide: '{label}' + '{value}' > {COLUMNS}"
                    );
                }
                // Only an uncalibrated mouse may claim calibration.
                let calibrating = rows.iter().any(|(_, value, _)| value.contains("calibrating"));
                assert_eq!(calibrating, stats.state == WarpState::CalibratingMouse, "{:?}", stats.state);
                // Warp metrics only while actively warping; Ready always shows Ready.
                assert_eq!(rows.len() > 1, stats.state == WarpState::Active, "{:?}", stats.state);
                if stats.state == WarpState::Ready {
                    assert_eq!(rows[0].1, "Reflex 2 ready");
                }
            }
        }

        #[test]
        fn f9_goes_from_nothing_to_the_strip_to_small_to_all_and_back() {
            let cycle: Vec<_> = (0..9).map(Size::of).collect();
            use Size::{Full, Mini, Off, Simple};
            assert_eq!(cycle, [Off, Mini, Simple, Full, Off, Mini, Simple, Full, Off]);
            assert_eq!([Off, Mini, Simple, Full].map(super::super::is_mini), [false, true, false, false]);
        }

        #[test]
        fn tequila_snapshot_captures_headline_rate_lows_jitter_and_mode() {
            let t0 = Instant::now();
            let mut s = Sampler::new(Size::Full as u32, t0);
            let mut at = t0;
            for i in 0..150u32 {
                let ms = if i == 50 { 35.0 } else { 16.0 };
                at += Duration::from_secs_f32(ms / 1000.0);
                s.times.push_back(ms);
                s.minute.push_back(ms);
                s.minute_ms += ms;
                s.note_low(at, ms, Some(2000));
            }
            let snap = s.snapshot();
            assert_eq!(snap.mode, HudMode::Full);
            assert!(snap.fps.unwrap() > 55.0 && snap.fps.unwrap() < 65.0);
            assert!(snap.frame_ms.unwrap() > 15.0 && snap.frame_ms.unwrap() < 18.0);
            assert!(snap.jitter_ms.is_some());
            assert_eq!(snap.longest_ms, Some(35.0));
            assert!(snap.low_1pct_ms.unwrap() >= 20.0);
            assert_eq!(snap.frame_times_ms.len(), 150);

            s.switch_session(Size::Mini as u32);
            let mini = s.snapshot();
            assert_eq!(mini.mode, HudMode::Mini);
            assert!(mini.framewarp.is_none());
            assert!(mini.ram_used_gb.is_some());

            s.switch_session(Size::Simple as u32);
            let simple = s.snapshot();
            assert_eq!(simple.mode, HudMode::Simple);
            assert!(simple.framewarp.is_none());
        }
    }
}
