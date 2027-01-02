//! Tequila's panels over the picture, for the native way to run the game: the F9 figures, the F10 menu, alerts and the pipelines' progress.
//!
//! What they look like, how they are painted and when an alert comes is not written twice: `overlay`'s parts are the very files of
//! `crates/larp-gpu/src/overlay`, so that both ways show the same. Those files ask the renderer they were written for how things stand; the modules
//! below answer in its place out of [`Now`], which the native program fills in ([`tell`]). What is not known here is said to be not there.
//! Nothing here touches the card: [`overlay::lay`] gives pixels.
#![allow(dead_code)]

pub mod overlay;
mod readings;

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// How the game stands, as far as the panels say anything of it.
#[derive(Clone, Debug, Default)]
pub struct Now {
    /// The size the engine draws in and the picture's; none without an upscaler of ours.
    pub drawn_for: Option<[u32; 4]>,
    pub output: Option<(u32, u32)>,
    /// The upscaler: nothing, DLSS, FSR, XeSS, ANR (0 to 4), which model of DLSS, and its version where one is known.
    pub upscaler: u32,
    pub model: Option<String>,
    pub upscaler_version: Option<String>,
    pub ray_reconstruction: bool,
    /// Paths made the light of the last pictures, and Max Ray Tracing their reflections.
    pub path_tracing: bool,
    pub max_ray_tracing: bool,
    /// Neural rendering: asked for, and at work.
    pub neural_asked: bool,
    pub neural: bool,
    /// Pictures generated to each of the engine's, and by whom.
    pub generated_each: u32,
    pub generator: Option<&'static str>,
    pub hdr: bool,
    pub reflex: bool,
    pub anti_lag2: bool,
    pub series_s: bool,
    pub warp: Option<Warp>,
    /// Card memory, then ordinary memory shared with the card: how much there may be, and is. Bytes.
    pub memory: Option<[[u64; 2]; 2]>,
    /// The card's memory by what it is for: textures of the files, textures the engine draws into, buffers, structures for rays; and what is free in
    /// heaps. Bytes; all noughts: nobody knows.
    pub pools: [u64; 4],
    pub free: u64,
    /// The texture spill threshold or a lower user limit, in bytes.
    pub memory_target: Option<u64>,
    /// All the card has, and its name.
    pub card_memory: u64,
    pub card: String,
    /// Pipelines there are, being made now, and waiting or being made.
    pub pipelines: [u64; 3],
    /// The game is held until its pipelines are there.
    pub starting: bool,
    pub world_for: Option<Duration>,
    /// The window's dots an inch, and how high it is inside.
    pub window: Option<(u32, u32)>,
}

pub use dlss::{ANR, DLSS, FSR, XESS};
pub use framewarp::{OverlayStats as Warp, WarpState};

static NOW: Mutex<Option<Now>> = Mutex::new(None);

fn now() -> MutexGuard<'static, Option<Now>> {
    NOW.lock().unwrap_or_else(PoisonError::into_inner)
}

fn of<T: Default>(what: impl FnOnce(&Now) -> T) -> T {
    now().as_ref().map(what).unwrap_or_default()
}

/// How things stand from here on.
pub fn tell(is: Now) {
    *now() = Some(is);
}

/// The window was given one of the engine's pictures; `draws`: all draws since the start.
pub fn frame(draws: u64) {
    draw::DRAWN.store(draws, std::sync::atomic::Ordering::Relaxed);
    overlay::perf::presented();
    overlay::perf::frame();
}

/// ... and one made between two of them.
pub fn generated_frame() {
    overlay::perf::presented();
}

/// Once a second: how busy the card was, in percent. (The first time the advisor begins.)
pub fn second(busy: Option<f32>) {
    // (How much is copied for a frame is a figure of the other renderer's.)
    overlay::perf::second(busy.map_or(f64::NAN, f64::from), f64::NAN);
}

/// Something that is on unless its variable is 0.
pub(crate) fn optimization(name: &str) -> bool {
    !std::env::var(name).is_ok_and(|v| v.trim() == "0")
}

pub(crate) fn world_drawn_for() -> Option<Duration> {
    of(|n| n.world_for)
}

mod dlss {
    pub const DLSS: u32 = 1;
    pub const FSR: u32 = 2;
    pub const XESS: u32 = 3;
    pub const ANR: u32 = 4;

    pub(crate) fn dispatch_sizes() -> Option<[u32; 4]> {
        super::of(|n| n.drawn_for)
    }

    pub(crate) fn output_size() -> Option<(u32, u32)> {
        super::of(|n| n.output)
    }

    pub(crate) fn active_preset() -> Option<String> {
        super::of(|n| n.model.clone())
    }

    pub(crate) fn upscaler() -> u32 {
        super::of(|n| n.upscaler)
    }

    pub mod nr {
        pub fn asked() -> bool {
            crate::of(|n| n.neural_asked)
        }

        pub(crate) fn epoch() -> u64 {
            crate::of(|n| n.neural.into())
        }
    }
}

mod fsr {
    pub fn version() -> Option<String> {
        crate::of(|n| n.upscaler_version.clone().filter(|_| n.upscaler == crate::dlss::FSR))
    }
}

mod xess {
    pub fn version() -> Option<String> {
        crate::of(|n| n.upscaler_version.clone().filter(|_| n.upscaler == crate::dlss::XESS))
    }
}

mod rr {
    pub(crate) fn ready() -> bool {
        crate::of(|n| n.ray_reconstruction)
    }

    pub(crate) fn max_rays() -> bool {
        crate::of(|n| n.max_ray_tracing)
    }

    pub(crate) fn paths() -> bool {
        crate::of(|n| n.path_tracing)
    }

    /// (Whether another denoiser than the last would be a change: at work, it was the last.)
    pub(crate) fn switching(by_rr: bool) -> bool {
        !by_rr
    }
}

/// (Every generator here is counted by the same pictures: [`dlssfg`].)
mod xefg {
    pub(crate) fn status() -> Option<(String, u32)> {
        None
    }

    pub(crate) fn badge() -> Option<String> {
        None
    }

    pub(crate) fn reserves_latency() -> bool {
        false
    }
}

mod dlssfg {
    #[derive(Clone, Copy)]
    pub struct Generator(&'static str);

    impl Generator {
        pub fn name(self) -> &'static str {
            self.0
        }
    }

    pub fn generated_each() -> u32 {
        crate::of(|n| n.generated_each)
    }

    pub fn running() -> Option<Generator> {
        crate::of(|n| n.generator.filter(|_| n.generated_each > 0).map(Generator))
    }
}

mod hdr {
    pub fn hdr_active() -> bool {
        crate::of(|n| n.hdr)
    }
}

mod reflex {
    pub(crate) fn presenting_frame() -> u64 {
        crate::of(|n| n.reflex.into())
    }
}

mod streamline {
    pub fn active() -> bool {
        false
    }
}

mod draw {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    pub(crate) static DRAWN: AtomicU64 = AtomicU64::new(0);

    pub(crate) fn drawn() -> u64 {
        DRAWN.load(Relaxed)
    }
}

mod residency {
    /// (Memory is put away and brought back by Windows alone.)
    pub(crate) fn reclaim_counts() -> [u64; 5] {
        [0; 5]
    }
}

mod pipeline {
    pub(crate) fn startup_active() -> bool {
        crate::of(|n| n.starting)
    }

    pub(crate) fn host_counts() -> [u64; 4] {
        let [there, made, waiting] = crate::of(|n| n.pipelines);
        [there, 0, made, waiting]
    }

    pub(crate) fn live_host_count() -> u64 {
        crate::of(|n| n.pipelines[0])
    }
}

mod cardmem {
    pub(crate) struct Figures {
        pub(crate) budget: u64,
        target: Option<u64>,
    }

    impl Figures {
        pub(crate) fn target(&self) -> u64 {
            self.target.unwrap_or(self.budget)
        }
    }

    pub(crate) fn fresh_figures() -> Option<Figures> {
        crate::of(|n| n.memory.map(|[[budget, _], _]| Figures { budget, target: n.memory_target }))
    }

    pub(crate) fn figures() -> Option<Figures> {
        fresh_figures().filter(|f| f.target.is_some())
    }

    /// (Textures are not thinned out here for want of room.)
    pub fn pressure_level() -> u32 {
        0
    }
}

mod host {
    pub(crate) struct Host;

    /// (What the shared files read of a card's description.)
    #[allow(non_snake_case)]
    pub(crate) struct Desc {
        pub(crate) Description: Vec<u16>,
    }

    impl Host {
        pub(crate) fn video_memory_groups(&self) -> Option<[[u64; 4]; 2]> {
            crate::of(|n| n.memory).map(|groups| groups.map(|[budget, used]| [budget, used, 0, 0]))
        }

        pub(crate) fn adapter_memory(&self) -> u64 {
            crate::of(|n| n.card_memory)
        }

        pub(crate) fn nr_adapter(&self) -> Option<Desc> {
            crate::now().as_ref().map(|n| Desc { Description: n.card.encode_utf16().collect() })
        }
    }

    pub(crate) fn host() -> Option<&'static Host> {
        crate::now().is_some().then_some(&Host)
    }

    pub(crate) fn shown_dpi() -> Option<(u32, u32)> {
        crate::of(|n| n.window)
    }

    fn memory() -> Option<windows_sys::Win32::System::SystemInformation::MEMORYSTATUSEX> {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        // SAFETY: a structure of the size it says.
        (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some(m)
    }

    pub(crate) fn available_physical_ram() -> Option<u64> {
        memory().map(|m| m.ullAvailPhys)
    }

    pub(crate) fn available_commit_headroom() -> Option<u64> {
        memory().map(|m| m.ullAvailPageFile)
    }

    /// The process's own memory that is in the PC's (as `crates/larp-gpu/src/host.rs` counts it).
    pub(crate) fn private_resident() -> u64 {
        use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        /// `PROCESS_MEMORY_COUNTERS_EX2`.
        #[repr(C)]
        #[derive(Default)]
        struct Counters {
            cb: u32,
            _page_faults: u32,
            _before: [usize; 6],
            pagefile: usize,
            _between: [usize; 2],
            private_working_set: usize,
            _shared_commit: u64,
        }
        let mut c = Counters { cb: size_of::<Counters>() as u32, ..Default::default() };
        // SAFETY: our own process; `cb` says how much the call may fill, and the structure begins as the short form does.
        let filled = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut c).cast::<PROCESS_MEMORY_COUNTERS>(), c.cb) } != 0;
        if filled && c.private_working_set != 0 { c.private_working_set as u64 } else { c.pagefile as u64 }
    }
}

#[path = "../../../../crates/larp-gpu/src/console.rs"]
mod console_of;

mod console {
    pub(crate) use super::console_of::Console;

    pub fn current() -> Console {
        if crate::of(|n| n.series_s) { Console::SeriesS } else { Console::SeriesX }
    }
}

mod framewarp {
    /// Why the last picture was turned, or was not (`crates/larp-gpu/src/framewarp.rs`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum WarpState {
        Ready,
        Active,
        MissingDll,
        NgxFailed,
        BlockedByFg,
        FieldRefused,
        Stretched,
        CalibratingMouse,
    }

    // The shared overlay tests enumerate the same states as the Classic renderer.
    #[cfg(test)]
    impl WarpState {
        pub(crate) fn from_u8(value: u8) -> Self {
            match value {
                1 => Self::Active,
                2 => Self::MissingDll,
                3 => Self::NgxFailed,
                4 => Self::BlockedByFg,
                5 => Self::FieldRefused,
                6 => Self::Stretched,
                7 => Self::CalibratingMouse,
                _ => Self::Ready,
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct OverlayStats {
        pub state: WarpState,
        pub with_fg: bool,
        pub gpu_us: u64,
        pub age_ms: f32,
        pub warp_deg: f32,
    }

    pub(crate) fn overlay_stats() -> Option<OverlayStats> {
        crate::of(|n| n.warp)
    }

    pub(crate) fn active() -> bool {
        overlay_stats().is_some_and(|w| w.state == WarpState::Active)
    }
}

/// What card memory is for. The native renderer keeps no such account, so there is nothing in it, and the panels leave the parts out.
mod hostmem {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[repr(usize)]
    pub(crate) enum Pool {
        Streamed = 0,
        Textures,
        Copies,
        FedHeap,
        Geometry,
        RayTracing,
        Bind,
        FrameGen,
        Sharpen,
        RayReconstruction,
        Upload,
        ReadBack,
        Diagnostics,
        AliasPool,
    }

    impl Pool {
        pub(crate) fn name(self) -> &'static str {
            ""
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[repr(usize)]
    pub(crate) enum Place {
        Card = 0,
        Pc = 1,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum NoPoolKind {
        Other = 0,
        // The shared HUD tests populate these two buckets with synthetic usage.
        #[cfg(test)]
        DescriptorHeaps,
        #[cfg(test)]
        SwapChain,
    }

    #[cfg(not(test))]
    pub(crate) const NO_POOL_KINDS: [NoPoolKind; 1] = [NoPoolKind::Other];
    #[cfg(test)]
    pub(crate) const NO_POOL_KINDS: [NoPoolKind; 3] = [NoPoolKind::Other, NoPoolKind::DescriptorHeaps, NoPoolKind::SwapChain];

    impl NoPoolKind {
        pub(crate) fn name(self) -> &'static str {
            match self {
                Self::Other => "",
                #[cfg(test)]
                Self::DescriptorHeaps => "descriptor heaps",
                #[cfg(test)]
                Self::SwapChain => "swap chain",
            }
        }
    }

    #[derive(Debug, Clone, Default)]
    pub(crate) struct NoPoolBreakdown {
        pub(crate) bytes: [u64; NO_POOL_KINDS.len()],
        pub(crate) counts: [u64; NO_POOL_KINDS.len()],
    }

    #[derive(Debug, Clone)]
    pub(crate) struct NoPoolHint {
        #[cfg(test)]
        pub(crate) no_pool_bytes: i64,
        pub(crate) unattributed_bytes: i64,
        pub(crate) pipelines: u64,
        pub(crate) breakdown: NoPoolBreakdown,
    }

    pub(crate) struct Account {
        pub(crate) pools: [[u64; 2]; 14],
        pub(crate) free: [u64; 2],
        all: u64,
    }

    impl Account {
        /// All of it: nothing is to be named as missing from an account that is not kept.
        pub(crate) fn total(&self, place: Place) -> u64 {
            if place == Place::Card { self.all } else { 0 }
        }

        pub(crate) fn largest(&self, place: Place) -> Vec<(Pool, u64)> {
            let mut pools: Vec<_> = POOLS.into_iter().map(|pool| (pool, self.pools[pool as usize][place as usize])).filter(|&(_, bytes)| bytes > 0).collect();
            pools.sort_by_key(|&(_, bytes)| std::cmp::Reverse(bytes));
            pools
        }
    }

    /// Those that are known here ([`crate::Now::pools`]).
    const POOLS: [Pool; 4] = [Pool::Streamed, Pool::Textures, Pool::Geometry, Pool::RayTracing];

    pub(crate) fn now() -> Account {
        // (A little more may be there by the time the panel asks how much is in use.)
        let (all, known, free) = crate::of(|n| (n.memory.map_or(0, |[[_, used], _]| used), n.pools, n.free));
        let mut pools = [[0; 2]; 14];
        for (pool, bytes) in POOLS.into_iter().zip(known) {
            pools[pool as usize][Place::Card as usize] = bytes;
        }
        Account { pools, free: [free, 0], all }
    }

    pub(crate) fn nopool_hint(_account: &Account, _used: u64, _: u64, pipelines: u64) -> NoPoolHint {
        NoPoolHint {
            #[cfg(test)]
            no_pool_bytes: (_used as i128 - _account.total(Place::Card) as i128).clamp(i64::MIN as i128, i64::MAX as i128) as i64,
            unattributed_bytes: 0,
            pipelines,
            breakdown: NoPoolBreakdown::default(),
        }
    }
}
