//! The performance advisor: what limits the frame rate now (the `Limiter:`
//! row of the settings menu, F10; the performance panel, F9, names only
//! problems), and alerts in the middle of the top of the picture for problems
//! the player can fix: the card's memory full, the PC's memory (RAM and
//! pagefile) or the shared GPU memory nearly gone, and heavy shader
//! compilation in the world.
//!
//! Adapted conceptually from TrustNo1/Darner at revision `04007a3`,
//! `crates/darner-gpu/src/overlay/display.rs` (GPL-3.0-or-later): naming
//! the frame's limiter from the GPU's busy share, the frame cap and memory
//! pressure, with the setting that helps. Rewritten for VODKA's overlay
//! and figures; this file is distributed under GPL-3.0-or-later like the
//! rest of VODKA.
//!
//! Cost: a present adds one relaxed counter ([`frame`], by
//! `super::perf::frame`). A worker thread, started from the frame line's
//! once-a-second call (`super::perf::second`), samples every [`TICK`]
//! while frames are presented: the system's memory figures and the
//! layer's own atomics, never on the recording threads. Healthy with
//! `perf_alerts = auto` (the default) nothing is shown, so the present
//! still reads one flag. An alert shows only after its problem lasted
//! [`SUSTAIN`] ([`SHADERS_SUSTAIN`] for shader compilation) and clears
//! after [`RECOVER`] without it, so a single slow sample never pops
//! anything up. While it clears it keeps saying what raised it. After
//! clearing, only that kind of alert waits out [`COOLDOWN`] before it
//! can start building up again. The limiter has no cooldown, but it has to
//! last as well before F9 and F10 name it ([`Steady`]).
//!
//! Nothing is called full or low that is not. The layer fills the card with
//! copies and textures up to a target of its own, so a card in use to the
//! last tenth is how it should be: full is past the budget Windows gives, or
//! within [`VRAM_SQUEEZED_SHARE`] of it with textures thinned for it. The
//! title's texture pool refusing a load also thins textures, on a card half
//! empty: that alone says nothing of the card. RAM and pagefile are low once
//! Windows cannot make its pagefile longer either ([`super::pagefile`]), and
//! the CPU is the limit when the card waits for it a good part of the time
//! *and* the frame rate suffers. A few pipelines queued while the frames keep
//! to the cap (or to [`UNCAPPED_IMPAIRED`] without one) are no problem
//! either; a flood of them is. Ordinary CPU-bound, GPU-bound or capped
//! frames never raise an alert.
//!
//! [`DISMISS_KEY`] (`larp_hle`'s gameinput) dismisses the alerts for the
//! rest of the session, or with `perf_alerts = always` hides and shows the
//! top bar ([`hotkey`]). What F9 says of the same problem goes with it
//! ([`panel_diagnosis`]); F10 still tells.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::{Band, Panel, Row, Span, Tone};
use crate::console::Console;

/// The key that dismisses an alert, as its text says. F8 is taken by the
/// vehicle auto-center cycle (`larp_hle` mnk) and, in diagnostics builds,
/// by the pass recorder; F5, F6, F7, F9 and F10 are VODKA's too.
pub const DISMISS_KEY: &str = "F11";

/// How often the worker samples and decides.
pub const TICK: Duration = Duration::from_millis(500);
/// A memory problem lasts this long before its alert shows.
pub const SUSTAIN: Duration = Duration::from_secs(5);
/// Heavy shader compilation lasts this long before its alert shows.
pub const SHADERS_SUSTAIN: Duration = Duration::from_secs(3);
/// An alert clears after its problem is gone this long.
pub const RECOVER: Duration = Duration::from_secs(3);
/// Time after recovery before the same problem can start sustaining again.
pub const COOLDOWN: Duration = Duration::from_secs(180);

/// Time a limiter other than a memory problem lasts before F9 and F10 name it
/// ([`Steady`]).
const SETTLE: Duration = Duration::from_secs(2);

/// Streaming pressure (`crate::cardmem::pressure_level`) from which more than
/// the farthest textures are thinned.
const THINNED_LEVEL: u32 = 2;
/// The card's memory in use, as a share of its DXGI budget, from which it is
/// full if textures are thinned as well: past the margin the layer keeps
/// under the budget (`crate::cardmem` `Figures::base_target`).
const VRAM_SQUEEZED_SHARE: f64 = 0.97;
/// What can still be committed (RAM and pagefile, with what Windows can make
/// the pagefile longer by) under which memory is low.
const LOW_COMMIT: u64 = 2 << 30;
/// Pipelines queued that are the limiter while the frame rate suffers.
const SOME_COMPILE: u64 = 4;
/// Pipelines queued that are the limiter, and an alert's problem while the
/// frame rate suffers.
const HEAVY_COMPILE: u64 = 10;
/// Pipelines queued that are an alert's problem whatever the frame rate.
const FLOOD_COMPILE: u64 = 20;
/// The GPU's busy share (percent) from which it is the limit.
const GPU_BOUND_BUSY: f32 = 85.0;
/// The GPU's busy share (percent) under which the CPU is, while the frame
/// rate suffers. In between both have their part in the frame's time, and
/// lighter graphics still help.
const CPU_BOUND_BUSY: f32 = 60.0;
/// The share of the frame cap at which the cap is the limit.
const CAP_SHARE: f32 = 0.95;
/// The share of the frame cap under which capped frames suffer.
const CAP_IMPAIRED: f32 = 0.90;
/// Frames a second under which frames without a cap suffer.
pub const UNCAPPED_IMPAIRED: f32 = 45.0;
/// The highest cap F10's `Frame-rate cap` offers (`larp_game` settings'
/// `frame_rate` choices): at it, raising the cap is no advice.
pub const HIGHEST_CAP: u32 = 240;

/// Columns of the alert banner and of the `always` limiter bar.
pub(super) const ALERT_COLUMNS: u16 = 84;
/// Where the summary starts in the bar, after `Limiter:`.
const BAR_VALUE_AT: u16 = 9;
/// The longest summary ([`Diagnosis::summary`]), figures up to 9999 GB:
/// what the settings menu's row holds after its `Limiter:` label.
pub const SUMMARY_MOST: usize = 66;
const BAR_COLUMNS: u16 = BAR_VALUE_AT + SUMMARY_MOST as u16;

/// `perf_alerts`: when the advisor shows anything outside F9 and F10.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Alerts for fixable problems only, after they last (the default).
    Auto = 0,
    /// The limiter bar at all times, alerts in its place when they hold.
    Always = 1,
    /// Nothing outside F9 and F10.
    Off = 2,
}

impl Mode {
    /// The mode for the `perf_alerts` setting's value (`larp_game`
    /// settings: `off` 0, `auto` 1, `always` 2; `None` its default).
    pub fn from_setting(value: Option<f64>) -> Mode {
        match value {
            Some(0.0) => Mode::Off,
            Some(2.0) => Mode::Always,
            _ => Mode::Auto,
        }
    }

    fn from_u8(v: u8) -> Mode {
        match v {
            1 => Mode::Always,
            2 => Mode::Off,
            _ => Mode::Auto,
        }
    }
}

static MODE: AtomicU8 = AtomicU8::new(Mode::Auto as u8);

/// Sets `perf_alerts`; it takes effect at the worker's next sample.
pub fn set_mode(mode: Mode) {
    MODE.store(mode as u8, Ordering::Relaxed);
}

/// `perf_alerts` as it stands.
pub fn mode() -> Mode {
    Mode::from_u8(MODE.load(Ordering::Relaxed))
}

/// The title's frame cap in frames a second; 0 none known.
static FRAME_CAP: AtomicU32 = AtomicU32::new(0);

/// The frame cap the title runs at (`frame_rate`, the layer's or the
/// title's own); `None` or 0 for none.
pub fn note_frame_cap(fps: Option<u32>) {
    FRAME_CAP.store(fps.unwrap_or(0), Ordering::Relaxed);
}

/// The frame cap is the idle power saver's (`pause_idle`), not one the
/// player set.
static IDLE_SAVER: AtomicBool = AtomicBool::new(false);

/// Whether the idle power saver holds the title back now. Only the native
/// way has one.
pub fn note_idle_saver(on: bool) {
    IDLE_SAVER.store(on, Ordering::Relaxed);
}

/// The title's frames that reached the host's present.
static FRAMES: AtomicU64 = AtomicU64::new(0);

/// One of the title's frames reached the host's present.
#[inline]
pub(crate) fn frame() {
    FRAMES.fetch_add(1, Ordering::Relaxed);
}

/// A memory segment group's use and DXGI budget, bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub used: u64,
    pub budget: u64,
}

impl Usage {
    fn share_at_least(self, share: f64) -> bool {
        self.used as f64 >= self.budget as f64 * share
    }
}

/// What one sample saw.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AdvisorSample {
    /// The title's frames a second since the last sample.
    pub fps: Option<f32>,
    /// The GPU's busy share of the last second, percent.
    pub gpu_busy: Option<f32>,
    /// The card's own memory; `None` when DXGI did not say (or said no
    /// budget).
    pub vram: Option<Usage>,
    /// The PC's memory shared with the card; `None` likewise.
    pub shared: Option<Usage>,
    /// `crate::cardmem::pressure_level`.
    pub pressure_level: u32,
    /// What the system could still commit (RAM + pagefile), bytes; once that
    /// is low, with what Windows can make the pagefile longer by.
    pub commit_left: Option<u64>,
    /// Pipelines being made and queued.
    pub compiling: u64,
    /// The startup hold is on (its own progress bar shows).
    pub startup: bool,
    /// The frame cap, frames a second.
    pub cap: Option<u32>,
    /// The cap is the idle power saver's.
    pub idle_saver: bool,
    pub neural_rendering: bool,
    pub ray_reconstruction: bool,
    pub frame_generation: bool,
}

/// Whether the frame rate suffers: under 90% of the cap, or without one
/// under [`UNCAPPED_IMPAIRED`]. Not known is not.
fn impaired(s: &AdvisorSample) -> bool {
    let Some(fps) = s.fps else {
        return false;
    };
    match s.cap {
        Some(cap) => fps < cap as f32 * CAP_IMPAIRED,
        None => fps < UNCAPPED_IMPAIRED,
    }
}

/// The card's memory, when it is full: past its budget, which Windows makes
/// up for by moving the rest into shared GPU memory, or all but there with
/// textures thinned to stay under it. `None` too when DXGI did not say.
fn vram_full(s: &AdvisorSample) -> Option<Usage> {
    s.vram.filter(|v| {
        v.used > v.budget || (s.pressure_level >= THINNED_LEVEL && v.share_at_least(VRAM_SQUEEZED_SHARE))
    })
}

fn low_commit(s: &AdvisorSample) -> Option<u64> {
    s.commit_left.filter(|&left| left < LOW_COMMIT)
}

/// The shared GPU memory, when it is past its budget. Upload and readback
/// heaps are in it, so being near it is nothing.
fn shared_full(s: &AdvisorSample) -> Option<Usage> {
    s.shared.filter(|u| u.used > u.budget)
}

/// Pipelines enough to be the limiter.
fn compiling(s: &AdvisorSample) -> bool {
    s.compiling >= HEAVY_COMPILE || (s.compiling >= SOME_COMPILE && impaired(s))
}

/// What the GPU-bound fix names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuFix {
    /// Neural Rendering is on: it costs most.
    NeuralRendering,
    /// Frame generation is off: it multiplies what is shown.
    FrameGeneration,
    /// Both as they are: a lighter render.
    Resolution,
}

/// Which settings can free VRAM in the current configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VramFix {
    NeuralRendering,
    RayReconstruction,
    TextureDetail,
}

fn vram_fix(s: &AdvisorSample) -> VramFix {
    if s.neural_rendering {
        VramFix::NeuralRendering
    } else if s.ray_reconstruction {
        VramFix::RayReconstruction
    } else {
        VramFix::TextureDetail
    }
}

/// What limits the frame rate now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Diagnosis {
    /// No GPU figures yet.
    Measuring,
    VramFull { usage: Usage, fix: VramFix },
    /// `left`: commit headroom, or with `shared` the shared GPU memory left.
    LowMemory { left: u64, shared: bool },
    CompilingShaders { left: u64 },
    /// The game is paused, nobody touches it, and it runs slowly on purpose.
    IdleSaver { cap: u32 },
    FrameCap { cap: u32 },
    GpuBound { busy: f32, fix: GpuFix },
    CpuBound { busy: f32, frame_generation: bool },
    /// Neither the GPU nor the CPU alone holds the frames back, or they come
    /// fast enough: nothing to fix.
    Fine { busy: f32 },
}

/// Classifies `s`: the card's memory, then the PC's, then compilation,
/// the frame cap, and last which of the GPU and the CPU the frames wait on.
pub fn diagnose(s: &AdvisorSample) -> Diagnosis {
    if let Some(usage) = vram_full(s) {
        return Diagnosis::VramFull { usage, fix: vram_fix(s) };
    }
    if let Some(left) = low_commit(s) {
        return Diagnosis::LowMemory { left, shared: false };
    }
    if let Some(u) = shared_full(s) {
        return Diagnosis::LowMemory { left: u.budget.saturating_sub(u.used), shared: true };
    }
    if compiling(s) {
        return Diagnosis::CompilingShaders { left: s.compiling };
    }
    if let Some(cap) = s.cap.filter(|_| s.idle_saver) {
        return Diagnosis::IdleSaver { cap };
    }
    if let (Some(cap), Some(fps)) = (s.cap.filter(|&c| c > 0), s.fps)
        && fps >= cap as f32 * CAP_SHARE
    {
        return Diagnosis::FrameCap { cap };
    }
    let Some(busy) = s.gpu_busy.filter(|b| b.is_finite()) else {
        return Diagnosis::Measuring;
    };
    if busy >= GPU_BOUND_BUSY {
        let fix = if s.neural_rendering {
            GpuFix::NeuralRendering
        } else if !s.frame_generation {
            GpuFix::FrameGeneration
        } else {
            GpuFix::Resolution
        };
        Diagnosis::GpuBound { busy, fix }
    } else if busy < CPU_BOUND_BUSY && impaired(s) {
        Diagnosis::CpuBound { busy, frame_generation: s.frame_generation }
    } else {
        Diagnosis::Fine { busy }
    }
}

fn gb(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1u32 << 30)
}

fn architecture(adapter: &str) -> &'static str {
    let lower = adapter.trim_end_matches('\0').to_ascii_lowercase();
    // Workstation model numbers overlap multiple GeForce generations.
    if lower.contains("rtx") {
        for word in lower.split_ascii_whitespace() {
            match word {
                "blackwell" => return "blackwell",
                "ada" => return "ada",
                "quadro" => return "turing",
                _ => {}
            }
        }
    }
    if let Some((_, suffix)) = lower.split_once("rx") {
        let model = suffix.trim_start().as_bytes();
        if model.iter().take_while(|b| b.is_ascii_digit()).count() == 4 {
            return match model[0] {
                b'6' => "rdna2",
                b'7' => "rdna3",
                b'9' => "rdna4",
                _ => "unknown",
            };
        }
    }
    let name = lower.replace(' ', "");
    for (model, arch) in [
        ("titanrtx", "turing"),
        ("rtxa", "ampere"),
        ("rtx2050", "ampere"),
        ("rtx20", "turing"),
        ("gtx16", "turing"),
        ("rtx30", "ampere"),
        ("rtx40", "ada"),
        ("rtx50", "blackwell"),
        ("intel(r)arc", "arc"),
        ("intelarc", "arc"),
    ] {
        if name.contains(model) {
            return arch;
        }
    }
    "unknown"
}

/// Approximate working set for log triage only. The alert itself still
/// depends on sustained, measured pressure.
#[derive(Default)]
struct Config {
    console: Console,
    output: (u32, u32),
    rr: bool,
    neural: bool,
    fg: u32,
    warp: bool,
    preset: Option<String>,
}

impl Config {
    fn current() -> Option<Self> {
        let output = crate::dlss::output_size()?;
        let preset = crate::dlss::active_preset();
        Some(Self {
            console: crate::console::current(),
            output,
            // Switching to SR would be a change only if RR last succeeded.
            rr: preset.is_some() && crate::rr::ready() && crate::rr::switching(false),
            neural: crate::dlss::nr::epoch() != 0,
            fg: crate::xefg::status().map_or_else(|| crate::dlssfg::generated_each() + 1, |(_, each)| each),
            warp: crate::framewarp::active(),
            preset,
        })
    }

    fn estimate_gb(&self) -> f64 {
        // RTX 3070 anchors in hundredths of a GiB. The 6.80 Series X
        // measurement already includes the 1.10 cost of 4K output.
        let base = match self.console {
            Console::SeriesS => 540,
            Console::SeriesX => 570,
        };
        let pixels = u64::from(self.output.0) * u64::from(self.output.1);
        let resolution = if pixels >= 3840 * 2160 { 110 } else if pixels >= 2560 * 1440 { 50 } else { 0 };
        let fg = match self.fg {
            0 | 1 => 0,
            2 => 45,
            3 => 60,
            _ => 75,
        };
        let extras = 90 * i32::from(self.rr) + 80 * i32::from(self.neural) + 25 * i32::from(self.warp);
        f64::from(base + resolution + fg + extras) / 100.0
    }

    fn fit(&self, budget: u64, arch: &str) -> &'static str {
        // DXGI already discounts physical VRAM. Allow another 0.55 GiB
        // for streaming peaks, matching the launcher's headroom threshold.
        let budget_gb = gb(budget);
        let est_gb = self.estimate_gb();
        if est_gb >= budget_gb {
            "over"
        } else if est_gb >= (budget_gb - 0.55).max(0.0) || self.heavy_preset(arch) {
            "tight"
        } else {
            "fits"
        }
    }

    fn heavy_preset(&self, arch: &str) -> bool {
        !self.rr && matches!(arch, "turing" | "ampere") && matches!(self.preset.as_deref(), Some("M" | "L"))
    }

    fn log(&self, budget: u64, arch: &str) {
        let console = if self.console == Console::SeriesX { "series_x" } else { "series_s" };
        let (w, h) = self.output;
        let mut features = vec![console.to_owned(), format!("{w}x{h}")];
        if self.rr {
            features.push("ray_reconstruction".into());
        }
        if self.neural {
            features.push("neural_rendering".into());
        }
        if self.fg > 1 {
            features.push(format!("frame_generation={}x", self.fg));
        }
        if self.warp {
            features.push("frame_warp".into());
        }
        if let Some(preset) = &self.preset {
            features.push(format!("dlss_preset={preset}"));
        }
        if self.heavy_preset(arch) {
            features.push("heavy_compute".into());
        }
        tracing::info!(
            config_fit = %self.fit(budget, arch), est_gb = format_args!("{:.2}", self.estimate_gb()),
            budget_gb = format_args!("{:.2}", gb(budget)), %arch,
            features = format_args!("[{}]", features.join(",")), "performance advisor: configuration estimate"
        );
    }
}

fn current_fit() -> Option<(Config, u64, &'static str)> {
    let config = Config::current()?;
    let budget = crate::cardmem::fresh_figures()?.budget;
    if budget == 0 {
        return None;
    }
    let arch = crate::host::host()
        .and_then(|h| h.nr_adapter())
        .map_or("unknown", |desc| architecture(&String::from_utf16_lossy(&desc.Description)));
    Some((config, budget, arch))
}

// Let frame generation, neural rendering and the in-world budget settle.
fn ready_to_stamp(world: Option<Duration>) -> bool {
    world.is_some_and(|elapsed| elapsed >= Duration::from_secs(5))
}

impl Diagnosis {
    /// The `Limiter:` row's text, at most [`SUMMARY_MOST`] characters.
    pub fn summary(&self) -> String {
        match *self {
            Diagnosis::Measuring => "measuring...".into(),
            Diagnosis::VramFull { usage, fix } => {
                let fix = match fix {
                    VramFix::NeuralRendering => "turn off NR or Texture detail",
                    VramFix::RayReconstruction => "lower Texture detail or RR",
                    VramFix::TextureDetail => "lower Texture detail or DLSS",
                };
                format!("VRAM FULL ({:.1}/{:.1} GB) - {fix}", gb(usage.used), gb(usage.budget))
            }
            Diagnosis::LowMemory { left, shared: false } => {
                format!("LOW VIRTUAL MEMORY ({:.1} GB left) - close apps / grow page file", gb(left))
            }
            Diagnosis::LowMemory { left, shared: true } => {
                format!("SHARED GPU MEMORY LOW ({:.1} GB left) - close background apps", gb(left))
            }
            Diagnosis::CompilingShaders { left } => format!("Compiling shaders ({left} left)"),
            Diagnosis::IdleSaver { cap } => format!("Idle power saver ({cap} FPS) - ends when you touch something"),
            Diagnosis::FrameCap { cap } if cap >= HIGHEST_CAP => {
                format!("Capped at {cap} FPS (F10 -> Frame-rate cap)")
            }
            Diagnosis::FrameCap { cap } => format!("FPS cap ({cap} FPS) - raise cap in F10"),
            Diagnosis::GpuBound { busy, fix } => {
                let fix = match fix {
                    GpuFix::NeuralRendering => "turn off Neural Rendering or lower DLSS mode",
                    GpuFix::FrameGeneration => "enable Frame Gen or lower DLSS mode",
                    GpuFix::Resolution => "lower DLSS mode or resolution",
                };
                format!("GPU ({busy:.0}% busy) - {fix}")
            }
            Diagnosis::CpuBound { busy, frame_generation } => {
                let fix = if frame_generation {
                    "close background apps (graphics won't help)"
                } else {
                    "enable Frame Gen (lower graphics won't help)"
                };
                format!("CPU (GPU {busy:.0}% busy) - {fix}")
            }
            Diagnosis::Fine { busy } => format!("No problem found (GPU {busy:.0}% busy)"),
        }
    }

    /// The figure for the performance panel's `limiter` row, at most 21
    /// characters.
    pub fn short(&self) -> String {
        match *self {
            Diagnosis::Measuring => "-".into(),
            Diagnosis::VramFull { usage: u, .. } => format!("VRAM {:.1}/{:.1} GB", gb(u.used), gb(u.budget)),
            Diagnosis::LowMemory { left, shared: false } => if gb(left) < 99.95 {
                format!("pagefile {:.1} GB left", gb(left))
            } else {
                format!("pagefile {:.0} GB left", gb(left).min(9999.0))
            },
            Diagnosis::LowMemory { left, shared: true } => format!("shared {:.1} GB left", gb(left)),
            Diagnosis::CompilingShaders { left } => format!("shaders {} left", left.min(99_999)),
            Diagnosis::IdleSaver { cap } => format!("{cap} FPS on purpose"),
            Diagnosis::FrameCap { cap } => format!("FPS cap {cap}"),
            Diagnosis::GpuBound { busy, .. } | Diagnosis::Fine { busy } => format!("GPU {busy:.0}% busy"),
            Diagnosis::CpuBound { busy, .. } => format!("CPU (GPU {busy:.0}%)"),
        }
    }

    /// What helps, for the performance panel, at most 30 characters.
    pub fn tip(&self) -> Option<&'static str> {
        Some(match *self {
            Diagnosis::Measuring | Diagnosis::Fine { .. } => return None,
            Diagnosis::VramFull { fix, .. } => match fix {
                VramFix::NeuralRendering => "off NR or lower Texture detail",
                VramFix::RayReconstruction => "lower Texture detail or off RR",
                VramFix::TextureDetail => "lower Texture detail or DLSS",
            },
            Diagnosis::LowMemory { shared: false, .. } => "close apps / grow page file",
            Diagnosis::LowMemory { shared: true, .. } => "close background apps",
            Diagnosis::CompilingShaders { .. } => "clears by itself",
            Diagnosis::IdleSaver { .. } => "ends when you touch something",
            Diagnosis::FrameCap { cap } if cap >= HIGHEST_CAP => "no higher cap in F10",
            Diagnosis::FrameCap { .. } => "raise the cap in F10",
            Diagnosis::GpuBound { fix: GpuFix::NeuralRendering, .. } => "turn off Neural Rendering",
            Diagnosis::GpuBound { fix: GpuFix::FrameGeneration, .. } => "enable Frame Gen",
            Diagnosis::GpuBound { fix: GpuFix::Resolution, .. } => "lower DLSS or resolution",
            Diagnosis::CpuBound { frame_generation: false, .. } => "Frame Gen; graphics won't help",
            Diagnosis::CpuBound { frame_generation: true, .. } => "close background apps",
        })
    }

    /// A memory problem: the performance panel shows it even when small.
    pub fn is_memory(&self) -> bool {
        matches!(self, Diagnosis::VramFull { .. } | Diagnosis::LowMemory { .. })
    }

    /// Something is wrong, or explains a stutter: what the performance panel
    /// says anything about. That the card, the CPU or the frame cap is the
    /// limit is how every game runs, and the panel's own figures show it.
    pub fn is_problem(&self) -> bool {
        self.alert().is_some()
    }

    /// The alert for the same problem; `None` where nothing is wrong.
    fn alert(&self) -> Option<AlertKind> {
        match self {
            Diagnosis::VramFull { .. } => Some(AlertKind::Vram),
            Diagnosis::LowMemory { shared: false, .. } => Some(AlertKind::Memory),
            Diagnosis::LowMemory { shared: true, .. } => Some(AlertKind::SharedMemory),
            Diagnosis::CompilingShaders { .. } => Some(AlertKind::Shaders),
            Diagnosis::Measuring
            | Diagnosis::IdleSaver { .. }
            | Diagnosis::FrameCap { .. }
            | Diagnosis::GpuBound { .. }
            | Diagnosis::CpuBound { .. }
            | Diagnosis::Fine { .. } => None,
        }
    }

    /// What it is, whatever its figures and the advice are.
    fn kind(&self) -> Kind {
        (std::mem::discriminant(self), matches!(self, Diagnosis::LowMemory { shared: true, .. }))
    }

    /// The colour the limiter is said in.
    pub fn tone(&self) -> Tone {
        match self {
            Diagnosis::Measuring => Tone::Dim,
            Diagnosis::VramFull { .. } | Diagnosis::LowMemory { .. } => Tone::Rgb(super::danger_rgb()),
            Diagnosis::CompilingShaders { .. } => Tone::Fixed,
            Diagnosis::IdleSaver { .. }
            | Diagnosis::FrameCap { .. }
            | Diagnosis::GpuBound { .. }
            | Diagnosis::CpuBound { .. }
            | Diagnosis::Fine { .. } => Tone::Value,
        }
    }
}

type Kind = (std::mem::Discriminant<Diagnosis>, bool);

/// The limiter F9 and F10 name: one that lasts. A memory problem is named
/// after [`SUSTAIN`] and dropped after [`RECOVER`] without it, like its
/// alert; the others take each other's place after [`SETTLE`]. A sample that
/// differs for a moment, or figures that swing around a threshold, change
/// nothing on the screen.
#[derive(Debug)]
struct Steady {
    said: Diagnosis,
    /// What the samples say instead, and since when.
    next: Option<(Kind, Instant)>,
}

impl Steady {
    const NEW: Steady = Steady { said: Diagnosis::Measuring, next: None };

    /// Steps by what a sample at `now` says; what to name.
    fn step(&mut self, now: Instant, seen: Diagnosis) -> Diagnosis {
        if seen.kind() != self.said.kind() {
            let since = self.next.filter(|(kind, _)| *kind == seen.kind()).map_or(now, |(_, since)| since);
            let lasts = match self.said {
                _ if seen.is_memory() => SUSTAIN,
                Diagnosis::Measuring => Duration::ZERO,
                said if said.is_memory() => RECOVER,
                _ => SETTLE,
            };
            if now.duration_since(since) < lasts {
                self.next = Some((seen.kind(), since));
                return self.said;
            }
        }
        *self = Steady { said: seen, next: None };
        seen
    }

    /// No frames were presented: the time is not the limiter's.
    fn pause(&mut self) {
        self.next = None;
    }
}

/// The problems an alert is raised for, highest priority first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertKind {
    Vram = 0,
    Memory = 1,
    SharedMemory = 2,
    Shaders = 3,
}

const KINDS: [AlertKind; 4] = [AlertKind::Vram, AlertKind::Memory, AlertKind::SharedMemory, AlertKind::Shaders];

impl AlertKind {
    fn sustain(self) -> Duration {
        if self == AlertKind::Shaders { SHADERS_SUSTAIN } else { SUSTAIN }
    }
}

/// What raised an alert, with the figures of a sample that had it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cause {
    /// The card's memory.
    Vram { usage: Usage, fix: VramFix },
    /// RAM and pagefile: what could still be committed.
    LowCommit { left: u64 },
    /// The shared GPU memory.
    SharedFull { usage: Usage },
    /// Pipelines queued.
    Shaders { left: u64 },
}

/// Which alerts' problems `s` has, by [`AlertKind`], and their figures.
/// Shader compilation under the startup hold has its own progress bar.
pub fn conditions(s: &AdvisorSample) -> [Option<Cause>; KINDS.len()] {
    let vram = vram_full(s).map(|usage| Cause::Vram { usage, fix: vram_fix(s) });
    // Each cause sustains and recovers independently. A single shared-memory
    // spike must not replace a recovering commit warning or inherit its timer.
    let memory = low_commit(s).map(|left| Cause::LowCommit { left });
    let shared = shared_full(s).map(|usage| Cause::SharedFull { usage });
    let heavy = s.compiling >= FLOOD_COMPILE || (s.compiling >= HEAVY_COMPILE && impaired(s));
    let shaders = (!s.startup && heavy).then_some(Cause::Shaders { left: s.compiling });
    [vram, memory, shared, shaders]
}

/// One alert's problem over time.
#[derive(Debug, Clone, Copy)]
struct Track {
    /// Since when the problem is there, and since when it is gone.
    on_since: Option<Instant>,
    off_since: Option<Instant>,
    cooled_until: Option<Instant>,
    active: bool,
    /// The last sample's cause that had the problem: what the alert says
    /// until it clears, also while it recovers.
    cause: Option<Cause>,
}

impl Track {
    const NEW: Track = Track { on_since: None, off_since: None, cooled_until: None, active: false, cause: None };

    fn step(&mut self, now: Instant, cause: Option<Cause>, sustain: Duration) {
        if self.cooled_until.is_some_and(|until| now < until) {
            return;
        }
        self.cooled_until = None;
        if cause.is_some() {
            self.cause = cause;
            self.off_since = None;
            let since = *self.on_since.get_or_insert(now);
            if !self.active && now.duration_since(since) >= sustain {
                self.active = true;
            }
        } else {
            self.on_since = None;
            if self.active {
                let since = *self.off_since.get_or_insert(now);
                if now.duration_since(since) >= RECOVER {
                    self.active = false;
                    self.off_since = None;
                    self.cooled_until = Some(now + COOLDOWN);
                }
            }
            if !self.active {
                self.cause = None;
            }
        }
    }
}

/// The alerts' state: hysteresis per problem, and the player's choices.
#[derive(Debug)]
pub struct Alerts {
    tracks: [Track; KINDS.len()],
    /// Dismissed with [`DISMISS_KEY`] for this session (`auto`).
    dismissed: bool,
    /// The problems, by [`AlertKind`], [`DISMISS_KEY`] was pressed at in the
    /// banner or in F9: neither says them again this session.
    muted: [bool; KINDS.len()],
    /// The bar hidden with [`DISMISS_KEY`] (`always`).
    bar_hidden: bool,
    /// The alert shown after the last step.
    shown: Option<AlertKind>,
}

impl Default for Alerts {
    fn default() -> Self {
        Self::new()
    }
}

impl Alerts {
    pub const fn new() -> Alerts {
        Alerts {
            tracks: [Track::NEW; KINDS.len()],
            dismissed: false,
            muted: [false; KINDS.len()],
            bar_hidden: false,
            shown: None,
        }
    }

    fn step_sample(&mut self, now: Instant, sample: &AdvisorSample, mode: Mode) {
        self.step(now, conditions(sample), mode);
        // Turning off a feature may itself relieve pressure. While the
        // warning recovers, keep its figures but drop advice to turn it off.
        let vram = &mut self.tracks[AlertKind::Vram as usize];
        if vram.off_since.is_some() && let Some(Cause::Vram { fix, .. }) = &mut vram.cause {
            *fix = vram_fix(sample);
        }
    }

    /// Steps by one sample's [`conditions`] at `now`; the alert to show.
    pub fn step(&mut self, now: Instant, on: [Option<Cause>; KINDS.len()], mode: Mode) -> Option<AlertKind> {
        for (track, (kind, cause)) in self.tracks.iter_mut().zip(KINDS.into_iter().zip(on)) {
            track.step(now, cause, kind.sustain());
        }
        self.shown = match mode {
            Mode::Off => None,
            Mode::Auto if self.dismissed => None,
            Mode::Always if self.bar_hidden => None,
            Mode::Auto | Mode::Always => KINDS.into_iter().find(|&k| self.tracks[k as usize].active && !self.quiet(mode, k)),
        };
        self.shown
    }

    /// No frames were presented: a problem not shown yet starts lasting
    /// again from the next sample, so a pause never counts towards it.
    pub fn pause(&mut self) {
        for track in &mut self.tracks {
            if !track.active {
                track.on_since = None;
                track.off_since = None;
                track.cause = None;
            }
        }
    }

    /// Whether the player wants to hear no more of `kind`.
    fn quiet(&self, mode: Mode, kind: AlertKind) -> bool {
        match mode {
            Mode::Always => self.bar_hidden,
            Mode::Auto | Mode::Off => self.muted[kind as usize],
        }
    }

    /// [`DISMISS_KEY`] was pressed, with F9 naming the problem of `panel`: an
    /// alert shown is dismissed for the session, and so is that problem
    /// (`auto`, and `off` for F9's); the bar and F9's are hidden or shown
    /// again (`always`). Whether the press did anything (else the title keeps
    /// the key).
    pub fn hotkey(&mut self, mode: Mode, panel: Option<AlertKind>) -> bool {
        if mode == Mode::Always {
            self.bar_hidden = !self.bar_hidden;
            if self.bar_hidden {
                self.shown = None;
            }
            return true;
        }
        let banner = self.shown.take();
        self.dismissed |= banner.is_some();
        let mut heard = false;
        for kind in [banner, panel].into_iter().flatten() {
            heard |= !std::mem::replace(&mut self.muted[kind as usize], true);
        }
        heard
    }

    /// The banner for the top of the picture: the alert shown, with what
    /// raised it, else the limiter bar with `always`, else none.
    pub fn banner(&self, mode: Mode, diagnosis: &Diagnosis) -> Option<Panel> {
        match (self.shown, mode) {
            (Some(kind), _) => self.tracks[kind as usize].cause.map(alert_panel),
            (None, Mode::Always) if !self.bar_hidden => Some(bar_panel(diagnosis)),
            _ => None,
        }
    }
}

/// The three lines of an alert: what is wrong, what helps, how to hide it.
pub fn alert_lines(cause: Cause) -> [String; 3] {
    // Query the physical adapter only for a visible VRAM alert.
    let physical = match cause {
        Cause::Vram { .. } => crate::host::host().map_or(0, |h| h.adapter_memory()),
        _ => 0,
    };
    with_hint(alert_lines_for_card(cause, physical), cause, *VRAM_HINT.lock().unwrap_or_else(|e| e.into_inner()))
}

/// What a full card's alert says in place of its keys, for whoever has a key of its own for that ([`set_vram_hint`]). Empty: nobody.
static VRAM_HINT: Mutex<&str> = Mutex::new("");

/// Has the alert of a full card say `hint` in place of its keys.
pub fn set_vram_hint(hint: &'static str) {
    *VRAM_HINT.lock().unwrap_or_else(|e| e.into_inner()) = hint;
}

/// Whether the alert of a full card is on the screen.
pub fn shows_vram() -> bool {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).alerts.shown == Some(AlertKind::Vram)
}

fn with_hint(mut lines: [String; 3], cause: Cause, hint: &str) -> [String; 3] {
    if !hint.is_empty() && matches!(cause, Cause::Vram { .. }) {
        lines[2] = format!("{hint}  |  F10 -> HDR & FX -> Perf Alerts to disable");
    }
    lines
}

fn alert_lines_for_card(cause: Cause, physical: u64) -> [String; 3] {
    const BUDGET_GAP: u64 = 1536 << 20;
    const VRAM_EFFECT: &str = "FPS drops, stutters & slow/blurry textures";
    const MEMORY_EFFECT: &str = "risk of heavy stutters or crash";
    const MEMORY_FIX: &str = "Fix: Close browser/background apps, or free disk space for the Windows page file";
    let (what, fix) = match cause {
        Cause::Vram { usage: u, fix } if physical.saturating_sub(u.budget) >= BUDGET_GAP => {
            // Keep the Windows allowance and card size together within 84 columns.
            let what = format!(
                "VRAM NEARLY FULL ({:.1} / {:.1} GB Windows budget on {:.0} GB card) - stutter risk",
                gb(u.used), gb(u.budget), gb(physical)
            );
            let fix = match fix {
                VramFix::NeuralRendering => "Fix: Lower Texture detail, disable NR or close browser/Discord/OBS/Wallpaper Engine",
                VramFix::RayReconstruction => "Fix: Lower Texture detail, disable RR or close browser/Discord/OBS/Wallpaper Engine",
                VramFix::TextureDetail => "Fix: Lower Texture detail in F10 or close browser/Discord/OBS/Wallpaper Engine",
            };
            (what, fix)
        }
        Cause::Vram { usage: u, fix } => (
            format!("VRAM NEARLY FULL ({:.1} / {:.1} GB) - {VRAM_EFFECT}", gb(u.used), gb(u.budget)),
            match fix {
                VramFix::NeuralRendering => {
                    "Fix: Press F10 -> turn off Neural Rendering, lower Texture detail, or lower DLSS"
                }
                VramFix::RayReconstruction => {
                    "Fix: Press F10 -> lower Texture detail, turn off Ray Reconstruction, or DLSS"
                }
                VramFix::TextureDetail => {
                    "Fix: Press F10 -> lower Texture detail, lower DLSS mode, or lower resolution"
                }
            },
        ),
        Cause::LowCommit { left } => {
            (format!("LOW VIRTUAL MEMORY ({:.1} GB RAM + page file left) - {MEMORY_EFFECT}", gb(left)), MEMORY_FIX)
        }
        Cause::SharedFull { usage } => (
            format!(
                "GPU SHARED MEMORY NEARLY FULL ({:.1} / {:.1} GB) - {MEMORY_EFFECT}",
                gb(usage.used),
                gb(usage.budget)
            ),
            MEMORY_FIX,
        ),
        Cause::Shaders { left } => (
            format!("COMPILING SHADERS ({left} left) - brief stutters or pop-in until done"),
            "Tip: Clears automatically; run Shader Preparation in the launcher to avoid this",
        ),
    };
    [what, fix.to_owned(), format!("{DISMISS_KEY} to dismiss  |  F10 -> HDR & FX -> Perf Alerts to disable")]
}

/// The alert's panel, for the overlay's top ([`super::show_alert`]).
pub(super) fn alert_panel(cause: Cause) -> Panel {
    let first = match cause {
        Cause::Vram { .. } | Cause::LowCommit { .. } | Cause::SharedFull { .. } => Tone::Rgb(super::danger_rgb()),
        Cause::Shaders { .. } => Tone::Rgb(super::warn_rgb()),
    };
    let tones = [first, Tone::Rgb(super::ok_rgb()), Tone::Dim];
    let rows = alert_lines(cause)
        .into_iter()
        .zip(tones)
        .map(|(text, tone)| Row { band: Band::Plain, spans: vec![Span { column: 0, text, tone }] })
        .collect();
    Panel { columns: ALERT_COLUMNS, rows, tabs: Vec::new(), active_tab: 0 }
}

fn bar_panel(diagnosis: &Diagnosis) -> Panel {
    let spans = vec![
        Span { column: 0, text: "Limiter:".into(), tone: Tone::Dim },
        Span { column: BAR_VALUE_AT, text: diagnosis.summary(), tone: diagnosis.tone() },
    ];
    Panel { columns: BAR_COLUMNS, rows: vec![Row { band: Band::Plain, spans }], tabs: Vec::new(), active_tab: 0 }
}

/// The latest diagnosis, the raw sample it came from, and a generation number
/// that changes with its summary.
static LATEST: Mutex<Option<Diagnosis>> = Mutex::new(None);
static LATEST_SAMPLE: Mutex<Option<AdvisorSample>> = Mutex::new(None);
static GENERATION: AtomicU64 = AtomicU64::new(0);
static TELEMETRY_EPOCH: AtomicU64 = AtomicU64::new(0);

/// Latest raw advisor sample (live FPS, GPU busy %, VRAM usage, feature flags)
/// for the Tequila F10 header telemetry strip.
pub(super) fn latest_sample() -> Option<AdvisorSample> {
    *LATEST_SAMPLE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Incremented every advisor tick (at most 2 Hz) while F10 is open so the
/// painted menu refreshes its live telemetry pills without repainting every frame.
pub(super) fn telemetry_epoch() -> u64 {
    TELEMETRY_EPOCH.load(Ordering::Relaxed)
}

fn publish(diagnosis: Option<Diagnosis>) {
    let mut latest = LATEST.lock().unwrap_or_else(|e| e.into_inner());
    // The live busy % alone is no reason to redraw the settings menu on the
    // present thread; the F10 header strip reads latest_sample() off-thread.
    let key = |d: Diagnosis| match d {
        Diagnosis::GpuBound { fix, .. } => Diagnosis::GpuBound { busy: 0.0, fix }.summary(),
        Diagnosis::CpuBound { frame_generation, .. } => Diagnosis::CpuBound { busy: 0.0, frame_generation }.summary(),
        Diagnosis::Fine { .. } => Diagnosis::Fine { busy: 0.0 }.summary(),
        d => d.summary(),
    };
    if latest.map(key) != diagnosis.map(key) {
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
    *latest = diagnosis;
}

/// The latest diagnosis; `None` before the first sample or while nothing
/// watches (`perf_alerts = off` with F9 and F10 closed).
pub fn latest() -> Option<Diagnosis> {
    *LATEST.lock().unwrap_or_else(|e| e.into_inner())
}

/// What F9 names: [`latest`], but for a problem the player dismissed
/// ([`hotkey`]).
pub(super) fn panel_diagnosis() -> Option<Diagnosis> {
    let diagnosis = latest()?;
    let quiet = |kind| STATE.lock().unwrap_or_else(|e| e.into_inner()).alerts.quiet(mode(), kind);
    (!diagnosis.alert().is_some_and(quiet)).then_some(diagnosis)
}

/// Changes whenever [`latest`]'s summary does: the settings menu draws
/// itself again when it moved.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// The settings menu's `Limiter:` row: its text and colour.
pub fn limiter() -> (String, Tone) {
    latest().map_or_else(|| ("measuring...".into(), Tone::Dim), |d| (d.summary(), d.tone()))
}

/// What the alerts' state says for the settings menu; empty with nothing
/// to say.
pub fn status() -> String {
    let state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    match mode() {
        Mode::Auto if state.alerts.dismissed => format!("Alerts dismissed with {DISMISS_KEY} for this session."),
        Mode::Always if state.alerts.bar_hidden => format!("Limiter bar hidden with {DISMISS_KEY}; press it again to show."),
        _ => String::new(),
    }
}

/// The worker's state, shared with [`hotkey`].
struct Shared {
    alerts: Alerts,
    /// The limiter F9 and F10 name.
    limiter: Steady,
    /// The banner given to the overlay last.
    drawn: Option<Panel>,
}

static STATE: Mutex<Shared> = Mutex::new(Shared { alerts: Alerts::new(), limiter: Steady::NEW, drawn: None });

/// [`DISMISS_KEY`] was pressed (`larp_hle`'s gameinput). Whether it did
/// anything; if not the title keeps the key.
pub fn hotkey() -> bool {
    let mode = mode();
    let panel = latest().filter(super::perf::names).and_then(|d| d.alert());
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let banner = state.alerts.shown;
    if !state.alerts.hotkey(mode, panel) {
        return false;
    }
    tracing::info!(?mode, ?banner, ?panel, "performance advisor: {DISMISS_KEY} pressed, alert hidden or shown");
    if state.alerts.shown.is_none() && state.drawn.take().is_some() {
        super::hide_alert();
    }
    true
}

/// Clear session state between tests without changing the configured mode or cap.
#[cfg(test)]
fn reset() {
    let drawn = {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        state.alerts = Alerts::new();
        state.limiter = Steady::NEW;
        state.drawn.take()
    };
    if drawn.is_some() {
        super::hide_alert();
    }
    publish(None);
    *LATEST_SAMPLE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    FRAMES.store(0, Ordering::Relaxed);
}

/// Whether the worker runs (or is being started).
static STARTED: AtomicBool = AtomicBool::new(false);

/// Starts the worker (from the frame line's once-a-second call). A thread
/// that could not be made is tried again at the next call.
pub(crate) fn start() {
    static WARNED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Err(error) = std::thread::Builder::new().name("larp-perf-advisor".into()).spawn(run) {
        STARTED.store(false, Ordering::Release);
        if !WARNED.swap(true, Ordering::Relaxed) {
            tracing::warn!(%error, "performance advisor: no thread yet, no alerts or limiter; trying again");
        }
    }
}

fn run() {
    let mut last = (Instant::now(), FRAMES.load(Ordering::Relaxed));
    let stamped = std::sync::OnceLock::new();
    loop {
        std::thread::sleep(TICK);
        let now = Instant::now();
        let frames = FRAMES.load(Ordering::Relaxed);
        let presented = frames.saturating_sub(last.1);
        let seconds = now.duration_since(last.0).as_secs_f32();
        last = (now, frames);
        let result = std::panic::catch_unwind(|| {
            if presented == 0 {
                // Nothing presented: nothing to draw on, nothing queried.
                let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
                state.alerts.pause();
                state.limiter.pause();
            } else {
                if stamped.get().is_none()
                    && !crate::pipeline::startup_active()
                    && ready_to_stamp(crate::world_drawn_for())
                    && let Some((config, budget, arch)) = current_fit()
                {
                    stamped.get_or_init(|| config.log(budget, arch));
                }
                tick(now, (seconds > 0.0).then(|| presented as f32 / seconds));
            }
        });
        if result.is_err() {
            tracing::warn!("performance advisor: a sample panicked");
        }
    }
}

fn tick(now: Instant, fps: Option<f32>) {
    let mode = mode();
    let watched = super::menu_shown() || super::perf::panel_open();
    if mode == Mode::Off && !watched {
        publish(None);
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        state.alerts.step(now, [None; KINDS.len()], mode);
        // Nobody watches: what is named next starts from then.
        state.limiter = Steady::NEW;
        if state.drawn.take().is_some() {
            super::hide_alert();
        }
        return;
    }
    let sample = gather(fps);
    *LATEST_SAMPLE.lock().unwrap_or_else(|e| e.into_inner()) = Some(sample);
    if super::menu_shown() {
        TELEMETRY_EPOCH.fetch_add(1, Ordering::Relaxed);
    }
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let diagnosis = state.limiter.step(now, diagnose(&sample));
    publish(Some(diagnosis));
    let previous = state.alerts.shown;
    state.alerts.step_sample(now, &sample, mode);
    let banner = state.alerts.banner(mode, &diagnosis);
    if banner == state.drawn {
        return;
    }
    match &banner {
        Some(panel) => super::show_alert(panel.clone()),
        None => super::hide_alert(),
    }
    let shown = state.alerts.shown;
    state.drawn = banner;
    drop(state);
    if let Some(kind) = shown && shown != previous {
        if kind == AlertKind::Vram {
            let config_fit = current_fit().map_or("unknown", |(config, budget, arch)| config.fit(budget, arch));
            tracing::info!(?kind, %config_fit, summary = %diagnosis.summary(), "performance advisor: alert shown");
        } else {
            tracing::info!(?kind, summary = %diagnosis.summary(), "performance advisor: alert shown");
        }
    }
}

/// The figures of one sample: the system's memory queries and the layer's
/// own atomics, on the worker.
fn gather(fps: Option<f32>) -> AdvisorSample {
    let groups = crate::host::host().and_then(|h| h.video_memory_groups());
    let usage = |group: usize| {
        groups.map(|g| Usage { used: g[group][1], budget: g[group][0] }).filter(|u| u.budget > 0)
    };
    let [_, _, _, waiting] = crate::pipeline::host_counts();
    AdvisorSample {
        fps,
        gpu_busy: super::perf::gpu_busy(),
        vram: usage(0),
        shared: usage(1),
        pressure_level: crate::cardmem::pressure_level(),
        // Near the commit limit of the moment is not near the end of the
        // memory while Windows can still make its page file longer.
        commit_left: crate::host::available_commit_headroom()
            .map(|left| if left < LOW_COMMIT { left.saturating_add(super::pagefile::growth()) } else { left }),
        compiling: waiting,
        startup: crate::pipeline::startup_active(),
        cap: Some(FRAME_CAP.load(Ordering::Relaxed)).filter(|&c| c > 0),
        idle_saver: IDLE_SAVER.load(Ordering::Relaxed),
        neural_rendering: crate::dlss::nr::asked(),
        ray_reconstruction: crate::rr::ready() && crate::rr::switching(false),
        frame_generation: crate::dlssfg::generated_each() > 0 || crate::xefg::status().is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    #[test]
    fn config_stamp_waits_for_five_seconds_of_world_rendering() {
        assert!(!ready_to_stamp(None));
        assert!(!ready_to_stamp(Some(Duration::from_millis(4999))));
        assert!(ready_to_stamp(Some(Duration::from_secs(5))));
    }

    #[test]
    fn config_fit_accounts_for_streaming_headroom_and_output() {
        let mut cfg = Config {
            console: Console::SeriesS,
            output: (1920, 1080),
            preset: Some("K".into()),
            ..Default::default()
        };
        assert_eq!(cfg.estimate_gb(), 5.4);
        for budget in [68 * GB / 10, 7 * GB, 72 * GB / 10] {
            assert_eq!(cfg.fit(budget, "ampere"), "fits");
        }
        cfg.rr = true;
        assert_eq!(cfg.fit(7 * GB, "ampere"), "fits");
        assert_eq!(cfg.fit(68 * GB / 10, "ampere"), "tight");
        cfg.fg = 2;
        assert_eq!(cfg.fit(7 * GB, "ampere"), "tight");
        assert_eq!(cfg.fit(145 * GB / 10, "ada"), "fits");
        cfg.warp = true;
        assert_eq!(cfg.estimate_gb(), 7.0);
        assert_eq!(cfg.fit(7 * GB, "ampere"), "over");
        assert_eq!(cfg.fit(7 * GB + 1, "ampere"), "tight");
        assert_eq!(cfg.fit(101 * GB / 10, "ampere"), "fits");
        assert_eq!(cfg.fit(145 * GB / 10, "ada"), "fits");

        let mut x = Config { console: Console::SeriesX, output: (2560, 1440), ..Default::default() };
        assert_eq!(x.estimate_gb(), 6.2);
        assert_eq!(x.fit(7 * GB, "ampere"), "fits");
        x.output = (3840, 2160);
        assert_eq!(x.estimate_gb(), 6.8);
        assert_eq!(x.fit(7 * GB, "ampere"), "tight");
        x.neural = true;
        for (fg, estimate) in [(1, 7.6), (2, 8.05), (3, 8.2), (4, 8.35)] {
            x.fg = fg;
            assert_eq!(x.estimate_gb(), estimate);
        }
    }

    #[test]
    fn adapter_families_and_heavy_presets_are_separate_from_memory_cost() {
        for (name, arch) in [
            ("NVIDIA GeForce RTX 2080 Ti", "turing"),
            ("NVIDIA TITAN RTX", "turing"),
            ("GeForce GTX 1660 SUPER", "turing"),
            ("NVIDIA GeForce RTX 3070 Laptop GPU", "ampere"),
            ("GeForce RTX 4070", "ada"),
            ("geforce rtx5090", "blackwell"),
            ("NVIDIA RTX A4000", "ampere"),
            ("NVIDIA RTX 5000 Ada Generation", "ada"),
            ("NVIDIA RTX PRO 6000 Blackwell Workstation Edition", "blackwell"),
            ("AMD Radeon RX 6800 XT", "rdna2"),
            ("AMD Radeon RX 640", "unknown"),
            ("Radeon RX 640 4GB", "unknown"),
            ("Radeon RX 790", "unknown"),
            ("Radeon RX 90700", "unknown"),
            ("Radeon RX7900XTX", "rdna3"),
            ("AMD Radeon RX 7900 XTX", "rdna3"),
            ("AMD Radeon RX 9070 XT", "rdna4"),
            ("Intel(R) Arc(TM) A770 Graphics", "arc"),
            ("Intel Arc B580", "arc"),
            ("Microsoft Basic Display Adapter", "unknown"),
        ] {
            assert_eq!(architecture(name), arch, "{name}");
            let mut cfg = Config::default();
            let base = cfg.estimate_gb();
            for preset in ["K", "L", "M"] {
                cfg.preset = Some(preset.into());
                let heavy = preset != "K" && matches!(arch, "turing" | "ampere");
                assert_eq!(cfg.heavy_preset(arch), heavy);
                assert_eq!(cfg.fit(101 * GB / 10, arch), if heavy { "tight" } else { "fits" });
                assert_eq!(cfg.fit(5 * GB, arch), "over");
                assert_eq!(cfg.estimate_gb(), base);
                cfg.rr = true;
                assert!(!cfg.heavy_preset(arch));
                assert_eq!(cfg.fit(101 * GB / 10, arch), "fits");
                cfg.rr = false;
            }
        }
    }

    fn usage(used: u64, budget: u64) -> Option<Usage> {
        Some(Usage { used, budget })
    }

    /// A healthy GPU-bound frame on a 16 GB card with plenty of RAM.
    fn healthy() -> AdvisorSample {
        AdvisorSample {
            fps: Some(55.0),
            gpu_busy: Some(97.0),
            vram: usage(9 * GB, 15 * GB),
            shared: usage(GB / 2, 16 * GB),
            pressure_level: 0,
            commit_left: Some(20 * GB),
            compiling: 0,
            startup: false,
            cap: None,
            idle_saver: false,
            neural_rendering: false,
            ray_reconstruction: false,
            frame_generation: true,
        }
    }

    /// Steady at a 60 FPS cap, the GPU half busy.
    fn capped() -> AdvisorSample {
        AdvisorSample { cap: Some(60), fps: Some(60.0), gpu_busy: Some(50.0), ..healthy() }
    }

    /// The card past its budget.
    fn spilling() -> AdvisorSample {
        AdvisorSample { vram: usage(16 * GB, 15 * GB), ..healthy() }
    }

    /// Which alerts' problems `s` has.
    fn on(s: &AdvisorSample) -> [bool; KINDS.len()] {
        conditions(s).map(|c| c.is_some())
    }

    /// Causes for the problems `on` names, as a sample would give.
    fn causes(on: [bool; KINDS.len()]) -> [Option<Cause>; KINDS.len()] {
        let [vram, memory, shared, shaders] = on;
        [
            vram.then_some(Cause::Vram { usage: Usage { used: 16 * GB, budget: 15 * GB }, fix: VramFix::TextureDetail }),
            memory.then_some(Cause::LowCommit { left: GB }),
            shared.then_some(Cause::SharedFull { usage: Usage { used: 17 * GB, budget: 16 * GB } }),
            shaders.then_some(Cause::Shaders { left: 50 }),
        ]
    }

    #[test]
    fn diagnose_names_every_limiter_in_priority_order() {
        let s = healthy();
        assert_eq!(diagnose(&s), Diagnosis::GpuBound { busy: 97.0, fix: GpuFix::Resolution });
        let nr = AdvisorSample { neural_rendering: true, ..s };
        assert_eq!(diagnose(&nr), Diagnosis::GpuBound { busy: 97.0, fix: GpuFix::NeuralRendering });
        let no_fg = AdvisorSample { frame_generation: false, ..s };
        assert_eq!(diagnose(&no_fg), Diagnosis::GpuBound { busy: 97.0, fix: GpuFix::FrameGeneration });
        let cpu = AdvisorSample { gpu_busy: Some(54.0), fps: Some(31.0), frame_generation: false, ..s };
        assert_eq!(diagnose(&cpu), Diagnosis::CpuBound { busy: 54.0, frame_generation: false });
        assert!(diagnose(&cpu).summary().contains("enable Frame Gen"));
        let cpu_fg = AdvisorSample { frame_generation: true, ..cpu };
        assert!(diagnose(&cpu_fg).summary().contains("close background apps"));
        // A card that waits a little, or frames that come fast: no problem.
        assert_eq!(diagnose(&AdvisorSample { gpu_busy: Some(78.0), ..cpu }), Diagnosis::Fine { busy: 78.0 });
        assert_eq!(diagnose(&AdvisorSample { fps: Some(92.0), ..cpu }), Diagnosis::Fine { busy: 54.0 });
        let capped = AdvisorSample { cap: Some(60), fps: Some(59.4), gpu_busy: Some(40.0), ..s };
        assert_eq!(diagnose(&capped), Diagnosis::FrameCap { cap: 60 });
        let capped_25 = AdvisorSample { cap: Some(25), fps: Some(25.0), ..capped };
        assert!(!impaired(&capped_25));
        assert_eq!(diagnose(&capped_25), Diagnosis::FrameCap { cap: 25 });
        // Paused and left alone, the native way runs at five frames a second:
        // that is no cap to raise. Above it only what is wrong is named.
        let idle = AdvisorSample { idle_saver: true, cap: Some(5), fps: Some(5.0), ..capped };
        assert_eq!(diagnose(&idle), Diagnosis::IdleSaver { cap: 5 });
        assert_eq!(diagnose(&AdvisorSample { fps: None, gpu_busy: None, ..idle }), Diagnosis::IdleSaver { cap: 5 });
        assert_eq!(diagnose(&AdvisorSample { compiling: 10, ..idle }), Diagnosis::CompilingShaders { left: 10 });
        assert_eq!(diagnose(&AdvisorSample { idle_saver: false, ..idle }), Diagnosis::FrameCap { cap: 5 });
        let under_cap = AdvisorSample { cap: Some(60), fps: Some(50.0), ..s };
        assert!(matches!(diagnose(&under_cap), Diagnosis::GpuBound { .. }));
        // Ten pipelines are the limiter even at the cap; four only below it.
        let compiling = AdvisorSample { compiling: 10, ..capped };
        assert_eq!(diagnose(&compiling), Diagnosis::CompilingShaders { left: 10 });
        assert_eq!(diagnose(&AdvisorSample { compiling: 4, ..capped }), Diagnosis::FrameCap { cap: 60 });
        let dipping = AdvisorSample { compiling: 4, fps: Some(40.0), ..capped };
        assert_eq!(diagnose(&dipping), Diagnosis::CompilingShaders { left: 4 });
        let shared = AdvisorSample { shared: usage(17 * GB, 16 * GB), ..compiling };
        assert_eq!(diagnose(&shared), Diagnosis::LowMemory { left: 0, shared: true });
        let commit = AdvisorSample { commit_left: Some(GB + GB / 2), ..shared };
        assert_eq!(diagnose(&commit), Diagnosis::LowMemory { left: GB + GB / 2, shared: false });
        // Past its budget the card spills whatever the frame rate.
        let vram = AdvisorSample { vram: usage(15 * GB + 1, 15 * GB), ..commit };
        assert_eq!(
            diagnose(&vram),
            Diagnosis::VramFull { usage: Usage { used: 15 * GB + 1, budget: 15 * GB }, fix: VramFix::TextureDetail }
        );
        // Textures thinned on a card with 6 of 15 GB free are not its doing.
        for pressure_level in 1..=4 {
            let pressure = AdvisorSample { pressure_level, ..s };
            assert!(matches!(diagnose(&pressure), Diagnosis::GpuBound { .. }), "{pressure_level}");
        }
        let unknown = AdvisorSample { gpu_busy: None, ..s };
        assert_eq!(diagnose(&unknown), Diagnosis::Measuring);
        let nan = AdvisorSample { gpu_busy: Some(f32::NAN), ..s };
        assert_eq!(diagnose(&nan), Diagnosis::Measuring);
    }

    #[test]
    fn thresholds_sit_where_the_design_puts_them() {
        let s = healthy();
        let full = |s: &AdvisorSample| vram_full(s).is_some();
        for fps in [Some(20.0), Some(60.0), None] {
            // Past the budget the card is full, at it not yet: the layer
            // keeps a card in use to just under it on purpose.
            assert!(full(&AdvisorSample { vram: usage(100 * GB + 1, 100 * GB), fps, ..s }));
            assert!(!full(&AdvisorSample { vram: usage(100 * GB, 100 * GB), fps, ..s }));
            // From 97% with near textures thinned as well.
            let at = AdvisorSample { pressure_level: 2, vram: usage(97 * GB, 100 * GB), fps, ..s };
            assert!(full(&at));
            assert!(!full(&AdvisorSample { pressure_level: 1, ..at }));
            assert!(!full(&AdvisorSample { pressure_level: 4, vram: usage(97 * GB - 1, 100 * GB), ..at }));
        }
        // Capped, the frames suffer under 90% of the cap.
        assert!(impaired(&AdvisorSample { cap: Some(60), fps: Some(53.9), ..s }));
        assert!(!impaired(&AdvisorSample { cap: Some(60), fps: Some(54.0), ..s }));
        assert!(!impaired(&AdvisorSample { cap: Some(30), fps: Some(30.0), ..s }));
        // Under 2 GB of commit headroom is low.
        assert!(low_commit(&AdvisorSample { commit_left: Some(2 * GB - 1), ..s }).is_some());
        assert!(low_commit(&AdvisorSample { commit_left: Some(2 * GB), ..s }).is_none());
        assert!(low_commit(&AdvisorSample { commit_left: None, ..s }).is_none());
        // Past the shared budget is full; unknown is never full.
        assert!(shared_full(&AdvisorSample { shared: usage(10 * GB + 1, 10 * GB), ..s }).is_some());
        assert!(shared_full(&AdvisorSample { shared: usage(10 * GB, 10 * GB), ..s }).is_none());
        assert!(shared_full(&AdvisorSample { shared: None, ..s }).is_none());
        // Heavy compilation: twenty pipelines, or ten while the frames
        // suffer, out of the startup hold.
        assert_eq!(on(&AdvisorSample { compiling: 20, ..s }), [false, false, false, true]);
        assert_eq!(on(&AdvisorSample { compiling: 19, ..s }), [false; KINDS.len()]);
        assert_eq!(on(&AdvisorSample { compiling: 10, fps: Some(30.0), ..s }), [false, false, false, true]);
        assert_eq!(on(&AdvisorSample { compiling: 9, fps: Some(30.0), ..s }), [false; KINDS.len()]);
        assert_eq!(on(&AdvisorSample { compiling: 500, startup: true, ..s }), [false; KINDS.len()]);
        // GPU-bound from 85% busy; CPU-bound under 60%, while frames suffer.
        let at = |busy, fps| diagnose(&AdvisorSample { gpu_busy: Some(busy), fps: Some(fps), ..s });
        assert!(matches!(at(85.0, 30.0), Diagnosis::GpuBound { .. }));
        assert!(matches!(at(84.9, 30.0), Diagnosis::Fine { .. }));
        assert!(matches!(at(60.0, 30.0), Diagnosis::Fine { .. }));
        assert!(matches!(at(59.9, 44.9), Diagnosis::CpuBound { .. }));
        assert!(matches!(at(59.9, 45.0), Diagnosis::Fine { .. }));
    }

    #[test]
    fn a_limiter_has_to_last_before_it_is_named() {
        let t0 = Instant::now();
        let at = |n: u32| t0 + TICK * n;
        let gpu = diagnose(&healthy());
        let fine = Diagnosis::Fine { busy: 80.0 };
        let vram = diagnose(&spilling());
        let low = Diagnosis::LowMemory { left: GB, shared: false };
        let mut steady = Steady::NEW;
        // The first is named at once, with its latest figures from then on.
        assert_eq!(steady.step(at(0), gpu), gpu);
        let busier = Diagnosis::GpuBound { busy: 99.0, fix: GpuFix::Resolution };
        assert_eq!(steady.step(at(1), busier), busier);
        // One sample past the budget, or a busy share that swings around a
        // threshold for as long as it likes, changes nothing.
        for n in 2..60 {
            let seen = if n % 4 == 0 { vram } else if n % 2 == 0 { fine } else { gpu };
            assert_eq!(steady.step(at(n), seen).kind(), gpu.kind(), "tick {n}");
        }
        assert_eq!(steady.step(at(60), gpu), gpu);
        // Full for five seconds, it is named; two of another limiter are enough.
        assert!((61..71).all(|n| steady.step(at(n), vram) == gpu));
        assert_eq!(steady.step(at(71), vram), vram);
        // Another memory problem has to last just as long.
        assert!((72..82).all(|n| steady.step(at(n), low) == vram));
        assert_eq!(steady.step(at(82), low), low);
        // Solved, it goes after three seconds.
        assert!((83..89).all(|n| steady.step(at(n), gpu) == low));
        assert_eq!(steady.step(at(89), gpu), gpu);
        assert!((90..94).all(|n| steady.step(at(n), fine) == gpu));
        assert_eq!(steady.step(at(94), fine), fine);
        // The time without frames is not the problem's.
        for n in 95..104 {
            steady.step(at(n), vram);
        }
        steady.pause();
        assert_eq!(steady.step(at(200), vram), fine);
        assert_eq!(steady.step(at(210), vram), vram);
        // Nor is a memory problem named at the first sample.
        let mut steady = Steady::NEW;
        assert_eq!(steady.step(at(0), vram), Diagnosis::Measuring);
        assert_eq!(steady.step(at(10), vram), vram);
    }

    #[test]
    fn only_problems_are_for_the_performance_panel() {
        let s = healthy();
        let quiet = [
            s,
            capped(),
            AdvisorSample { gpu_busy: None, ..s },
            AdvisorSample { gpu_busy: Some(76.0), fps: Some(29.0), ..s },
            AdvisorSample { gpu_busy: Some(40.0), fps: Some(29.0), ..s },
            AdvisorSample { pressure_level: 4, ..s },
        ];
        for sample in quiet {
            let d = diagnose(&sample);
            assert!(!d.is_problem() && !d.is_memory(), "{d:?}");
        }
        for sample in [
            spilling(),
            AdvisorSample { commit_left: Some(GB), ..s },
            AdvisorSample { shared: usage(17 * GB, 16 * GB), ..s },
        ] {
            let d = diagnose(&sample);
            assert!(d.is_problem() && d.is_memory(), "{d:?}");
        }
        let d = diagnose(&AdvisorSample { compiling: 50, ..s });
        assert!(d.is_problem() && !d.is_memory());
    }

    #[test]
    fn healthy_cpu_gpu_and_capped_frames_never_raise_an_alert() {
        let s = healthy();
        for sample in [
            s,
            AdvisorSample { gpu_busy: Some(30.0), ..s },
            AdvisorSample { cap: Some(30), fps: Some(30.0), ..s },
            AdvisorSample { compiling: 5, ..s },
            AdvisorSample { compiling: 15, ..s },
            AdvisorSample { pressure_level: 4, fps: Some(28.0), ..s },
        ] {
            assert_eq!(on(&sample), [false; KINDS.len()], "{sample:?}");
            let mut alerts = Alerts::default();
            let t0 = Instant::now();
            for n in 0..60 {
                for mode in [Mode::Auto, Mode::Always] {
                    assert_eq!(alerts.step(t0 + TICK * n, conditions(&sample), mode), None);
                }
            }
        }
    }

    #[test]
    fn a_dip_below_the_cap_does_not_make_an_8_gb_card_full() {
        let budget = 71 * GB / 10;
        let dip = AdvisorSample { cap: Some(30), fps: Some(26.5), vram: usage(69 * GB / 10, budget), ..healthy() };
        assert!(impaired(&dip));
        for sample in [
            dip,
            AdvisorSample { pressure_level: 1, ..dip },
            AdvisorSample { vram: usage(7 * GB, budget), ..dip },
        ] {
            assert!(!matches!(diagnose(&sample), Diagnosis::VramFull { .. }), "{sample:?}");
            assert_eq!(on(&sample), [false; KINDS.len()], "{sample:?}");
        }
        for fps in [Some(30.0), Some(26.5), None] {
            assert!(vram_full(&AdvisorSample { fps, pressure_level: 2, ..dip }).is_some());
            assert!(vram_full(&AdvisorSample { fps, vram: usage(budget + 1, budget), ..dip }).is_some());
        }
    }

    #[test]
    fn steady_capped_frames_with_a_full_card_or_a_few_pipelines_stay_fps_cap() {
        let s = capped();
        let mut cases = Vec::new();
        for pressure_level in [0, 1] {
            // 96% of the budget, and right at it.
            for used in [(14.4 * GB as f64) as u64, 15 * GB] {
                cases.push(AdvisorSample { vram: usage(used, 15 * GB), pressure_level, ..s });
            }
        }
        for compiling in [1, 2, 3] {
            cases.push(AdvisorSample { compiling, ..s });
            cases.push(AdvisorSample { compiling, vram: usage((14.4 * GB as f64) as u64, 15 * GB), ..s });
        }
        for sample in cases {
            assert_eq!(diagnose(&sample), Diagnosis::FrameCap { cap: 60 }, "{sample:?}");
            assert_eq!(on(&sample), [false; KINDS.len()], "{sample:?}");
            let mut alerts = Alerts::default();
            let t0 = Instant::now();
            for n in 0..60 {
                assert_eq!(alerts.step(t0 + TICK * n, conditions(&sample), Mode::Auto), None, "{sample:?}");
            }
        }
        // At 98%, near textures thinned as well, it is a problem.
        let squeezed = AdvisorSample { vram: usage(147 * GB / 10, 15 * GB), pressure_level: 2, ..s };
        assert!(matches!(diagnose(&squeezed), Diagnosis::VramFull { .. }));
        assert_eq!(on(&squeezed), [true, false, false, false]);
    }

    /// Steps `alerts` every tick from `from` for `ticks`, `on` throughout.
    fn run(alerts: &mut Alerts, from: Instant, ticks: u32, on: [bool; KINDS.len()], mode: Mode) -> Vec<Option<AlertKind>> {
        (0..ticks).map(|n| alerts.step(from + TICK * n, causes(on), mode)).collect()
    }

    #[test]
    fn an_alert_shows_after_five_sustained_seconds_and_clears_after_three() {
        let t0 = Instant::now();
        let mut alerts = Alerts::default();
        let vram = [true, false, false, false];
        let shown = run(&mut alerts, t0, 11, vram, Mode::Auto);
        // Ten ticks (4.5 s) shown nothing; the eleventh, at 5 s, the alert.
        assert!(shown[..10].iter().all(Option::is_none));
        assert_eq!(shown[10], Some(AlertKind::Vram));
        // Recovery: still shown for less than three seconds without it.
        let t1 = t0 + TICK * 11;
        let shown = run(&mut alerts, t1, 7, [false; KINDS.len()], Mode::Auto);
        assert!(shown[..6].iter().all(|s| *s == Some(AlertKind::Vram)), "{shown:?}");
        assert_eq!(shown[6], None);
        assert!(alerts.tracks.iter().all(|t| t.cause.is_none()));
    }

    #[test]
    fn recovered_alert_waits_out_cooldown_then_sustains_again_even_after_pause() {
        let full = spilling();
        let t0 = Instant::now();
        let recovering = t0 + SUSTAIN + TICK;
        let cleared = recovering + RECOVER;
        let until = cleared + Duration::from_secs(180);
        for mode in [Mode::Auto, Mode::Always] {
            let mut alerts = Alerts::default();
            assert_eq!(alerts.step(t0, conditions(&full), mode), None);
            assert_eq!(alerts.step(t0 + SUSTAIN, conditions(&full), mode), Some(AlertKind::Vram));
            assert_eq!(alerts.step(recovering, conditions(&healthy()), mode), Some(AlertKind::Vram));
            assert_eq!(alerts.step(cleared, conditions(&healthy()), mode), None);
            alerts.pause();
            for now in [cleared + TICK, cleared + TICK + SUSTAIN, until - TICK] {
                assert_eq!(alerts.step(now, conditions(&full), mode), None);
                assert_eq!(alerts.tracks[AlertKind::Vram as usize].on_since, None);
            }
            let diagnosis = diagnose(&full);
            assert!(matches!(diagnosis, Diagnosis::VramFull { .. }));
            if mode == Mode::Always {
                let bar = alerts.banner(mode, &diagnosis).unwrap();
                assert_eq!(bar.rows[0].spans[1].text, diagnosis.summary());
            } else {
                assert_eq!(alerts.banner(mode, &diagnosis), None);
            }
            assert_eq!(alerts.step(until, conditions(&full), mode), None);
            assert_eq!(alerts.step(until + SUSTAIN - TICK, conditions(&full), mode), None);
            assert_eq!(alerts.step(until + SUSTAIN, conditions(&full), mode), Some(AlertKind::Vram));
        }
    }

    #[test]
    fn another_kind_can_alert_during_vram_cooldown() {
        let mut alerts = Alerts::default();
        let t0 = Instant::now();
        run(&mut alerts, t0, 11, [true, false, false, false], Mode::Auto);
        run(&mut alerts, t0 + TICK * 11, 7, [false; KINDS.len()], Mode::Auto);
        let shown = run(&mut alerts, t0 + TICK * 18, 11, [true, true, false, false], Mode::Auto);
        assert_eq!(shown[10], Some(AlertKind::Memory));
    }

    #[test]
    fn a_recovering_alert_keeps_saying_what_raised_it() {
        let t0 = Instant::now();
        let mut alerts = Alerts::default();
        // RAM and pagefile run low; the shared GPU memory is fine.
        let low = AdvisorSample { commit_left: Some((1.4 * GB as f64) as u64), ..healthy() };
        for n in 0..11 {
            alerts.step(t0 + TICK * n, conditions(&low), Mode::Auto);
        }
        assert_eq!(alerts.shown, Some(AlertKind::Memory));
        let said = alerts.banner(Mode::Auto, &diagnose(&low)).unwrap().rows[0].spans[0].text.clone();
        assert!(said.starts_with("LOW VIRTUAL MEMORY (1.4 GB RAM + page file left)"), "{said}");
        // Solved: while the alert clears it says the same, never something
        // made of the healthy sample's figures.
        let fine = healthy();
        for n in 11..17 {
            assert_eq!(alerts.step(t0 + TICK * n, conditions(&fine), Mode::Auto), Some(AlertKind::Memory));
            let banner = alerts.banner(Mode::Auto, &diagnose(&fine)).unwrap();
            assert_eq!(banner.rows[0].spans[0].text, said);
        }
        assert_eq!(alerts.step(t0 + TICK * 17, conditions(&fine), Mode::Auto), None);
        // A cause that holds again replaces the figures it says.
        let lower = AdvisorSample { commit_left: Some(GB / 2), ..healthy() };
        let mut alerts = Alerts::default();
        for n in 0..11 {
            alerts.step(t0 + TICK * n, conditions(&low), Mode::Auto);
        }
        alerts.step(t0 + TICK * 11, conditions(&lower), Mode::Auto);
        let banner = alerts.banner(Mode::Auto, &diagnose(&lower)).unwrap();
        assert!(banner.rows[0].spans[0].text.starts_with("LOW VIRTUAL MEMORY (0.5 GB"));
    }

    #[test]
    fn a_new_memory_cause_must_sustain_while_the_previous_one_recovers() {
        let mut alerts = Alerts::default();
        let t0 = Instant::now();
        let low = AdvisorSample { commit_left: Some(GB), ..healthy() };
        let shared = AdvisorSample { shared: usage(17 * GB, 16 * GB), commit_left: None, ..healthy() };
        for n in 0..11 {
            alerts.step(t0 + TICK * n, conditions(&low), Mode::Auto);
        }
        for n in 11..=21 {
            let expected = match n {
                11..=16 => Some(AlertKind::Memory),
                17..=20 => None,
                _ => Some(AlertKind::SharedMemory),
            };
            assert_eq!(alerts.step(t0 + TICK * n, conditions(&shared), Mode::Auto), expected);
        }
        let banner = alerts.banner(Mode::Auto, &diagnose(&shared));
        alerts.step(t0 + TICK * 22, conditions(&healthy()), Mode::Auto);
        assert_eq!(alerts.banner(Mode::Auto, &diagnose(&healthy())), banner);
    }

    #[test]
    fn an_alert_outlives_a_failed_vram_reading_with_its_figures_and_the_current_advice() {
        let mut alerts = Alerts::default();
        let t0 = Instant::now();
        let full = AdvisorSample { neural_rendering: true, ..spilling() };
        for n in 0..11 {
            alerts.step_sample(t0 + TICK * n, &full, Mode::Auto);
        }
        let cause = |alerts: &Alerts| alerts.tracks[AlertKind::Vram as usize].cause;
        let usage = full.vram.unwrap();
        assert_eq!(cause(&alerts), Some(Cause::Vram { usage, fix: VramFix::NeuralRendering }));
        // Turned off meanwhile, it is no longer what to turn off.
        for n in 11..17 {
            let sample = AdvisorSample { vram: None, ..healthy() };
            alerts.step_sample(t0 + TICK * n, &sample, Mode::Auto);
            assert_eq!(alerts.shown, Some(AlertKind::Vram));
            assert_eq!(cause(&alerts), Some(Cause::Vram { usage, fix: VramFix::TextureDetail }));
        }
    }

    #[test]
    fn without_figures_from_dxgi_nothing_is_called_full() {
        for pressure_level in [0, 2, 4] {
            let s = AdvisorSample { vram: None, shared: None, pressure_level, fps: Some(10.0), ..healthy() };
            assert!(matches!(diagnose(&s), Diagnosis::GpuBound { .. }));
            assert_eq!(on(&s), [false; KINDS.len()]);
        }
    }

    #[test]
    fn heavy_shader_compilation_shows_after_three_seconds() {
        let t0 = Instant::now();
        let mut alerts = Alerts::default();
        let shown = run(&mut alerts, t0, 7, [false, false, false, true], Mode::Auto);
        assert!(shown[..6].iter().all(Option::is_none));
        assert_eq!(shown[6], Some(AlertKind::Shaders));
    }

    #[test]
    fn a_pause_in_presenting_never_counts_towards_an_alert() {
        let t0 = Instant::now();
        let mut alerts = Alerts::default();
        run(&mut alerts, t0, 9, [true, false, false, false], Mode::Auto);
        alerts.pause();
        // Seconds later the problem has to last its five seconds again.
        let shown = run(&mut alerts, t0 + TICK * 30, 11, [true, false, false, false], Mode::Auto);
        assert!(shown[..10].iter().all(Option::is_none), "{shown:?}");
        assert_eq!(shown[10], Some(AlertKind::Vram));
        // A shown alert stays through a pause.
        alerts.pause();
        assert_eq!(alerts.step(t0 + TICK * 60, causes([true, false, false, false]), Mode::Auto), Some(AlertKind::Vram));
    }

    #[test]
    fn one_sample_spikes_never_flicker() {
        let t0 = Instant::now();
        let mut alerts = Alerts::default();
        // A spike every other tick never lasts: nothing shows.
        for n in 0..100 {
            let on = [n % 2 == 0, n % 3 == 0, false, n % 2 == 1];
            assert_eq!(alerts.step(t0 + TICK * n, causes(on), Mode::Auto), None, "tick {n}");
        }
        // Shown, a single calm sample in the problem does not clear it.
        let t1 = t0 + TICK * 100;
        let mut alerts = Alerts::default();
        run(&mut alerts, t1, 11, [true, false, false, false], Mode::Auto);
        for n in 11..60 {
            let on = [n % 4 != 0, false, false, false];
            assert_eq!(alerts.step(t1 + TICK * n, causes(on), Mode::Auto), Some(AlertKind::Vram), "tick {n}");
        }
    }

    #[test]
    fn the_highest_priority_active_alert_shows() {
        let t0 = Instant::now();
        let mut alerts = Alerts::default();
        // Shaders first, then the card's memory joins and outlasts it.
        run(&mut alerts, t0, 7, [false, false, false, true], Mode::Auto);
        let shown = run(&mut alerts, t0 + TICK * 7, 11, [true, false, false, true], Mode::Auto);
        assert_eq!(shown[0], Some(AlertKind::Shaders));
        assert_eq!(shown[10], Some(AlertKind::Vram));
    }

    #[test]
    fn dismissing_hides_alerts_for_the_session_in_auto() {
        let t0 = Instant::now();
        let mut alerts = Alerts::default();
        // Nothing shown: the key is the title's.
        assert!(!alerts.hotkey(Mode::Auto, None));
        run(&mut alerts, t0, 11, [true, false, false, false], Mode::Auto);
        assert_eq!(alerts.shown, Some(AlertKind::Vram));
        assert!(alerts.hotkey(Mode::Auto, None));
        assert_eq!(alerts.shown, None);
        // Not again this session, whatever comes.
        let shown = run(&mut alerts, t0 + TICK * 11, 40, [true, true, true, true], Mode::Auto);
        assert!(shown.iter().all(Option::is_none));
        assert!(!alerts.hotkey(Mode::Auto, None));
        assert!(!alerts.hotkey(Mode::Off, None));
    }

    #[test]
    fn the_key_dismisses_what_f9_says_too() {
        let t0 = Instant::now();
        let vram = Some(AlertKind::Vram);
        // The banner and F9 say the same: one press is enough for both, and
        // F9 still tells of another problem.
        let mut alerts = Alerts::default();
        run(&mut alerts, t0, 11, [true, false, false, false], Mode::Auto);
        assert!(!alerts.quiet(Mode::Auto, AlertKind::Vram));
        assert!(alerts.hotkey(Mode::Auto, vram));
        assert!(alerts.quiet(Mode::Auto, AlertKind::Vram) && !alerts.quiet(Mode::Auto, AlertKind::Memory));
        assert!(!alerts.hotkey(Mode::Auto, vram), "nothing is left to dismiss");
        // F9 without a banner (its cooldown, or `off`): the press counts, and
        // no banner comes for that problem later. Another one's still does.
        for mode in [Mode::Auto, Mode::Off] {
            let mut alerts = Alerts::default();
            assert!(alerts.hotkey(mode, vram), "{mode:?}");
            assert!(alerts.quiet(mode, AlertKind::Vram));
            let shown = run(&mut alerts, t0, 20, [true, false, false, false], Mode::Auto);
            assert!(shown.iter().all(Option::is_none), "{shown:?}");
            let shown = run(&mut alerts, t0 + TICK * 20, 11, [true, true, false, false], Mode::Auto);
            assert_eq!(shown[10], Some(AlertKind::Memory));
        }
        // `always`: F9 follows the bar.
        let mut alerts = Alerts::default();
        assert!(alerts.hotkey(Mode::Always, vram) && alerts.quiet(Mode::Always, AlertKind::Vram));
        assert!(alerts.hotkey(Mode::Always, None) && !alerts.quiet(Mode::Always, AlertKind::Vram));
    }

    #[test]
    fn a_diagnosis_is_a_problem_when_there_is_an_alert_for_it() {
        let over = Usage { used: 16 * GB, budget: 15 * GB };
        for (d, kind) in [
            (Diagnosis::VramFull { usage: over, fix: VramFix::TextureDetail }, Some(AlertKind::Vram)),
            (Diagnosis::LowMemory { left: GB, shared: false }, Some(AlertKind::Memory)),
            (Diagnosis::LowMemory { left: 0, shared: true }, Some(AlertKind::SharedMemory)),
            (Diagnosis::CompilingShaders { left: 42 }, Some(AlertKind::Shaders)),
            (Diagnosis::Measuring, None),
            (Diagnosis::IdleSaver { cap: 5 }, None),
            (Diagnosis::FrameCap { cap: 60 }, None),
            (Diagnosis::GpuBound { busy: 99.0, fix: GpuFix::Resolution }, None),
            (Diagnosis::CpuBound { busy: 40.0, frame_generation: false }, None),
            (Diagnosis::Fine { busy: 78.0 }, None),
        ] {
            assert_eq!(d.alert(), kind, "{d:?}");
            assert_eq!(d.is_problem(), kind.is_some(), "{d:?}");
        }
    }

    #[test]
    fn always_shows_the_bar_and_the_key_toggles_it() {
        let s = healthy();
        let d = diagnose(&s);
        let mut alerts = Alerts::default();
        let t0 = Instant::now();
        alerts.step(t0, conditions(&s), Mode::Always);
        let bar = alerts.banner(Mode::Always, &d).expect("the bar");
        assert_eq!(bar.rows.len(), 1);
        assert_eq!(bar.rows[0].spans[0].text, "Limiter:");
        assert_eq!(bar.rows[0].spans[1].text, d.summary());
        assert_eq!(alerts.banner(Mode::Auto, &d), None);
        assert_eq!(alerts.banner(Mode::Off, &d), None);
        assert!(alerts.hotkey(Mode::Always, None));
        assert_eq!(alerts.banner(Mode::Always, &d), None);
        // Hidden, alerts stay hidden too.
        let full = spilling();
        let shown: Vec<_> = (0..20).map(|n| alerts.step(t0 + TICK * n, conditions(&full), Mode::Always)).collect();
        assert!(shown.iter().all(Option::is_none));
        assert!(alerts.hotkey(Mode::Always, None));
        // Shown again, the alert takes the bar's place.
        assert_eq!(alerts.step(t0 + TICK * 20, conditions(&full), Mode::Always), Some(AlertKind::Vram));
        let banner = alerts.banner(Mode::Always, &diagnose(&full)).unwrap();
        assert_eq!(banner.rows.len(), 3);
        assert!(banner.rows[0].spans[0].text.starts_with("VRAM NEARLY FULL (16.0 / 15.0 GB)"));
    }

    #[test]
    fn off_never_shows_but_keeps_tracking() {
        let t0 = Instant::now();
        let mut alerts = Alerts::default();
        let shown = run(&mut alerts, t0, 20, [true, true, true, true], Mode::Off);
        assert!(shown.iter().all(Option::is_none));
        assert_eq!(alerts.banner(Mode::Off, &diagnose(&spilling())), None);
        // Switched to auto mid-problem, it shows at the next sample.
        assert_eq!(alerts.step(t0 + TICK * 20, causes([true, false, false, false]), Mode::Auto), Some(AlertKind::Vram));
    }

    #[test]
    fn mode_follows_the_setting_values() {
        assert_eq!(Mode::from_setting(None), Mode::Auto);
        assert_eq!(Mode::from_setting(Some(1.0)), Mode::Auto);
        assert_eq!(Mode::from_setting(Some(2.0)), Mode::Always);
        assert_eq!(Mode::from_setting(Some(0.0)), Mode::Off);
        for mode in [Mode::Auto, Mode::Always, Mode::Off] {
            assert_eq!(Mode::from_u8(mode as u8), mode);
        }
    }

    #[test]
    fn vram_advice_names_only_enabled_features_and_always_offers_texture_detail() {
        let max = 99_999 * GB / 10;
        for (neural_rendering, ray_reconstruction, fix) in [
            (false, false, VramFix::TextureDetail),
            (false, true, VramFix::RayReconstruction),
            (true, false, VramFix::NeuralRendering),
            (true, true, VramFix::NeuralRendering),
        ] {
            let vram = usage(max, max);
            let s = AdvisorSample { vram, pressure_level: 2, neural_rendering, ray_reconstruction, ..healthy() };
            let d = diagnose(&s);
            assert_eq!(d, Diagnosis::VramFull { usage: vram.unwrap(), fix });
            let cause = conditions(&s)[AlertKind::Vram as usize].unwrap();
            assert_eq!(cause, Cause::Vram { usage: vram.unwrap(), fix });
            let lines = alert_lines(cause);
            for line in &lines {
                assert!(line.is_ascii() && line.len() <= usize::from(ALERT_COLUMNS), "{line}");
            }
            let summary = d.summary();
            let tip = d.tip().unwrap();
            assert!(summary.chars().count() <= SUMMARY_MOST, "{summary}");
            assert!(tip.chars().count() <= 30, "{tip}");
            for text in [lines[1].as_str(), &summary, tip] {
                assert!(text.contains("Texture detail"), "{text}");
                assert_eq!(text.contains("Neural Rendering") || text.contains("NR"), neural_rendering, "{text}");
                assert_eq!(
                    text.contains("Ray Reconstruction") || text.contains("RR"),
                    ray_reconstruction && !neural_rendering,
                    "{text}"
                );
            }
        }
    }

    #[test]
    fn shrunk_windows_budget_explains_card_size_and_background_apps() {
        let cause = |used, budget, fix| Cause::Vram { usage: Usage { used, budget }, fix };
        let budget = 78 * GB / 10;
        let vram = cause(79 * GB / 10, budget, VramFix::TextureDetail);
        let lines = alert_lines_for_card(vram, 12 * GB);
        assert!(lines[0].contains("7.9 / 7.8 GB Windows budget on 12 GB card"));
        assert!(lines[1].contains("close browser/Discord/OBS/Wallpaper Engine"));
        let threshold = budget + 3 * GB / 2;
        assert!(alert_lines_for_card(vram, threshold)[0].contains("Windows budget"));
        for physical in [0, budget - 1, threshold - 1] {
            assert_eq!(alert_lines_for_card(vram, physical), alert_lines_for_card(vram, 0));
        }
        for fix in [VramFix::TextureDetail, VramFix::RayReconstruction, VramFix::NeuralRendering] {
            let big = cause(9999 * GB, 9997 * GB, fix);
            for line in alert_lines_for_card(big, 9999 * GB) {
                assert!(line.is_ascii() && line.len() <= usize::from(ALERT_COLUMNS), "{line}");
            }
        }
    }

    #[test]
    fn alert_copy_matches_the_design_and_fits() {
        let usage = Usage { used: 146 * GB / 10, budget: 148 * GB / 10 };
        let vram = Cause::Vram { usage, fix: VramFix::TextureDetail };
        assert_eq!(
            alert_lines(vram),
            [
                "VRAM NEARLY FULL (14.6 / 14.8 GB) - FPS drops, stutters & slow/blurry textures".to_owned(),
                "Fix: Press F10 -> lower Texture detail, lower DLSS mode, or lower resolution".to_owned(),
                format!("{DISMISS_KEY} to dismiss  |  F10 -> HDR & FX -> Perf Alerts to disable"),
            ]
        );
        let low = Cause::LowCommit { left: (1.4 * GB as f64) as u64 };
        assert_eq!(alert_lines(low)[0], "LOW VIRTUAL MEMORY (1.4 GB RAM + page file left) - risk of heavy stutters or crash");
        let shared = Cause::SharedFull { usage: Usage { used: 15 * GB, budget: 16 * GB } };
        assert!(alert_lines(shared)[0].starts_with("GPU SHARED MEMORY NEARLY FULL (15.0 / 16.0 GB)"));
        let shaders = Cause::Shaders { left: 42 };
        assert_eq!(alert_lines(shaders)[0], "COMPILING SHADERS (42 left) - brief stutters or pop-in until done");
        // The largest figures still fit the banner.
        let big = Usage { used: 99_999 * GB / 10, budget: 99_999 * GB / 10 };
        for cause in [
            vram,
            low,
            shared,
            shaders,
            Cause::SharedFull { usage: big },
            Cause::LowCommit { left: GB },
            Cause::Shaders { left: u64::MAX },
        ] {
            for line in alert_lines(cause) {
                assert!(line.chars().count() <= usize::from(ALERT_COLUMNS), "{line}");
                assert!(line.is_ascii(), "{line}");
            }
        }
    }

    #[test]
    fn a_hint_is_only_in_the_alert_of_a_full_card() {
        let usage = Usage { used: 146 * GB / 10, budget: 148 * GB / 10 };
        let vram = Cause::Vram { usage, fix: VramFix::TextureDetail };
        let hint = "F11 dismiss, Shift+F11 free VRAM";
        let lines = with_hint(alert_lines(vram), vram, hint);
        assert!(lines[2].starts_with(hint) && lines[2].len() <= usize::from(ALERT_COLUMNS), "{}", lines[2]);
        assert_eq!(lines[..2], alert_lines(vram)[..2]);
        assert_eq!(with_hint(alert_lines(vram), vram, ""), alert_lines(vram));
        let low = Cause::LowCommit { left: GB };
        assert_eq!(with_hint(alert_lines(low), low, hint), alert_lines(low));
    }

    #[test]
    fn limiter_texts_fit_the_f9_and_f10_rows() {
        let s = healthy();
        let fix = VramFix::TextureDetail;
        let usage = |used, budget| Usage { used, budget };
        let mut cases = vec![Diagnosis::Measuring];
        for busy in [0.0, 9.0, 54.0, 84.9, 85.0, 99.9, 100.0] {
            for fix in [GpuFix::NeuralRendering, GpuFix::FrameGeneration, GpuFix::Resolution] {
                cases.push(Diagnosis::GpuBound { busy, fix });
            }
            cases.push(Diagnosis::CpuBound { busy, frame_generation: false });
            cases.push(Diagnosis::CpuBound { busy, frame_generation: true });
            cases.push(Diagnosis::Fine { busy });
        }
        // Figures up to four digits of GB.
        for bytes in [0, GB / 3, 15 * GB, 99 * GB + GB * 9 / 10, 128 * GB, 99_999 * GB / 10] {
            cases.push(Diagnosis::VramFull { usage: usage(bytes, bytes), fix });
            cases.push(Diagnosis::LowMemory { left: bytes, shared: false });
            cases.push(Diagnosis::LowMemory { left: bytes, shared: true });
        }
        cases.extend([1, 42, 99_999, u64::MAX].map(|left| Diagnosis::CompilingShaders { left }));
        cases.extend([20, 25, 30, 40, 60, 240].map(|cap| Diagnosis::FrameCap { cap }));
        cases.push(Diagnosis::IdleSaver { cap: 5 });
        cases.push(diagnose(&s));
        for d in cases {
            let summary = d.summary();
            // F10 and the bar: "Limiter:" then the summary.
            assert!(summary.chars().count() <= SUMMARY_MOST, "{summary}");
            // F9: "limiter" and the figure in 30 columns, the tip alone.
            assert!(d.short().chars().count() <= 21, "{}", d.short());
            assert!(d.tip().is_none_or(|t| t.chars().count() <= 30), "{:?}", d.tip());
            for text in [summary, d.short()] {
                assert!(text.is_ascii(), "{text}");
            }
        }
        // A 128 GB card fits with room to spare.
        let big = Diagnosis::VramFull { usage: usage(1279 * GB / 10, 128 * GB), fix }.summary();
        assert_eq!(big, "VRAM FULL (127.9/128.0 GB) - lower Texture detail or DLSS");
        assert!(big.chars().count() + 4 <= SUMMARY_MOST);
        assert_eq!(
            Diagnosis::VramFull { usage: usage(146 * GB / 10, 148 * GB / 10), fix }.summary(),
            "VRAM FULL (14.6/14.8 GB) - lower Texture detail or DLSS"
        );
        assert_eq!(Diagnosis::CompilingShaders { left: 42 }.summary(), "Compiling shaders (42 left)");
        // Under the highest cap F10 offers, raising it helps; at it, not.
        assert_eq!(Diagnosis::FrameCap { cap: 30 }.summary(), "FPS cap (30 FPS) - raise cap in F10");
        assert_eq!(Diagnosis::FrameCap { cap: 30 }.tip(), Some("raise the cap in F10"));
        for cap in [HIGHEST_CAP, HIGHEST_CAP + 60] {
            let d = Diagnosis::FrameCap { cap };
            assert!(!d.summary().contains("raise") && !d.tip().unwrap().contains("raise"), "{}", d.summary());
        }
        assert_eq!(Diagnosis::FrameCap { cap: 60 }.summary(), "FPS cap (60 FPS) - raise cap in F10");
        assert_eq!(Diagnosis::IdleSaver { cap: 5 }.summary(), "Idle power saver (5 FPS) - ends when you touch something");
        assert_eq!(Diagnosis::FrameCap { cap: 240 }.summary(), "Capped at 240 FPS (F10 -> Frame-rate cap)");
        assert_eq!(
            Diagnosis::CpuBound { busy: 54.0, frame_generation: false }.summary(),
            "CPU (GPU 54% busy) - enable Frame Gen (lower graphics won't help)"
        );
        assert_eq!(Diagnosis::Fine { busy: 78.0 }.summary(), "No problem found (GPU 78% busy)");
    }

    /// Held by the tests that change the advisor's globals.
    static GLOBALS: Mutex<()> = Mutex::new(());

    #[test]
    fn the_published_summary_moves_the_generation_only_when_it_changes() {
        let _globals = GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        let d = Diagnosis::GpuBound { busy: 97.0, fix: GpuFix::Resolution };
        publish(Some(d));
        let g = generation();
        publish(Some(d));
        assert_eq!(generation(), g);
        publish(Some(Diagnosis::GpuBound { busy: 96.0, fix: GpuFix::Resolution }));
        // Live busy % drift updates latest() without forcing a synchronous F10 redraw.
        assert_eq!(generation(), g);
        assert_eq!(limiter().0, "GPU (96% busy) - lower DLSS mode or resolution");
        // Changing diagnosis category or suggested fix still bumps generation().
        publish(Some(Diagnosis::CpuBound { busy: 54.0, frame_generation: false }));
        assert_ne!(generation(), g);
        publish(Some(Diagnosis::Fine { busy: 78.0 }));
        let g = generation();
        publish(Some(Diagnosis::Fine { busy: 71.0 }));
        assert_eq!(generation(), g);
        publish(None);
        assert_eq!(limiter(), ("measuring...".to_owned(), Tone::Dim));
    }

    #[test]
    fn reset_forgets_the_session_but_not_the_settings() {
        let _globals = GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        set_mode(Mode::Auto);
        {
            let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
            run(&mut state.alerts, Instant::now(), 11, [true, false, false, false], Mode::Auto);
            assert!(state.alerts.hotkey(Mode::Auto, None));
        }
        assert!(status().contains("dismissed"));
        // F9 says no more of the problem dismissed, and still of others.
        let full = Diagnosis::VramFull { usage: Usage { used: 16 * GB, budget: 15 * GB }, fix: VramFix::TextureDetail };
        let low = Diagnosis::LowMemory { left: GB, shared: false };
        for (d, said) in [(full, None), (low, Some(low)), (Diagnosis::Fine { busy: 78.0 }, Some(Diagnosis::Fine { busy: 78.0 }))] {
            publish(Some(d));
            assert_eq!(panel_diagnosis(), said);
            assert_eq!(latest(), Some(d), "F10 still tells");
        }
        reset();
        assert_eq!(status(), "");
        publish(Some(full));
        assert_eq!(panel_diagnosis(), Some(full));
        publish(None);
        assert_eq!(mode(), Mode::Auto);
        let state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        assert!(!state.alerts.dismissed && state.alerts.shown.is_none() && state.drawn.is_none());
        assert_eq!(state.alerts.muted, [false; KINDS.len()]);
        assert!(state.alerts.tracks.iter().all(|t| !t.active && t.cause.is_none()));
    }
}
