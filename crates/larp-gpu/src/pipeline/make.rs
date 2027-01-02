//! Host pipelines are made by workers, from the start on: every pipeline
//! the list of an earlier run names ([`listed`], `super::created`) and
//! every one the title creates is queued at once. Startup workers continue
//! until the queue drains ([`startup_active`]), with the count
//! across the top of the picture ([`progress`]). Translating a shader and
//! the host driver's compile take from milliseconds to seconds each, and
//! the title draws with any of its 84,000 pipelines with no word before:
//! made at the first draw, each held the title's thread for its making
//! (one run: 1,050 first uses in 19 minutes of driving, 809 made by
//! title threads).
//!
//! A draw or dispatch whose pipeline is still not made (a first run has no
//! list, and the title creates its second batch 23 s before its world)
//! asks for it ahead of the queue and waits ([`ready`]).
//!
//! Outside the selected preload tiers, an unrequested graphics pipeline
//! is released by default ([`Pending::make`]). What remains is its
//! cached blob on disk (`super::blobs`), compiled if the host had none or
//! refused the one it had, and the first draw with it makes it again from
//! that blob, in milliseconds, on the thread that asks ([`claim`]). Kept
//! alive, each of the 95,000 held its own cache of the driver's code and
//! its SPIR-V in the host's memory for the whole run (11.7 GB resident in
//! one run, the size of the blobs on disk), for the few thousand a
//! session draws with.
//!
//! A compute pipeline is kept from its making on, as the title holds its
//! own: it creates each of its few thousand before its world. They are the
//! slowest to make again from a blob, a thread that dispatches with one not
//! made makes it itself, and a dispatch dropped meanwhile loses what later
//! passes and frames read ([`Pending::lasting`]).

use std::borrow::Cow;
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::drivercache;
use crate::host::FastMap;
use crate::list::{WorkerSlot, pack_owner, unpack_owner};
use super::Shader;
use super::host::{GraphicsState, HostPipeline};

mod again;
mod geometry;
#[path = "headroom.rs"]
mod headroom;
mod hydrate;
mod prebind;

/// Startup preload priority tiers for graphics pipelines kept resident in RAM.
const TIER_NONE: u8 = 0;
/// Previously drawn in an earlier session (`drawn-pipelines.txt`), bake, or cull.
const TIER_DRAWN: u8 = 1;
/// Depth-only shadow casters (`graphics_no_depth` with `NumRenderTargets == 0`).
const TIER_NO_DEPTH_SHADOW: u8 = 2;
/// Remaining non-depth-tested graphics pipelines (lighting, post-FX, UI, decals).
const TIER_NO_DEPTH_OTHER: u8 = 3;
/// Optional predictions are never counted as prior draws.
const TIER_PREDICTED: u8 = 4;
/// Six-target depth-tested geometry kept for camera cuts (`LARP_PRELOAD_GBUFFER`, [`geometry`]).
/// Tequila; after VODKA 0.7.2's [`TIER_PREDICTED`].
const TIER_RELATED: u8 = 5;
/// One of the few guesses ([`super::kin`]) that are made while RAM is short ([`guess_room`]).
const TIER_LOW_GUESS: u8 = 6;

/// `LARP_PRELOAD_NO_DEPTH` policy for keeping non-async graphics pipelines
/// resident in RAM during startup to eliminate mid-gameplay draw stalls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PreloadNoDepthMode {
    /// Default on native Windows: preload previously drawn/bake/cull pipelines
    /// plus shadow casters and a bounded set of procedural screen passes.
    Auto,
    /// Preload `drawn` + all `graphics_no_depth` (~73k PSOs, ~2 min startup)
    /// guarded by the 4 GiB RAM floor (`force` lowers floor to 1.5 GiB).
    All,
    /// Preload `drawn` + all `graphics_no_depth` down to an emergency 1.5 GiB floor.
    Force,
    /// Preload only previously drawn, bake, and cull pipelines (default on Wine).
    Drawn,
    /// Legacy behavior: only compute pipelines stay resident at startup.
    Off,
}

fn parse_preload_no_depth_mode(val: Option<&str>, on_wine: bool) -> PreloadNoDepthMode {
    let default = if on_wine {
        PreloadNoDepthMode::Drawn
    } else {
        PreloadNoDepthMode::Auto
    };
    let Some(raw) = val else {
        return default;
    };
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return default;
    }
    match s.as_str() {
        "auto" | "1" | "on" | "true" | "yes" | "shadows" | "shadow" | "rts0" => {
            PreloadNoDepthMode::Auto
        }
        "all" => PreloadNoDepthMode::All,
        "force" => PreloadNoDepthMode::Force,
        "drawn" | "used" => PreloadNoDepthMode::Drawn,
        "0" | "off" | "false" | "no" => PreloadNoDepthMode::Off,
        _ => {
            tracing::warn!(
                value = raw,
                "LARP_PRELOAD_NO_DEPTH: unrecognized value (expected auto, shadows, all, force, drawn, or off); using default"
            );
            default
        }
    }
}

fn preload_no_depth_mode() -> PreloadNoDepthMode {
    static MODE: OnceLock<PreloadNoDepthMode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let env = std::env::var("LARP_PRELOAD_NO_DEPTH").ok();
        let mode = parse_preload_no_depth_mode(env.as_deref(), crate::host::on_wine());
        tracing::info!(?mode, "pipelines: graphics_no_depth startup preload mode");
        mode
    })
}

/// Minimum free physical RAM and Windows commit headroom required to keep
/// unseen PSOs resident (4 GiB, or 6 GiB for Auto's screen passes).
/// Drawn/bake/cull use 2 GiB. Only `Force` uses 1.5 GiB for all groups.
const PRELOAD_UNSEEN_FLOOR_BYTES: u64 = 4 << 30;
const SCREEN_FLOOR_BYTES: u64 = 6 << 30;
const SCREEN_LIMIT: usize = 2048;
static SCREEN_ADMITTED: AtomicUsize = AtomicUsize::new(0);
const PRELOAD_DRAWN_FLOOR_BYTES: u64 = 2 << 30;
const PRELOAD_ALL_FLOOR_BYTES: u64 = 1536 << 20;
const PRELOAD_RECOVERY_MARGIN: u64 = 512 << 20;

fn preload_floor_for(mode: PreloadNoDepthMode, tier: u8) -> Option<u64> {
    match (mode, tier) {
        (PreloadNoDepthMode::Off, _) | (_, TIER_NONE) => None,
        (PreloadNoDepthMode::Drawn, TIER_DRAWN) => Some(PRELOAD_DRAWN_FLOOR_BYTES),
        (PreloadNoDepthMode::Drawn, _) => None,
        (PreloadNoDepthMode::Auto, TIER_DRAWN) => Some(PRELOAD_DRAWN_FLOOR_BYTES),
        (PreloadNoDepthMode::Auto, TIER_NO_DEPTH_OTHER) => Some(SCREEN_FLOOR_BYTES),
        (PreloadNoDepthMode::Auto, TIER_NO_DEPTH_SHADOW | TIER_PREDICTED | TIER_RELATED) => Some(PRELOAD_UNSEEN_FLOOR_BYTES),
        (PreloadNoDepthMode::Auto, _) => None,
        (PreloadNoDepthMode::All, TIER_DRAWN) => Some(PRELOAD_DRAWN_FLOOR_BYTES),
        (PreloadNoDepthMode::All, TIER_NO_DEPTH_SHADOW | TIER_NO_DEPTH_OTHER) => {
            Some(PRELOAD_UNSEEN_FLOOR_BYTES)
        }
        (PreloadNoDepthMode::Force, TIER_DRAWN | TIER_NO_DEPTH_SHADOW | TIER_NO_DEPTH_OTHER) => {
            Some(PRELOAD_ALL_FLOOR_BYTES)
        }
        _ => None,
    }
}

fn headroom_allows_preload(headroom: Option<(u64, u64)>, floor: u64) -> bool {
    match headroom {
        Some((commit, phys)) => commit >= floor && phys >= floor,
        None => true,
    }
}

fn quad_variant_wait_requested(raw: Option<&str>) -> bool {
    raw.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// A default-on `LARP_*` switch: unset or anything else is on; `0`, `off`,
/// `false` or `no` turn it off.
fn switch_on(raw: Option<&str>) -> bool {
    raw.is_none_or(|raw| !matches!(raw.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// Default of `LARP_QUAD_VARIANT_WAIT_MS`: what the threads of one frame
/// may wait together for quad mask variants first asked for in it before
/// their draws fall back to the base pipeline ([`wait_quad_bounded`]).
const QUAD_WAIT_DEFAULT: Duration = Duration::from_millis(4);
/// The most `LARP_QUAD_VARIANT_WAIT_MS` may ask for.
const QUAD_WAIT_MOST: Duration = Duration::from_millis(250);

/// `LARP_QUAD_VARIANT_WAIT_MS`: milliseconds, `0` (no wait, fall back at
/// once) to [`QUAD_WAIT_MOST`]; unset or unparsable: [`QUAD_WAIT_DEFAULT`].
fn parse_quad_wait_ms(raw: Option<&str>) -> Duration {
    raw.and_then(|raw| raw.trim().parse::<u64>().ok())
        .map_or(QUAD_WAIT_DEFAULT, |ms| Duration::from_millis(ms).min(QUAD_WAIT_MOST))
}

// What stays resident of the graphics pipelines made with nothing asking
// for them (`LARP_KEEP_GRAPHICS_PIPELINES`):
//
// - `drawn` (default; also `none`, `0`, `off`): only what draws need. Every
//   pipeline a draw asked for this run stays made, and so does every one an
//   earlier run drew or asked a quad variant of (`TIER_DRAWN`:
//   `created::drawn`/`created::quads`, preloaded at startup under the drawn
//   floor), and the other preload tiers. The ~80k permutations the title
//   creates and never draws are still compiled at startup, their blobs on
//   disk and in the driver's cache, and then released: a first draw of one
//   loads it back from the cache instead of compiling it.
// - `base`: also every never-drawn base pipeline, not their quad variants.
// - `all`: also every never-drawn quad variant (Tequila's default 0.3.0
//   until W4C: ~95k PSOs pinned for the whole run, 2.5-5.5 GB of RAM and
//   0.7-1.3 GB of driver VRAM, while a session draws ~3-8k of them).
//
// `base` and `all` keep their extra pipelines only while both system RAM
// (`LARP_KEEP_MIN_FREE_MB`) and the card's VRAM ([`RETENTION_VRAM_FLOOR`],
// never on a tight budget) have room ([`extra_retention`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Retention { Drawn, Base, All }

fn retention_from(raw: Option<&str>) -> Retention {
    raw.map_or(Retention::Drawn, retention)
}

fn retention(raw: &str) -> Retention {
    match raw.trim().to_ascii_lowercase().as_str() {
        "base" => Retention::Base,
        "all" | "1" | "on" => Retention::All,
        _ => Retention::Drawn,
    }
}

/// Whether `mode` keeps a never-drawn pipeline (`variant`: a quad mask
/// variant) once made, before memory is looked at.
fn retention_admits(mode: Retention, variant: bool) -> bool {
    match mode {
        Retention::Drawn => false,
        Retention::Base => !variant,
        Retention::All => true,
    }
}

/// The card's free VRAM below which no extra (never-drawn) pipeline is kept:
/// each holds driver memory outside every budget the title or we count.
const RETENTION_VRAM_FLOOR: u64 = 3 << 30;

/// The card's room for extra pipelines: none on a tight budget
/// (`cardmem::tight_budget`), unknown (`None`) before the card is.
fn card_headroom(tight: bool, card: Option<crate::cardmem::Figures>) -> Option<u64> {
    if tight {
        return Some(0);
    }
    card.map(|f| f.budget.saturating_sub(f.used))
}

// Tequila v0.2.0's recovery band applies only to opt-in extra PSOs. Keep
// the preview's 4 GiB default and never go below the drawn-pipeline floor.
fn retention_floor(raw: Option<&str>) -> u64 {
    raw.and_then(|s| s.trim().parse::<u64>().ok())
        .and_then(|mb| mb.checked_mul(1 << 20))
        .filter(|&bytes| bytes >= PRELOAD_DRAWN_FLOOR_BYTES)
        .unwrap_or(PRELOAD_UNSEEN_FLOOR_BYTES)
}

#[derive(Default)]
struct RetentionChecks {
    paused: bool,
    remaining: u8,
}

impl RetentionChecks {
    /// `sample`: free commit and physical RAM; `card`: the card's free VRAM
    /// ([`card_headroom`]; unknown counts as room, as before the card is).
    fn allows(
        &mut self,
        floor: u64,
        sample: impl FnOnce() -> Option<(u64, u64)>,
        card: impl FnOnce() -> Option<u64>,
    ) -> bool {
        if self.remaining != 0 {
            self.remaining -= 1;
            return !self.paused;
        }
        let resume = floor.saturating_add(PRELOAD_RECOVERY_MARGIN);
        let needed = if self.paused { resume } else { floor };
        let card_resume = RETENTION_VRAM_FLOOR + PRELOAD_RECOVERY_MARGIN;
        let card_needed = if self.paused { card_resume } else { RETENTION_VRAM_FLOOR };
        let free = sample().map(|(commit, physical)| commit.min(physical));
        let vram = card();
        let paused = free.is_none_or(|bytes| bytes < needed) || vram.is_some_and(|bytes| bytes < card_needed);
        if self.paused != paused {
            tracing::info!(
                paused, floor_mb = floor >> 20, free_mb = ?free.map(|n| n >> 20),
                vram_floor_mb = RETENTION_VRAM_FLOOR >> 20, free_vram_mb = ?vram.map(|n| n >> 20),
                "pipelines: extra graphics retention changed"
            );
            self.paused = paused;
        }
        // When close to a floor, check every admission. A paused group
        // only polls for recovery and cannot admit on a missed sample.
        self.remaining = if paused {
            63
        } else if free.is_some_and(|n| n >= resume) && vram.is_none_or(|n| n >= card_resume) {
            31
        } else {
            0
        };
        !paused
    }
}

fn retention_mode() -> Retention {
    static MODE: OnceLock<Retention> = OnceLock::new();
    *MODE.get_or_init(|| retention_from(std::env::var("LARP_KEEP_GRAPHICS_PIPELINES").ok().as_deref()))
}

fn extra_retention(variant: bool) -> bool {
    if !retention_admits(retention_mode(), variant) {
        return false;
    }
    static FLOOR: OnceLock<u64> = OnceLock::new();
    let floor = *FLOOR.get_or_init(|| retention_floor(std::env::var("LARP_KEEP_MIN_FREE_MB").ok().as_deref()));
    // Serialize the sample with the admission count so a slow worker cannot
    // overwrite a newer low-memory decision. PSO creation stays outside.
    static CHECKS: Mutex<RetentionChecks> = Mutex::new(RetentionChecks { paused: false, remaining: 0 });
    CHECKS.lock().unwrap_or_else(|e| e.into_inner()).allows(floor, avail_memory_headroom, || {
        card_headroom(crate::cardmem::tight_budget(), crate::cardmem::fresh_figures())
    })
}

// Drawn and unseen pipelines can have different memory floors. Give
// each group its own sampling interval so neither can use the other's
// check. Count attempts across intervals so a delayed sample cannot
// authorize a later interval.
struct PreloadChecks {
    drawn: AtomicU64,
    unseen: AtomicU64,
}

impl PreloadChecks {
    const SAMPLE_STRIDE: u64 = 32;
    const PAUSED: u64 = 1 << 63;

    const fn new() -> Self {
        Self { drawn: AtomicU64::new(0), unseen: AtomicU64::new(0) }
    }

    // Invalidate any in-flight observation, even on a stride boundary. Keep
    // the paused bit: the next admission must still satisfy the resume margin.
    fn resample_drawn(&self) {
        let _ = self.drawn.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |state| {
            let next = state.wrapping_add(Self::SAMPLE_STRIDE) & !(Self::SAMPLE_STRIDE - 1);
            Some((state & Self::PAUSED) | (next & !Self::PAUSED))
        });
    }

    fn allows(&self, tier: u8, floor: u64, sample: impl Fn() -> Option<(u64, u64)>) -> bool {
        // The low bits count *attempts*, including skips. Retain that
        // generation across both transitions so a delayed healthy sample
        // cannot undo another worker's newer low-memory decision.
        let paused_bit = Self::PAUSED;
        let group = if tier == TIER_DRAWN { &self.drawn } else { &self.unseen };
        let mut state = group.load(Ordering::Relaxed);
        loop {
            let paused = state & paused_bit != 0;
            let mut next = (state & paused_bit) | (state.wrapping_add(1) & !paused_bit);
            let mut headroom = None;
            if state.is_multiple_of(Self::SAMPLE_STRIDE) {
                headroom = sample();
                if paused {
                    let resume = floor.saturating_add(PRELOAD_RECOVERY_MARGIN);
                    if headroom.is_some_and(|(commit, ram)| commit.min(ram) >= resume) {
                        next &= !paused_bit;
                    }
                } else if !headroom_allows_preload(headroom, floor) {
                    next |= paused_bit;
                }
            }
            match group.compare_exchange(state, next, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => {
                    let now_paused = next & paused_bit != 0;
                    if paused != now_paused {
                        tracing::info!(
                            tier, paused = now_paused, floor_mb = floor >> 20,
                            headroom_mb = ?headroom.map(|(c, p)| (c >> 20, p >> 20)),
                            "pipelines: graphics preload admission changed"
                        );
                    }
                    return !now_paused;
                }
                Err(current) => state = current,
            }
        }
    }
}

static PRELOAD_RAM_SKIPPED: AtomicU64 = AtomicU64::new(0);
static PRELOAD_CHECKS: PreloadChecks = PreloadChecks::new();

pub(crate) fn resample_drawn_preloads() {
    headroom::invalidate();
    PRELOAD_CHECKS.resample_drawn();
}

pub(crate) fn drawn_preload_floor() -> Option<u64> {
    preload_floor_for(preload_no_depth_mode(), TIER_DRAWN)
}

fn preload_allowed_for(p: &Pending, tier: u8) -> bool {
    let mode = preload_no_depth_mode();
    let Some(floor) = preload_floor_for(mode, tier) else {
        return false;
    };
    // The 4 GiB unseen sample cannot authorize a 6 GiB screen pass.
    // Sample each eligible pass, and reserve only after checking both limits.
    let screen = tier == TIER_NO_DEPTH_OTHER && mode == PreloadNoDepthMode::Auto;
    let allowed = if screen {
        if !p.screen_pass() || SCREEN_ADMITTED.load(Ordering::Relaxed) >= SCREEN_LIMIT {
            return false;
        }
        avail_memory_headroom().is_some_and(|(commit, ram)| commit.min(ram) >= floor)
    } else {
        PRELOAD_CHECKS.allows(tier, floor, avail_memory_headroom)
    };
    if !allowed {
        PRELOAD_RAM_SKIPPED.fetch_add(1, Ordering::Relaxed);
    }
    allowed && (!screen || reserve_screen_pass(&SCREEN_ADMITTED))
}

fn reserve_screen_pass(count: &AtomicUsize) -> bool {
    count.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < SCREEN_LIMIT).then_some(n + 1)).is_ok()
}

/// Evidence for the two drop messages only. A preload tier is eligibility,
/// not the worker's decision, and neither proves a driver cache hit.
#[cfg(feature = "diagnostics")]
#[derive(Default)]
struct DropEvidence {
    requested_at: OnceLock<Instant>,
    // Completed budget charges across threads, distinct from wall time.
    budget_wait_us: AtomicU64,
    make_kind: AtomicU8,
}

#[cfg(feature = "diagnostics")]
impl DropEvidence {
    const UNDECIDED: u8 = 0;
    const COMPUTE: u8 = 1;
    const PRELOAD: u8 = 2;
    const WARMING: u8 = 3;
    const REQUESTED: u8 = 4;

    fn record_make(&self, compute: bool, keep_preload: bool, warming: bool, asked: bool) {
        let kind = if compute {
            Self::COMPUTE
        } else if warming {
            Self::WARMING
        } else if keep_preload && !asked {
            Self::PRELOAD
        } else {
            Self::REQUESTED
        };
        self.make_kind.store(kind, Ordering::Relaxed);
    }

    fn make_kind(&self) -> &'static str {
        match self.make_kind.load(Ordering::Relaxed) {
            Self::COMPUTE => "compute",
            Self::PRELOAD => "preload",
            Self::WARMING => "warming",
            Self::REQUESTED => "requested",
            _ => "unknown",
        }
    }

    fn request_age_ms(&self) -> Option<u64> {
        self.requested_at.get().map(|at| at.elapsed().as_millis() as u64)
    }
}

/// What a host pipeline is made from, and the host pipeline once made.
pub(crate) struct Pending {
    shaders: Vec<Arc<Shader>>,
    pub(crate) graphics: Option<Arc<GraphicsState>>,
    queue_state: AtomicU8,
    owner: AtomicU64,
    /// Threads in a blocking wait, excluding budgeted effects and quads.
    /// Lets a worker see a waiter that arrived before owner publication.
    blocking: AtomicU32,
    /// Startup preload tier ([`TIER_NONE`]..=[`TIER_PREDICTED`]).
    preload_tier: AtomicU8,
    /// The host pipeline once made (`Some(None)`: it cannot be made). A
    /// replaceable slot ([`Slot`]) so a cold one can be let go under memory
    /// pressure and made again from its blob ([`cold_sweep`], [`again`]).
    made: Slot<Option<HostPipeline>>,
    /// What identifies it across runs (shader containers and state).
    key: String,
    /// Its graphics state's text in short ([`state_of`]).
    state: u64,
    /// The frame a draw or dispatch first asked for it in ([`first_ask`]).
    asked: AtomicU64,
    /// Enqueue a creation skipped by selective startup at most once.
    drain_queued: AtomicBool,
    /// It was made with nothing asking for it and released
    /// ([`Pending::make`]): the title's creation of it queues it no more
    /// ([`queue`]), the first draw or dispatch with it does.
    warmed: AtomicBool,
    /// A world wait expired. Further requests share the frame budget and
    /// leave this compile with the workers.
    slow: AtomicBool,
    /// Draws and dispatches dropped while it was being made: how many, the
    /// first and the last frame ([`note_dropped`]).
    #[cfg(feature = "diagnostics")]
    dropped: Mutex<Option<(u64, u64, u64)>>,
    #[cfg(feature = "diagnostics")]
    evidence: DropEvidence,
    /// The quad mask variant of this one's pipeline ([`Pending::quad_of`]),
    /// made with its graphics state.
    base: Option<Arc<Pending>>,
    /// SHARED owns the variant, which in turn owns its base. Remember the
    /// reverse link without a cycle or a registry lookup on the first draw.
    quad: OnceLock<std::sync::Weak<Pending>>,
    /// A budgeted wait's grace ran out for it (`crate::viking_drop::over`):
    /// never budget-drop it again (`ready` waits in full), so a one-time draw
    /// unknown to [`Pending::lasting`] is lost at most for its grace (#335).
    dropped_once: AtomicBool,
    /// Its shaders draw the title's shadows, by name
    /// (`crate::cullfirst::shadow_container`), read at the first miss
    /// ([`Pending::shadow`]): [`UNKNOWN`], [`NO`] or [`YES`].
    shadow: AtomicU8,
    /// Where it stands with the cold book ([`COLD_UNTRACKED`],
    /// [`COLD_TRACKED`], [`COLD_PINNED`]).
    cold: AtomicU8,
    /// Its last bind, by the coarse clock ([`coarse_us`]), for the cold book
    /// (0: none).
    last_us: AtomicU64,
    /// It was let go as cold ([`evict`]): a draw that finds it missing waits
    /// for it to be made again from its blob (milliseconds) instead of being
    /// left out.
    evicted: AtomicBool,
    /// The name of its blob, from its making in this run
    /// ([`super::blobs::take_last_name`]): what it is made again from. The warm
    /// manifest has the name too, but is not loaded for a lazy start.
    blob: OnceLock<[u8; 16]>,
}

// SAFETY: D3D12 objects are free-threaded; the graphics state (whose input
// elements point into its own names) is only read after creation.
unsafe impl Send for Pending {}
// SAFETY: as above.
unsafe impl Sync for Pending {}

impl Pending {
    pub(crate) fn new(shaders: Vec<Arc<Shader>>, graphics: Option<Arc<GraphicsState>>) -> Pending {
        let text = graphics.as_deref().map(GraphicsState::describe).unwrap_or_default();
        let key = key_with(shaders.iter().map(|s| (s.stage, s.hash.as_str())), &text);
        Pending { state: state_of(&text), ..Pending::with_key(key, shaders, graphics) }
    }

    /// [`Pending::new`], with `graphics` read from `stream` and nothing else
    /// (what `super::created` takes down of a creation): its text, a part of
    /// the key, is only made if no creation before had the same bytes.
    pub(crate) fn of_stream(
        shaders: Vec<Arc<Shader>>,
        graphics: Option<Arc<GraphicsState>>,
        stream: Option<&[u8]>,
    ) -> Pending {
        let (Some(state), Some(stream)) = (&graphics, stream) else { return Pending::new(shaders, graphics) };
        let text = super::repeats::text(stream, || state.describe());
        let key = key_with(shaders.iter().map(|s| (s.stage, s.hash.as_str())), &text);
        Pending { state: state_of(&text), ..Pending::with_key(key, shaders, graphics) }
    }

    /// The group it is of, and its shaders ([`super::kin`]).
    pub(super) fn family(&self) -> (u64, u64) {
        family(self.shaders.iter().map(|s| (s.stage, s.hash.as_str())), self.state)
    }

    fn with_key(key: String, shaders: Vec<Arc<Shader>>, graphics: Option<Arc<GraphicsState>>) -> Pending {
        let is_compute = matches!(shaders.as_slice(), [only] if only.stage == "compute");
        let tier = if is_compute {
            TIER_NONE
        } else if shaders
            .iter()
            .any(|s| s.cull || crate::draw::BAKE_PIXEL_SHADERS.contains(&s.hash.as_str()))
        {
            TIER_DRAWN
        } else if graphics
            .as_deref()
            .is_some_and(GraphicsState::is_depth_tested_geometry)
        {
            TIER_NONE
        } else if graphics
            .as_deref()
            .is_some_and(|g| g.targets.NumRenderTargets == 0)
        {
            TIER_NO_DEPTH_SHADOW
        } else {
            TIER_NO_DEPTH_OTHER
        };
        Pending {
            shaders,
            graphics,
            queue_state: AtomicU8::new(NOT_QUEUED),
            owner: AtomicU64::new(0),
            blocking: AtomicU32::new(0),
            preload_tier: AtomicU8::new(tier),
            made: Slot::new(),
            key,
            state: 0,
            asked: AtomicU64::new(u64::MAX),
            drain_queued: AtomicBool::new(false),
            warmed: AtomicBool::new(false),
            slow: AtomicBool::new(false),
            #[cfg(feature = "diagnostics")]
            dropped: Mutex::new(None),
            #[cfg(feature = "diagnostics")]
            evidence: DropEvidence::default(),
            base: None,
            quad: OnceLock::new(),
            dropped_once: AtomicBool::new(false),
            shadow: AtomicU8::new(UNKNOWN),
            cold: AtomicU8::new(COLD_UNTRACKED),
            last_us: AtomicU64::new(0),
            evicted: AtomicBool::new(false),
            blob: OnceLock::new(),
        }
    }

    /// What the quad mask variant of `base`'s host pipeline is made from
    /// (`super::quad_pipeline`): the same shaders and graphics state, and a key
    /// of its own.
    pub(crate) fn quad_of(base: &Arc<Pending>) -> Pending {
        Pending {
            shaders: base.shaders.clone(),
            graphics: None,
            queue_state: AtomicU8::new(NOT_QUEUED),
            owner: AtomicU64::new(0),
            blocking: AtomicU32::new(0),
            preload_tier: AtomicU8::new(TIER_NONE),
            made: Slot::new(),
            key: quad_key(&base.key),
            state: base.state,
            asked: AtomicU64::new(u64::MAX),
            drain_queued: AtomicBool::new(false),
            warmed: AtomicBool::new(false),
            slow: AtomicBool::new(false),
            #[cfg(feature = "diagnostics")]
            dropped: Mutex::new(None),
            #[cfg(feature = "diagnostics")]
            evidence: DropEvidence::default(),
            base: Some(base.clone()),
            quad: OnceLock::new(),
            dropped_once: AtomicBool::new(false),
            shadow: AtomicU8::new(UNKNOWN),
            cold: AtomicU8::new(COLD_UNTRACKED),
            last_us: AtomicU64::new(0),
            evicted: AtomicBool::new(false),
            blob: OnceLock::new(),
        }
    }

    /// Estimate compile work without touching shader translation or driver blobs.
    fn largest_stage(&self) -> usize {
        self.shaders.iter().map(|s| s.container.len()).max().unwrap_or(0)
    }

    fn preload_tier(&self) -> u8 {
        self.preload_tier.load(Ordering::Relaxed)
    }

    fn mark_preload_drawn(&self) {
        if !self.computes() {
            self.preload_tier.store(TIER_DRAWN, Ordering::Relaxed);
        }
    }

    // The Wave 1 creation history has ~56k no-depth color permutations,
    // but only ~1.6k vertex/pixel passes without a DSV or input layout.
    fn screen_pass(&self) -> bool {
        let [a, b] = self.shaders.as_slice() else { return false };
        matches!((a.stage, b.stage), ("vertex", "pixel") | ("pixel", "vertex"))
            && self.graphics.as_deref().is_some_and(GraphicsState::screen_pass)
    }

    fn should_preload_keep(&self) -> bool {
        if self.computes() || self.asked.load(Ordering::Relaxed) != u64::MAX {
            return false;
        }
        let tier = self.preload_tier();
        if tier == TIER_LOW_GUESS {
            // (It was counted when it was queued.)
            return guess_room(avail_memory_headroom(), crate::cardmem::fresh_figures(), 0).is_some();
        }
        if tier == TIER_PREDICTED {
            // Recheck at execution: live creation and replay can run far
            // ahead of the workers. Never spend the streaming reserve.
            return prediction_room(avail_memory_headroom(), crate::cardmem::fresh_figures())
                && preload_allowed_for(self, tier);
        }
        (tier != TIER_NONE && preload_allowed_for(self, tier)) || extra_retention(self.base.is_some())
    }

    /// What identifies it across runs ([`key_of`]).
    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    // A retained pipeline stays in MAKING after publication. A failed
    // compile also published a terminal result (hodenbaer #1201).
    fn pending_state(&self) -> Option<&'static str> {
        match self.queue_state.load(Ordering::Relaxed) {
            QUEUED => Some("queued"),
            REQUESTED => Some("requested"),
            MAKING if self.made.get().is_none() => Some("making"),
            _ => None,
        }
    }

    /// Makes the host pipeline, and keeps it if it is a compute pipeline,
    /// if a draw has asked for it or if it cannot be made (which is kept
    /// as the answer); a graphics pipeline nothing has asked for is
    /// released, its blob on disk, and stands as not queued again. That
    /// choice is made under the queue's lock, where a first ask queues it
    /// ([`start`]): an ask before the choice is seen by it, and one after
    /// finds the pipeline not queued.
    fn make(&self, prebind_on_worker: bool) {
        if self.made.get().is_some() {
            return;
        }
        let host = || match &self.base {
            _ if self.shaders.iter().any(|shader| left_out_on_amd(&shader.hash)) => {
                tracing::info!(pipeline = %self.key, "skipping AMD glass prepass (LARP_AMD_GLASS_PREPASS=1 forces compilation)");
                None
            }
            None => HostPipeline::new(&self.shaders, self.graphics.as_deref(), false),
            Some(base) => {
                let made = HostPipeline::new(&self.shaders, base.graphics.as_deref(), true);
                if let Some(p) = &made {
                    tracing::debug!(shaders = ?self.shaders, pixel_stage_added = p.quad_stage, "quad mask variant: made");
                    #[cfg(feature = "diagnostics")]
                    crate::draw::quad_variant_made(p.quad_stage);
                }
                made
            }
        };
        // A graphics pipeline nothing has asked for is made only for its
        // blob (released below), so not at all when its blob is there
        // already (`super::blobs::unless_on_disk` or `super::manifest`): at a
        // start after the first, the listed ones with a blob on disk are passed
        // over undescribed (no shader translation, no root signature).
        // Non-async (`graphics_no_depth`, bake, cull) and previously drawn
        // pipelines bypass warming (`keep_preload`) so their host PSOs are
        // loaded from disk blobs into RAM at startup, eliminating multi-second
        // mid-gameplay draw-thread stalls.
        let keep_preload = self.should_preload_keep();
        // Lazy mode has no obligation to populate a blob for a prediction
        // refused under pressure. A concurrent draw still wins under QUEUE.
        if !keep_preload && matches!(self.preload_tier(), TIER_PREDICTED | TIER_LOW_GUESS) && lazy_pipelines()
            && self.release_unasked(false)
        {
            PREDICTIONS_SKIPPED.fetch_add(1, Ordering::Relaxed);
            notify_done();
            return;
        }
        let is_compute = self.computes();
        let warming = !is_compute && !keep_preload && self.asked.load(Ordering::Relaxed) == u64::MAX;
        #[cfg(feature = "diagnostics")]
        self.evidence.record_make(is_compute, keep_preload, warming, self.first_request_frame().is_some());
        let expected = if warming { super::manifest::expected(&self.key) } else { None };
        let decision = super::manifest::warm_decision(
            super::manifest::mode(),
            warming,
            expected.is_some(),
            expected.as_deref().is_some_and(super::blobs::on_disk),
        );
        let skip = decision == super::manifest::Warm::Skip;
        let warmed = warm_or_make(
            skip,
            || {
                forget_described();
                let (made, passed) = super::blobs::unless_on_disk(warming, host);
                let name = super::blobs::take_last_name();
                self.note_blob(name.as_deref());
                let checked = match (decision, expected.as_deref()) {
                    (super::manifest::Warm::Verify, Some(expected)) => {
                        super::manifest::verified(&self.key, expected, name.as_deref())
                    }
                    _ => true,
                };
                // Only graphics and mesh pipelines can ever use a manifest entry.
                if !is_compute && (made.is_some() || passed) {
                    super::manifest::note(&self.key, name, super::samplers::take_run_own());
                } else if !checked {
                    super::manifest::forget(&self.key);
                }
                (made, passed)
            },
            || self.release_if_unasked(),
            || {
                forget_described();
                let made = host();
                if made.is_some() {
                    let name = super::blobs::take_last_name();
                    self.note_blob(name.as_deref());
                    super::manifest::note(&self.key, name, super::samplers::take_run_own());
                }
                made
            },
        );
        let (passed_over, skipped) = passed_over_counted(skip, warmed.is_none());
        if passed_over {
            super::blobs::PASSED_OVER.fetch_add(1, Ordering::Relaxed);
        }
        if skipped {
            super::manifest::SKIPPED.fetch_add(1, Ordering::Relaxed);
        }
        let Some(mut made) = warmed else {
            notify_done();
            return;
        };
        let compute = made.is_some() && is_compute;
        let keep = made.is_none() || compute || keep_preload || {
            let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            let asked = self.asked.load(Ordering::Relaxed) != u64::MAX;
            if !asked {
                #[cfg(feature = "diagnostics")]
                self.evidence.make_kind.store(DropEvidence::UNDECIDED, Ordering::Relaxed);
                self.warmed.store(true, Ordering::Relaxed);
                self.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
            }
            asked
        };
        if keep {
            // No queue lock here. Only startup workers may exercise a retained
            // PSO while it is private, before publishing it to draw/dispatch.
            if prebind_on_worker && (compute || keep_preload) && let Some(p) = made.as_mut()
                && prebind::record(self, p)
            {
                self.last_us.store(crate::host::now_us(), Ordering::Relaxed);
            }
            let kept = if compute {
                &KEPT_COMPUTE
            } else if keep_preload && self.asked.load(Ordering::Relaxed) == u64::MAX {
                &KEPT_PRELOADED
            } else {
                &KEPT_FOR_DRAWS
            };
            kept.fetch_add(u64::from(made.is_some()), Ordering::Relaxed);
            let _ = self.made.set(made);
            // Full fence before reading `DONE_WAITERS` in `notify_done` so a waiter
            // that increments `DONE_WAITERS` before re-checking `self.made.get()`
            // can never miss a wakeup.
            std::sync::atomic::fence(Ordering::SeqCst);
        } else {
            RELEASED.fetch_add(1, Ordering::Relaxed);
            drop(made);
        }
        notify_done();
        // After release, a fresh request can already be recording drops
        // for the next make. Only publication completes those draws.
        #[cfg(feature = "diagnostics")]
        if keep {
            self.report_drops();
        }
    }

    #[cfg(feature = "diagnostics")]
    fn report_drops(&self) {
        let drops = self.dropped.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some((count, first, last)) = drops {
            tracing::debug!(
                count,
                first,
                last,
                key = %self.key(),
                quad = self.base.is_some(),
                first_request_frame = ?self.first_request_frame(),
                warmed = self.warmed.load(Ordering::Relaxed),
                tier = self.preload_tier(),
                make_kind = self.evidence.make_kind(),
                request_age_ms = ?self.evidence.request_age_ms(),
                budget_wait_us = self.evidence.budget_wait_us.load(Ordering::Relaxed),
                succeeded = matches!(self.made.get(), Some(Some(_))),
                shaders = %self.named(),
                "pipeline: made after draws or dispatches with it were dropped while it was being made"
            );
        }
    }

    // A translator panic must finish the request just like a driver refusal.
    // The worker and synchronous paths can then retire their normal counters.
    fn make_caught(&self) {
        // A draw may have asked for a hydration claim after its disk read
        // failed. Complete that request outside the cache-only restriction.
        super::blobs::on_demand(|| self.make_with(|p| p.make(false)));
    }

    fn make_with(&self, make: impl FnOnce(&Self)) {
        // OnceLock leaves an interrupted translation uninitialized. Publish
        // a terminal result for this PSO only. Preserve any existing answer.
        if let Err(panic) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make(self))) {
            let _ = self.made.set(None);
            std::sync::atomic::fence(Ordering::SeqCst);
            notify_done();
            #[cfg(feature = "diagnostics")]
            self.report_drops();

            // Clear any interrupted warm-only pass, blob name and sampler notes
            // before this same thread takes the next job.
            let _ = super::blobs::unless_on_disk(false, || ());
            forget_described();
            let message = panic.downcast_ref::<String>().map(String::as_str)
                .or_else(|| panic.downcast_ref::<&'static str>().copied())
                .unwrap_or("non-string panic");
            tracing::error!(
                key = %self.key,
                shaders = ?self.shaders,
                panic = message,
                "host pipeline: compilation panicked, marking this pipeline failed"
            );
        }
    }

    /// Keeps the name of the blob it was made from or written to ([`Pending::blob`]).
    fn note_blob(&self, name: Option<&str>) {
        if let Some(name) = name.and_then(super::manifest::hex16) {
            let _ = self.blob.set(name);
        }
    }

    /// Whether its blob is on disk: made again it is loaded, never compiled.
    fn blob_on_disk(&self) -> bool {
        match self.blob.get() {
            Some(name) => super::blobs::on_disk(&super::manifest::to_hex(name)),
            None => hydrate::cached(self),
        }
    }

    /// Whether it is a compute pipeline.
    pub(super) fn computes(&self) -> bool {
        matches!(self.shaders.as_slice(), [only] if only.stage == "compute")
    }

    fn culls(&self) -> bool {
        self.shaders.iter().any(|shader| shader.cull)
    }

    /// Releases a passed-over warming pipeline if no draw asked for it
    /// meanwhile; returns `true` when released.
    fn release_if_unasked(&self) -> bool {
        self.release_unasked(true)
    }

    fn release_unasked(&self, warmed: bool) -> bool {
        let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        let asked = self.asked.load(Ordering::Relaxed) != u64::MAX;
        if !asked {
            #[cfg(feature = "diagnostics")]
            self.evidence.make_kind.store(DropEvidence::UNDECIDED, Ordering::Relaxed);
            self.warmed.store(warmed, Ordering::Relaxed);
            self.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
        }
        !asked
    }

    /// What the host driver compiles for it, one key per shader ([`Queue::pop`]):
    /// the shared container (never freed), and the low bit for a quad mask
    /// variant's pixel stage, which is a program of its own.
    fn stage_keys(&self) -> impl Iterator<Item = (usize, &AtomicU8)> + '_ {
        let quad = self.base.is_some();
        self.shaders.iter().map(move |s| {
            let key = Arc::as_ptr(s) as usize | usize::from(quad && s.stage == "pixel");
            (key, &s.compile_started)
        })
    }

    /// Whether what a draw or dispatch with it would have written can be
    /// lost for good when it is dropped ([`wait_lasting`]): a dispatch's
    /// results are read by later passes and frames, and the title's
    /// decoration bake draws its characters' skin once, while it loads.
    fn lasting(&self) -> bool {
        self.computes()
            || self.shaders.iter().any(|s| crate::draw::BAKE_PIXEL_SHADERS.contains(&s.hash.as_str()))
    }

    /// Whether its shaders draw the title's shadows, by their names
    /// (`crate::cullfirst::shadow_container`): read once, at the first draw
    /// that misses it, never on creation (84,000 containers).
    fn shadow(&self) -> bool {
        match self.shadow.load(Ordering::Relaxed) {
            YES => true,
            NO => false,
            _ => {
                let shadow = self
                    .shaders
                    .iter()
                    .any(|s| s.stage != "compute" && crate::cullfirst::shadow_container(&s.container));
                self.shadow.store(if shadow { YES } else { NO }, Ordering::Relaxed);
                shadow
            }
        }
    }

    /// Whether a draw or dispatch with it waits for it in full and is never
    /// left out while it is made (`crate::viking_drop`): what it writes
    /// lasts ([`Pending::lasting`]), it is in the culling chain
    /// (`crate::cullfirst`), or, with `LARP_SHADOW_WAIT`, it draws shadows
    /// by name or into depth alone (`GraphicsState::is_depth_only`: shadow
    /// maps, cached cascades, prepasses).
    fn blocks_draw(&self) -> bool {
        self.lasting()
            || self.culls()
            || (crate::cullfirst::shadow_wait()
                && (self.graphics_state().is_some_and(GraphicsState::is_depth_only) || self.shadow()))
    }

    /// Graphics state of this pipeline, following `base` for quad-mask
    /// variants whose state lives on the base pipeline.
    fn graphics_state(&self) -> Option<&GraphicsState> {
        self.graphics
            .as_deref()
            .or_else(|| self.base.as_deref().and_then(|b| b.graphics.as_deref()))
    }

    /// Whether this pipeline is a non-lasting depth-tested world geometry,
    /// depth-only/shadow, or quad-mask geometry pipeline that can compile
    /// asynchronously without stalling the frame.
    fn is_async_geometry(&self) -> bool {
        !self.lasting()
            && self
                .graphics_state()
                .is_some_and(GraphicsState::is_depth_tested_geometry)
    }

    #[cfg(feature = "diagnostics")]
    fn first_request_frame(&self) -> Option<u64> {
        let frame = self.asked.load(Ordering::Relaxed);
        (frame != u64::MAX).then_some(frame)
    }

    /// Its shaders with the title's names for them, from their containers
    /// (diagnostics).
    #[cfg(feature = "diagnostics")]
    fn named(&self) -> String {
        let named: Vec<String> = self
            .shaders
            .iter()
            .map(|s| format!("{} {} {}", s.stage, s.hash, entry_name(&s.container).unwrap_or("?")))
            .collect();
        named.join(", ")
    }
}

/// A graphics state's text ([`GraphicsState::describe`]) in short.
pub(super) fn state_of(text: &str) -> u64 {
    use std::hash::Hasher as _;
    let mut h = std::hash::DefaultHasher::new();
    h.write(text.as_bytes());
    h.finish()
}

/// Which pipelines are of a group: those with this state and shaders of the same stages. And a name for its shaders.
pub(super) fn family<'a>(shaders: impl Iterator<Item = (&'a str, &'a str)>, state: u64) -> (u64, u64) {
    use std::hash::Hasher as _;
    let (mut group, mut programs) = (std::hash::DefaultHasher::new(), std::hash::DefaultHasher::new());
    group.write_u64(state);
    for (stage, hash) in shaders {
        group.write(stage.as_bytes());
        programs.write(stage.as_bytes());
        programs.write(hash.as_bytes());
    }
    (group.finish(), programs.finish())
}

/// An earlier run drew with it.
pub(super) fn drew_before(p: &Pending) -> bool {
    prior_draws().contains(p.key())
}

/// A PC with 16 GB has about 1 GB free while it plays, of RAM and of commit, and never the 4 GiB that predictions ask for. A guess there takes a pipeline that is on disk, so a
/// few are made all the same: this many in a run, with this much RAM and commit left.
const LOW_RAM_GUESSES: u64 = 128;
const LOW_GUESS_RAM: u64 = 768 << 20;
const LOW_GUESS_COMMIT: u64 = CRITICAL_BYTES;
static LOW_GUESSED: AtomicU64 = AtomicU64::new(0);
static GUESSES_WITHOUT_ROOM: AtomicU64 = AtomicU64::new(0);

/// Guesses made while RAM was short, and those there was no memory for.
pub(super) fn guesses_short_of_ram() -> (u64, u64) {
    (LOW_GUESSED.load(Ordering::Relaxed), GUESSES_WITHOUT_ROOM.load(Ordering::Relaxed))
}

/// Commit and RAM that are free, in MB, for the log.
pub(super) fn free_mb() -> (u64, u64) {
    avail_memory_headroom().map_or((0, 0), |(commit, ram)| (commit >> 20, ram >> 20))
}

/// `LARP_SHADER_KIN_LOW_RAM=0`: no guesses while RAM is short, as before.
fn low_ram_guesses() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch_on(std::env::var("LARP_SHADER_KIN_LOW_RAM").ok().as_deref()))
}

/// The tier a guess is made in, or none without the memory for it. `low`: how many were made while RAM was short.
fn guess_room(memory: Option<(u64, u64)>, card: Option<crate::cardmem::Figures>, low: u64) -> Option<u8> {
    if prediction_room(memory, card) {
        return Some(TIER_PREDICTED);
    }
    let ram = memory.is_some_and(|(commit, ram)| commit >= LOW_GUESS_COMMIT && ram >= LOW_GUESS_RAM);
    (low < LOW_RAM_GUESSES && ram && card_room(card)).then_some(TIER_LOW_GUESS)
}

/// Has a pipeline made that is only likely to be drawn with ([`super::kin`]): behind all that draws wait for, from its blob, never
/// compiled, and only with memory to spare. Whether it was queued now.
pub(super) fn guess(p: &Arc<Pending>) -> bool {
    if p.base.is_some()
        || p.computes()
        || p.made.get().is_some()
        || p.asked.load(Ordering::Relaxed) != u64::MAX
        || p.queue_state.load(Ordering::Relaxed) != NOT_QUEUED
        || !p.blob_on_disk()
    {
        return false;
    }
    let low = if low_ram_guesses() { LOW_GUESSED.load(Ordering::Relaxed) } else { LOW_RAM_GUESSES };
    let Some(tier) = guess_room(avail_memory_headroom(), crate::cardmem::fresh_figures(), low) else {
        GUESSES_WITHOUT_ROOM.fetch_add(1, Ordering::Relaxed);
        return false;
    };
    if tier == TIER_LOW_GUESS {
        LOW_GUESSED.fetch_add(1, Ordering::Relaxed);
    }
    p.preload_tier.store(tier, Ordering::Relaxed);
    // (It was made for its blob and released at the start. Now it is to stay.)
    p.warmed.store(false, Ordering::Relaxed);
    queue(p);
    true
}

/// What identifies a title pipeline across runs: its shaders, by stage and
/// container hash, and all its graphics state holds.
pub(crate) fn key_of<'a>(shaders: impl Iterator<Item = (&'a str, &'a str)>, graphics: Option<&GraphicsState>) -> String {
    key_with(shaders, &graphics.map(GraphicsState::describe).unwrap_or_default())
}

/// [`key_of`], with the graphics state's text (empty without a state).
fn key_with<'a>(shaders: impl Iterator<Item = (&'a str, &'a str)>, state: &str) -> String {
    let mut key = blake3::Hasher::new();
    for (stage, hash) in shaders {
        key.update(stage.as_bytes());
        key.update(hash.as_bytes());
    }
    key.update(state.as_bytes());
    key.finalize().to_hex()[..32].to_owned()
}

/// The host pipeline [`Pending::make`] ends with for a pipeline, or `None`
/// if it was passed over for its blob and released ([`Pending::release_if_unasked`]).
fn warm_or_make<P>(
    skip: bool,
    describe: impl FnOnce() -> (Option<P>, bool),
    release: impl FnOnce() -> bool,
    make: impl FnOnce() -> Option<P>,
) -> Option<Option<P>> {
    let (made, passed) = if skip { (None, true) } else { describe() };
    if passed {
        if release() {
            return None;
        }
        return Some(make());
    }
    Some(made)
}

/// Which counters a pipeline [`warm_or_make`] passed over adds to:
/// `super::blobs::PASSED_OVER`, and `super::manifest::SKIPPED` when the warm
/// manifest passed it over (`skip`). Neither unless it was `released`.
fn passed_over_counted(skip: bool, released: bool) -> (bool, bool) {
    (released, released && skip)
}

/// Forgets what this thread's last description left for the warm manifest
/// before [`Pending::make`] describes a pipeline.
fn forget_described() {
    let _ = super::blobs::take_last_name();
    let _ = super::samplers::take_run_own();
}

/// The title's name of a shader (`PS_<name>_<hash>_Wrapped`), as its
/// container holds it (diagnostics).
#[cfg(feature = "diagnostics")]
fn entry_name(container: &[u8]) -> Option<&str> {
    const END: &[u8] = b"_Wrapped";
    let end = container.windows(END.len()).position(|w| w == END)? + END.len();
    let start = container[..end]
        .iter()
        .rposition(|b| !(b.is_ascii_alphanumeric() || *b == b'_'))
        .map_or(0, |i| i + 1);
    std::str::from_utf8(&container[start..end]).ok()
}

/// A draw or dispatch with `p` was dropped while it was being made
/// (diagnostics): its first such drop is said at once, with the shaders'
/// names; how many there were, and in which frames, when it is made. (The
/// frame lines' counts of drops by reason cover one second in five.)
#[cfg(feature = "diagnostics")]
pub(crate) fn note_dropped(p: &Pending) {
    let frame = crate::frame::current();
    let mut dropped = p.dropped.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((count, _, last)) = dropped.as_mut() {
        *count += 1;
        *last = frame;
        return;
    }
    *dropped = Some((1, frame, frame));
    drop(dropped);
    tracing::debug!(
        frame,
        lasting = p.lasting(),
        key = %p.key(),
        quad = p.base.is_some(),
        first_request_frame = ?p.first_request_frame(),
        warmed = p.warmed.load(Ordering::Relaxed),
        tier = p.preload_tier(),
        state = ?p.pending_state(),
        make_kind = p.evidence.make_kind(),
        request_age_ms = ?p.evidence.request_age_ms(),
        budget_wait_us = p.evidence.budget_wait_us.load(Ordering::Relaxed),
        shaders = %p.named(),
        "pipeline: a draw or dispatch dropped while it is being made (the first with this pipeline)"
    );
    // Publication may have drained an empty slot between missing() and
    // taking the drops lock. Either side can finish this batch exactly once.
    if p.made.get().is_some() {
        p.report_drops();
    }
}

/// Why a pipeline has no host pipeline (diagnostics): its shaders that do
/// not translate, else "refused" or "being made"; `None` if it has one.
#[cfg(feature = "diagnostics")]
pub(crate) fn missing(p: &Pending) -> Option<String> {
    match p.made.get() {
        Some(Some(_)) => None,
        None => Some("being made".into()),
        Some(None) => {
            let failed: Vec<String> = p
                .shaders
                .iter()
                .filter(|s| matches!(s.translated.get(), Some(None)))
                .map(|s| format!("{} {}", s.stage, s.hash))
                .collect();
            Some(if failed.is_empty() {
                format!("refused {:?}", p.shaders)
            } else {
                failed.join(" + ")
            })
        }
    }
}

/// Graphics pipelines kept for the draws that asked for them, graphics
/// pipelines preloaded into RAM at startup (`graphics_no_depth` + previously
/// drawn), compute pipelines (all kept), and the graphics pipelines released
/// as soon as made because nothing had asked ([`Pending::make`]).
static KEPT_FOR_DRAWS: AtomicU64 = AtomicU64::new(0);
static KEPT_PRELOADED: AtomicU64 = AtomicU64::new(0);
static KEPT_COMPUTE: AtomicU64 = AtomicU64::new(0);
static RELEASED: AtomicU64 = AtomicU64::new(0);

/// Signalled whenever a worker has made a pipeline.
static DONE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());
/// Active waiters sleeping on [`DONE`], updated with `SeqCst` so
/// [`notify_done`] skips locking [`DONE`] when 0 without losing a wakeup (`#4037`).
static DONE_WAITERS: AtomicUsize = AtomicUsize::new(0);

struct DoneWaiter;
impl DoneWaiter {
    fn enter() -> Self {
        DONE_WAITERS.fetch_add(1, Ordering::SeqCst);
        Self
    }
}
impl Drop for DoneWaiter {
    fn drop(&mut self) {
        DONE_WAITERS.fetch_sub(1, Ordering::SeqCst);
    }
}

fn notify_done() {
    if DONE_WAITERS.load(Ordering::SeqCst) != 0 {
        let (lock, done) = &DONE;
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        done.notify_all();
    }
}

/// Waiting allowed per title frame, over all threads.
const WAIT_BUDGET: Duration = Duration::from_millis(500);

/// Pipelines queued and not made yet.
static WAITING: AtomicU64 = AtomicU64::new(0);

/// Pipelines queued and not made yet (for the frame line).
pub(crate) fn waiting() -> u64 {
    WAITING.load(Ordering::Relaxed)
}

/// `LARP_QUAD_PREWARM` (`super::prewarm_quad`): queues the quad mask
/// variant `q` behind the asked-for pipelines before any draw asks for it,
/// and keeps it once made (as the variants an earlier run's list names,
/// [`created`]: `TIER_DRAWN`, under the drawn preload's RAM floor), so the
/// title's first screen-door fade with it finds it made instead of being
/// drawn whole. Nothing waits for it. Returns whether it was queued now.
pub(crate) fn prewarm(q: &Arc<Pending>) -> bool {
    if q.base.is_none()
        || q.made.get().is_some()
        || q.warmed.load(Ordering::Relaxed)
        || q.queue_state.load(Ordering::Relaxed) != NOT_QUEUED
    {
        return false;
    }
    q.mark_preload_drawn();
    queue(q);
    true
}

/// Non-blocking peek: returns the host pipeline only if already compiled,
/// without queuing, waiting, or advancing drop/quad tracking.
pub(crate) fn peek(p: &Arc<Pending>) -> Option<&HostPipeline> {
    p.made.get().and_then(Option::as_ref)
}

/// A title object's local bind target. Only successful, non-evictable
/// results can bypass the shared request, history and cold-book paths.
pub(super) struct Binding {
    cached: AtomicPtr<HostPipeline>,
    pending: Arc<Pending>,
}

impl Binding {
    pub(super) fn new(pending: Arc<Pending>) -> Self {
        Self { cached: AtomicPtr::new(std::ptr::null_mut()), pending }
    }

    pub(super) fn pending(&self) -> &Arc<Pending> {
        &self.pending
    }

    pub(super) fn quad(&self) -> Self {
        Self::new(shared_quad(&self.pending))
    }

    #[inline]
    fn cached(&self) -> Option<&HostPipeline> {
        // SAFETY: resolve only publishes a borrow from our own Pending's
        // boxed slot when it is never let go as cold. The Arc keeps
        // that slot alive for the lifetime of this borrow. Racing first
        // binds publish the same immutable address.
        unsafe { self.cached.load(Ordering::Acquire).as_ref() }
    }

    #[inline]
    pub(super) fn peek(&self) -> Option<&HostPipeline> {
        // Never publish a peek: the first real bind must still record history.
        self.cached().or_else(|| peek(&self.pending))
    }

    #[inline]
    pub(super) fn ready(&self) -> Option<&HostPipeline> {
        self.cached().or_else(|| self.resolve())
    }

    #[inline(never)]
    fn resolve(&self) -> Option<&HostPipeline> {
        let host = ready(&self.pending)?;
        // One never let go stays where it is: its later binds skip all this.
        if cold_touch(&self.pending) {
            self.cached.store(std::ptr::from_ref(host).cast_mut(), Ordering::Release);
        }
        Some(host)
    }
}

/// The host pipeline if it is made (or is made within the frame's budget);
/// queues it on first use.
fn ready(p: &Arc<Pending>) -> Option<&HostPipeline> {
    if let Some(made) = p.made.get() {
        if p.asked.load(Ordering::Relaxed) == u64::MAX {
            let frame = crate::frame::current();
            if p.asked.compare_exchange(u64::MAX, frame, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
                if !p.computes() {
                    super::created::note_drawn(&p.key, p.base.as_ref().map(|base| base.key.as_str()));
                    super::kin::drawn(p.base.as_ref().unwrap_or(p));
                }
            }
        }
        return made.as_ref();
    }
    let frame = crate::frame::current();
    let first = p.asked.load(Ordering::Relaxed) == u64::MAX
        && p.asked.compare_exchange(u64::MAX, frame, Ordering::Relaxed, Ordering::Relaxed).is_ok();
    if first {
        #[cfg(feature = "diagnostics")]
        let _ = p.evidence.requested_at.set(Instant::now());
        if !p.computes() {
            super::created::note_drawn(&p.key, p.base.as_ref().map(|base| base.key.as_str()));
            super::kin::drawn(p.base.as_ref().unwrap_or(p));
        }
    }
    if ask_again(first, workers(), p.queue_state.load(Ordering::Relaxed)) {
        start(p, REQUESTED);
    }
    wait_until_ready(p, frame);
    let result = p.made.get();
    #[cfg(feature = "replay")]
    if result.is_none() && crate::capture::folder().is_some() {
        // A queue snapshot cannot distinguish a missing base draw from a
        // quad variant using its base fallback. Bound the visual trace.
        static MISSES: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
        let mut seen = MISSES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        if seen.len() < 128 && !seen.contains(p.key()) {
            seen.insert(p.key().to_owned());
            drop(seen);
            tracing::info!(
                frame, key = %p.key(), geometry = p.is_async_geometry(), tier = p.preload_tier(),
                warmed = p.warmed.load(Ordering::Relaxed), state = ?p.pending_state(), quad = p.base.is_some(),
                "capture: requested pipeline still unavailable"
            );
        }
    }
    result?.as_ref()
}

/// Whether an ask takes the queue's lock ([`start`]). The `first` ask
/// always does: a worker may be about to release the pipeline it makes
/// with nothing asking ([`Pending::make`]), and the lock orders the two.
/// A later ask that finds it asked for already (`REQUESTED`) or being made
/// (`MAKING`) would change nothing under it: the first ask's lock already
/// told the worker it is asked for, so it is kept. In the `making=6..19`
/// spikes of a fight's first effects every draw with one of them took the
/// lock the workers pop under, each frame, for nothing.
fn ask_again(first: bool, workers: bool, state: u8) -> bool {
    first || !workers || !matches!(state, REQUESTED | MAKING)
}

fn wait_until_ready(p: &Arc<Pending>, frame: u64) {
    // A non-lasting quad mask variant has a made base pipeline to fall back
    // to (`draw::State::quad_pipeline` draws with it): the same geometry,
    // drawn whole for the frames until the variant is made in the
    // background, instead of the title thread waiting seconds for a
    // compile (`LARP_QUAD_VARIANT_WAIT_BOUNDED`).
    let culls = p.culls();
    let optional_quad = p.base.is_some() && !culls && !p.lasting() && !wait_all_graphics();
    if culls {
        wait_for(p, frame);
    } else if p.evicted.load(Ordering::Relaxed) {
        // Let go as cold and drawn again before a worker made it again
        // ([`again`]): its blob is on disk, made in milliseconds. Never left
        // out, nor a fade drawn whole: it was drawn before, and is wanted.
        if waits_for_all() {
            wait_for(p, frame);
        } else {
            wait(p, frame);
        }
    } else if optional_quad && !quad_variant_waits() {
        // Already requested. A quad never consumes the base effect budget.
        if p.made.get().is_none() {
            QUAD_FALLBACKS.fetch_add(1, Ordering::Relaxed);
        }
    } else if let Some(budget) = viking_budget(p) {
        // Wave 6H (`crate::viking_drop`): a gunfight's new muzzle flash,
        // smoke, decal or light waits at most the frame's small budget and
        // is left out while the workers make its pipeline, for its grace;
        // past it the next ask waits in full (`dropped_once`).
        wait_budgeted(p, frame, budget);
        if p.made.get().is_none() {
            VIKING_LEFT_OUT.fetch_add(1, Ordering::Relaxed);
            if crate::viking_drop::over(Arc::as_ptr(p) as usize) {
                p.dropped_once.store(true, Ordering::Relaxed);
                VIKING_GRACE_OVER.fetch_add(1, Ordering::Relaxed);
            }
        }
    } else if optional_quad && quad_variant_wait_bounded() {
        if !waits_for_all() || !p.is_async_geometry() {
            wait_quad_bounded(p, frame);
        }
    } else if p.slow.load(Ordering::Relaxed) {
        wait(p, frame);
    } else if waits_for_all() {
        // Shadows drawn beside a colour target are world geometry by their
        // state, and were left out with no wait at all: a cached one stays
        // without its caster (`LARP_SHADOW_WAIT`).
        if !p.is_async_geometry() || wait_all_graphics() || p.blocks_draw() {
            wait_for(p, frame);
        }
    } else {
        wait(p, frame);
        if p.made.get().is_none() && p.lasting() && p.asked.load(Ordering::Relaxed) == frame {
            wait_lasting(p, frame);
        }
    }
}

/// `LARP_WAIT_PIPELINES=1` forces synchronous waits even on depth-tested world
/// geometry and shadow PSOs (useful for deterministic benchmarks or debugging).
fn wait_all_graphics() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_WAIT_PIPELINES").is_some_and(|v| v == "1"))
}

/// Draws left out within their pipeline's grace (`crate::viking_drop`),
/// pipelines whose grace ran out, and the microseconds waited within the
/// budget ([`wait_budgeted`]).
static VIKING_LEFT_OUT: AtomicU64 = AtomicU64::new(0);
static VIKING_GRACE_OVER: AtomicU64 = AtomicU64::new(0);
static VIKING_WAITED_US: AtomicU64 = AtomicU64::new(0);

/// Frames presented before gameplay counts as begun (with no startup hold
/// and no render-phase wait, [`bulk_building`]): the in-play worker cap
/// ([`in_play_worker_cap`]), the budgeted wait ([`viking_budget`]) and the
/// idle hydration (`hydrate`) apply only past it.
const IN_PLAY_AFTER_PRESENTS: u64 = 120;

/// Whether gameplay has begun ([`IN_PLAY_AFTER_PRESENTS`]).
fn in_play(bulk: bool, presented: u64) -> bool {
    !bulk && presented >= IN_PLAY_AFTER_PRESENTS
}

pub(super) fn in_play_now() -> bool {
    in_play(bulk_building(), crate::queue::presented())
}

/// The frame's budget a draw with `p` waits in, if it takes the budgeted
/// path ([`viking_applies`]).
fn viking_budget(p: &Pending) -> Option<Duration> {
    let budget = pipeline_wait_budget()?;
    viking_applies(
        p.base.is_some(),
        p.dropped_once.load(Ordering::Relaxed),
        wait_all_graphics(),
        in_play_now(),
        || p.blocks_draw(),
    )
    .then_some(budget)
}

/// Whether a draw whose pipeline is being made waits only the frame's small
/// budget and is left out past it (Wave 6H, LMB v0.6.3 `budgeted_wait`):
/// not for a quad mask variant (its base is drawn meanwhile, the quad
/// branches of [`wait_until_ready`]), not once its grace ran out
/// (`dropped_once`), not with `LARP_WAIT_PIPELINES=1`, not before gameplay
/// (a load's one-time setup draws wait in full), and never for a pipeline
/// that `blocks` (compute, bakes, the culling chain, shadows and depth-only
/// passes, [`Pending::blocks_draw`]; asked last, it may read the shaders'
/// names once).
fn viking_applies(quad: bool, dropped_once: bool, wait_all: bool, in_play: bool, blocks: impl FnOnce() -> bool) -> bool {
    !quad && !dropped_once && !wait_all && in_play && !blocks()
}

fn parse_wait_budget(raw: Option<&str>) -> Option<Duration> {
    let ms = raw?.trim().parse::<u64>().ok()?;
    (ms > 0).then(|| Duration::from_millis(ms))
}

/// The per-frame wait budget of the budgeted path (`LARP_PIPELINE_WAIT_MS`;
/// unset, 1 ms while `crate::viking_drop`'s grace is on; `0` or the grace
/// off with it unset: the default waits).
fn pipeline_wait_budget() -> Option<Duration> {
    static BUDGET: OnceLock<Option<Duration>> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        let budget =
            parse_wait_budget(crate::viking_drop::budget(std::env::var("LARP_PIPELINE_WAIT_MS").ok()).as_deref());
        if let Some(d) = budget {
            tracing::info!(
                budget_us = d.as_micros() as u64,
                "pipelines: in play, a graphics draw whose pipeline is being made waits this much a frame at most \
                 and is left out while the workers make it (LARP_PIPELINE_WAIT_MS, VIKING_PIPELINE_DROP_MS)"
            );
        }
        budget
    })
}

/// Waits up to `budget` per title frame (shared across all threads) for a
/// worker to finish `p`. A bounded wait must not promote an entire compile
/// that may outlive the wait by hundreds of milliseconds.
fn wait_budgeted(p: &Arc<Pending>, frame: u64, budget: Duration) {
    let _zone = larp_tracy::zone!("pipeline: budgeted worker wait");
    static SPENT: FrameBudget = FrameBudget::new();
    if p.made.get().is_some() {
        return;
    }
    let left = SPENT.take(frame, budget);
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    until_made(p, left);
    let elapsed = started.elapsed();
    SPENT.give_back(frame, left, elapsed);
    let us = elapsed.as_micros() as u64;
    VIKING_WAITED_US.fetch_add(us, Ordering::Relaxed);
    crate::host::note_hitch_us(crate::host::HITCH_PSO_WAIT, us);
}

/// Optional quad variants use the base immediately unless waiting is requested.
fn quad_variant_waits() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = quad_variant_wait_requested(std::env::var("LARP_QUAD_VARIANT_WAIT").ok().as_deref());
        if on {
            tracing::info!("pipelines: draws wait for their quad mask variant being made (LARP_QUAD_VARIANT_WAIT)");
        }
        on
    })
}

/// `LARP_QUAD_VARIANT_WAIT_BOUNDED` (default on; `0`/`off` restores the
/// wait however long it takes): with `LARP_QUAD_VARIANT_WAIT` on, a draw
/// waits for its non-lasting quad mask variant only within a small budget
/// per frame (`LARP_QUAD_VARIANT_WAIT_MS`, [`wait_quad_bounded`]) and falls
/// back to the base pipeline past it.
fn quad_variant_wait_bounded() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switch_on(std::env::var("LARP_QUAD_VARIANT_WAIT_BOUNDED").ok().as_deref());
        let budget = quad_variant_wait_budget();
        tracing::info!(
            on,
            budget_ms = budget.as_millis() as u64,
            "pipelines: draws wait for a quad mask variant only within a per-frame budget, then use the base \
             pipeline until it is made (LARP_QUAD_VARIANT_WAIT_BOUNDED, LARP_QUAD_VARIANT_WAIT_MS)"
        );
        on
    })
}

/// `LARP_QUAD_VARIANT_WAIT_MS`, read once.
fn quad_variant_wait_budget() -> Duration {
    static BUDGET: OnceLock<Duration> = OnceLock::new();
    *BUDGET.get_or_init(|| parse_quad_wait_ms(std::env::var("LARP_QUAD_VARIANT_WAIT_MS").ok().as_deref()))
}

/// A wait budget one frame's threads share: a thread takes what is left
/// of it and gives back what it did not use (as [`wait`]'s).
#[derive(Debug)]
struct FrameBudget {
    // While one thread has the entire remainder, subsequent draws can skip
    // the accounting lock. Only take/give_back under the lock can grant time.
    reserved: AtomicU64,
    state: Mutex<(u64, Duration)>,
}

impl FrameBudget {
    const fn new() -> Self {
        Self { reserved: AtomicU64::new(u64::MAX), state: Mutex::new((0, Duration::ZERO)) }
    }

    fn take(&self, frame: u64, budget: Duration) -> Duration {
        if budget.is_zero() || self.reserved.load(Ordering::Acquire) == frame {
            return Duration::ZERO;
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // A recorder delayed after sampling frame::current must not reopen
        // an older frame and grant a second budget to the current one.
        if frame < state.0 {
            return Duration::ZERO;
        }
        let left = if frame == state.0 { budget.saturating_sub(state.1) } else { budget };
        *state = (frame, budget);
        self.reserved.store(frame, Ordering::Release);
        left
    }

    fn give_back(&self, frame: u64, left: Duration, elapsed: Duration) {
        if elapsed >= left {
            return;
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.0 == frame {
            state.1 -= left - elapsed;
            self.reserved.store(u64::MAX, Ordering::Release);
        }
    }
}

/// Draws that fell back to their base pipeline as their quad mask variant
/// was not made within the budget ([`wait_quad_bounded`]), and the
/// microseconds waited for variants within it.
static QUAD_FALLBACKS: AtomicU64 = AtomicU64::new(0);
static QUAD_WAITED_US: AtomicU64 = AtomicU64::new(0);

/// Waits for the non-lasting quad mask variant `p` only in the frame that
/// first asked for it, within what is left of the frame's budget
/// ([`quad_variant_wait_budget`]), with it put at the front of the queue
/// for the workers; never made on this thread (a compile can take
/// seconds). Past it the draw uses the variant's base pipeline, which is
/// made (a variant is asked for only by a draw of its base), until a
/// worker has made the variant.
fn wait_quad_bounded(p: &Arc<Pending>, frame: u64) {
    static SPENT: FrameBudget = FrameBudget::new();
    if p.made.get().is_some() {
        return;
    }
    let left = if p.asked.load(Ordering::Relaxed) == frame {
        SPENT.take(frame, quad_variant_wait_budget())
    } else {
        Duration::ZERO
    };
    if !left.is_zero() {
        let _zone = larp_tracy::zone!("pipeline: wait for a quad mask variant (bounded)");
        // Ahead of the asked-for ones (only while it is waited for: a draw
        // that falls back puts nothing in the queue again).
        let started = Instant::now();
        bump(p);
        until_made(p, left.saturating_sub(started.elapsed()));
        let elapsed = started.elapsed();
        SPENT.give_back(frame, left, elapsed);
        let us = elapsed.as_micros() as u64;
        QUAD_WAITED_US.fetch_add(us, Ordering::Relaxed);
        crate::host::note_hitch_us(crate::host::HITCH_PSO_WAIT, us);
    }
    if p.made.get().is_none() {
        let fallbacks = QUAD_FALLBACKS.fetch_add(1, Ordering::Relaxed) + 1;
        if fallbacks == 1 {
            tracing::info!(
                frame,
                key = %p.key(),
                "pipeline: a quad mask variant is still being made; its draws use the base pipeline until it is \
                 (the first; LARP_QUAD_VARIANT_WAIT_BOUNDED)"
            );
        }
    }
}

/// Quad mask variant fallbacks to the base pipeline and the milliseconds
/// waited within the budget, since the start ([`wait_quad_bounded`]).
fn quad_wait_counts() -> (u64, u64) {
    (QUAD_FALLBACKS.load(Ordering::Relaxed), QUAD_WAITED_US.load(Ordering::Relaxed) / 1000)
}

/// For `crate::cutlog`: draws left out ([`crate::viking_drop`]), and draws
/// with their base pipeline in place of a variant not made yet.
pub(crate) fn cut_counts() -> [u64; 2] {
    [&VIKING_LEFT_OUT, &QUAD_FALLBACKS].map(|n| n.load(Ordering::Relaxed))
}

/// Whether a draw or dispatch waits beyond the frame's budget, up to
/// the in-world stall limit. On where the title's watchdog can be fed
/// ([`feed_watchdog_at`]: this build of the title); otherwise the frame's
/// budget ([`wait`]) and the waits past it ([`wait_lasting`]).
///
/// Two cold runs dropped the first frames of work the title
/// sets up once and then carries from frame to frame (hair strands, the
/// sky's and the lights' caches), and stayed wrong minutes after every
/// pipeline was made (hair broken, the scene darker); a warm run,
/// same build, dropped almost nothing and was right. A warm run's late
/// pipeline is rare (18 first drops in all of it) and costs one load or
/// compile (a tenth of a second mostly; graphics ones are made on the
/// waiting thread), so it is waited for too.
fn waits_for_all() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = HEARTBEAT.load(Ordering::Relaxed) != 0;
        tracing::info!(
            on,
            "pipelines: extended draw and dispatch waits where the title's watchdog is fed"
        );
        on
    })
}

/// The title's watchdog heartbeat (0: not known for this build).
static HEARTBEAT: AtomicUsize = AtomicUsize::new(0);

/// The title's watchdog heartbeat is at `at` (`larp_loader::watchdog_heartbeat`).
pub(crate) fn feed_watchdog_at(at: usize) {
    HEARTBEAT.store(at, Ordering::Relaxed);
    feeder();
}

/// Whether the watchdog is fed for the whole run and not only while a title
/// thread waits for a pipeline: with GPU-based validation on
/// (`LARP_D3D12_GBV` with the debug layer; `crate::host`). Validation
/// patches every shader, a pipeline's first use then takes a third of a
/// second to a second with no title thread in [`wait_for`], and the
/// world's first frame outlasts the watchdog's 30 seconds (one run
/// was ended by the watchdog). A frame's time under validation
/// says nothing the watchdog should judge.
fn feeds_always() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os("LARP_D3D12_DEBUG").is_some()
            && std::env::var_os("LARP_D3D12_GBV").is_some()
    })
}

/// Title threads waiting in [`wait_for`] now.
static IN_WAIT: AtomicU64 = AtomicU64::new(0);

/// A stretch of time in which title threads waited for pipelines
/// ([`wait_for`]), from the first wait to the last one's end with less
/// than a second between waits.
struct Episode {
    began: Instant,
    frame: u64,
    /// Library loads and compiles so far when it began, and those made by
    /// title threads ([`MADE_HERE`]).
    made: u64,
    here: u64,
    waits: u64,
    longest: Duration,
    /// When the last wait ended (`None` while one is under way).
    ended: Option<Instant>,
    /// When it was last said while under way ([`tell_episode`]).
    told: Option<Instant>,
}

static EPISODE: Mutex<Option<Episode>> = Mutex::new(None);

/// Library loads and compiles so far.
fn made_so_far() -> u64 {
    super::blobs::MADE.load(Ordering::Relaxed) + super::blobs::LOADED.load(Ordering::Relaxed)
}

/// Episodes under a second, and their milliseconds (said in the
/// "host pipelines: all made" line).
static SHORT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Waits for `p` with the watchdog fed ([`feeder`]). While the adaptive
/// cache trimmer is still cold, leave in-world compiles on workers: a driver call on
/// this thread cannot be interrupted when the wait expires.
///
/// A compute pipeline is made here too, not put at the front of the queue
/// for a worker: in one cold run a thread that waited hid the title's next
/// dispatch, so one pipeline was made at a time (240 compute
/// pipelines, one or two in flight, 7 of the 8 workers idle). With every
/// pipeline queued at creation ([`created`]) the workers are all busy, and
/// a pipeline put at the front waited for one of them to come free; made
/// here, the title's next need is a compiler of its own beside the
/// workers. (The budgeted waits leave compute to the workers: a compile
/// can take many seconds, and those waits can end.)
fn wait_for(p: &Arc<Pending>, frame: u64) {
    let _zone = larp_tracy::zone!("pipeline: wait until made");
    feeder();
    if IN_WAIT.fetch_add(1, Ordering::Relaxed) == 0 {
        let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
        match episode.as_mut() {
            Some(e) => e.ended = None,
            None => {
                *episode = Some(Episode {
                    began: Instant::now(),
                    frame,
                    made: made_so_far(),
                    here: MADE_HERE.load(Ordering::Relaxed),
                    waits: 0,
                    longest: Duration::ZERO,
                    ended: None,
                    told: None,
                })
            }
        }
    }
    let started = Instant::now();
    let startup = recovering_preloads();
    let made_here_flag = inline_allowed(startup) && claim(p);
    if made_here_flag {
        let _noted = crate::stall::doing(crate::stall::Doing::PipelineMake, frame);
        make_here(p);
    } else if p.made.get().is_none() {
        let _noted = crate::stall::doing(crate::stall::Doing::PipelineWait, frame);
        // The title stands still for this one: made next, not behind every
        // one asked for before it that nothing waits for.
        bump(p);
        wait_for_worker(p, frame, started, worker_wait_limit(p, startup));
    }
    let waited = started.elapsed();
    crate::host::note_hitch_us(crate::host::HITCH_PSO_WAIT, waited.as_micros() as u64);
    if waited >= Duration::from_millis(50) {
        let kind = if p.computes() {
            "compute"
        } else if p.lasting() {
            "bake"
        } else if p
            .graphics_state()
            .is_some_and(GraphicsState::is_depth_tested_geometry)
        {
            "graphics_depth"
        } else {
            "graphics_no_depth"
        };
        let rts = p
            .graphics_state()
            .map_or(0, |g| g.targets.NumRenderTargets);
        tracing::info!(
            ms = waited.as_millis() as u64,
            kind,
            rts,
            made_here = made_here_flag,
            frame,
            being_made = waiting(),
            shaders = ?p.shaders,
            key = %p.key(),
            prior_draw = prior_draws().contains(p.key()),
            tier = p.preload_tier(),
            warmed = p.warmed.load(Ordering::Relaxed),
            "pipeline: stall on draw/dispatch"
        );
    }
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = episode.as_mut() {
        e.waits += 1;
        e.longest = e.longest.max(waited);
        if IN_WAIT.fetch_sub(1, Ordering::Relaxed) == 1 {
            e.ended = Some(Instant::now());
        }
    } else {
        IN_WAIT.fetch_sub(1, Ordering::Relaxed);
    }
}

fn process_memory_mb() -> (usize, usize) {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: the extended counters start with the base structure, and
    // the byte count covers the entire writable buffer.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut c).cast(), c.cb) };
    (c.WorkingSetSize >> 20, c.PrivateUsage >> 20)
}

const FIRST_WARNING: Duration = Duration::from_secs(5);

fn warning_due(elapsed: Duration, next: &mut Duration) -> bool {
    if elapsed < *next {
        return false;
    }
    *next *= 2;
    true
}

fn worker_wait_limit(p: &Pending, startup: bool) -> Option<Duration> {
    // Missing a cull leaves indirect draws reading another frame's counts.
    if startup || p.culls() {
        return None;
    }
    let limit = Duration::from_secs(if p.lasting() { 10 } else { 4 });
    Some(if p.blocks_draw() { limit.max(lasting_wait()) } else { limit })
}

/// `LARP_LASTING_WAIT_S`: the seconds work that is written once and read for
/// long ([`Pending::blocks_draw`]: a dispatch, a decoration bake, a cached
/// shadow) waits for its pipeline in play before it is left out. `0`: as
/// before, 10 s for dispatches and bakes and 4 s for shadows.
///
/// Some of it the title runs once (a character's skin and hair as it loads,
/// the sky's and the lights' caches): left out, the picture stays wrong until
/// that is next loaded, for minutes in two cold runs. Compute programs took
/// one driver up to 14 s to compile, a slower CPU takes longer, and the
/// workers may be at two others when one is asked for: 10 s gave up on work
/// that was about to be ready, and each later frame waited up to half a second
/// for the same pipeline anyway ([`wait`]). The limit is there for a compile
/// that never ends; every other wait is over with its pipeline.
const LASTING_WAIT_S: u64 = 120;

fn parse_lasting_wait(configured: Option<&str>) -> Duration {
    Duration::from_secs(configured.and_then(|v| v.trim().parse().ok()).unwrap_or(LASTING_WAIT_S))
}

/// [`LASTING_WAIT_S`] or what `LARP_LASTING_WAIT_S` sets, read once.
fn lasting_wait() -> Duration {
    static LIMIT: OnceLock<Duration> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        let limit = parse_lasting_wait(std::env::var("LARP_LASTING_WAIT_S").ok().as_deref());
        tracing::info!(
            s = limit.as_secs(),
            "pipelines: dispatches, decoration bakes and shadows wait at least this long for theirs before they are \
             left out (LARP_LASTING_WAIT_S)"
        );
        limit
    })
}

struct BlockingWait<'a>(&'a Pending);

impl<'a> BlockingWait<'a> {
    fn enter(p: &'a Pending) -> Self {
        // Paired with owner publication in PipelineOwnerGuard::begin.
        // Either the worker sees the waiter or donation sees the owner.
        p.blocking.fetch_add(1, Ordering::SeqCst);
        Self(p)
    }
}

impl Drop for BlockingWait<'_> {
    fn drop(&mut self) {
        self.0.blocking.fetch_sub(1, Ordering::Release);
    }
}

fn wait_for_worker(p: &Pending, frame: u64, started: Instant, limit: Option<Duration>) {
    let _blocking = BlockingWait::enter(p);
    let _waiter = DoneWaiter::enter();
    let (lock, done) = &DONE;
    let mut said = FIRST_WARNING;
    while p.made.get().is_none() {
        // A start that was given up on ([`Patience`]) bounds the waits that
        // began before it too.
        let limit = limit.or_else(|| {
            if STARTUP_GAVE_UP.load(Ordering::Relaxed) { worker_wait_limit(p, false) } else { None }
        });
        let elapsed = started.elapsed();
        if elapsed >= Duration::from_secs(1) {
            drivercache::long_wait();
        }
        if warning_due(elapsed, &mut said) {
            let (working_set_mb, private_mb) = process_memory_mb();
            tracing::warn!(
                s = elapsed.as_secs(), key = %p.key(), frame, working_set_mb, private_mb,
                mapped_mb = drivercache::last_mapped_mb(), being_made = waiting(), shaders = ?p.shaders,
                "pipeline: a draw or dispatch is still waiting for it"
            );
        }
        if limit.is_some_and(|max| elapsed >= max) {
            if p.made.get().is_none() && !p.slow.swap(true, Ordering::Relaxed) {
                tracing::warn!(
                    key = %p.key(), frame, s = elapsed.as_secs(), lasting = p.lasting(),
                    "pipeline: world wait expired, dropping work until ready; hair or lighting may stay incorrect"
                );
            }
            break;
        }
        boost_pipeline_owner(p);
        // Keep diagnostics and priority donation outside the completion
        // lock. Recheck publication under it before going to sleep.
        let held = lock.lock().unwrap_or_else(|e| e.into_inner());
        if p.made.get().is_some() || (limit.is_some() && p.slow.load(Ordering::Relaxed)) {
            break;
        }
        let mut delay = Duration::from_secs(1);
        if let Some(max) = limit {
            delay = delay.min(max.saturating_sub(started.elapsed()));
        }
        drop(done.wait_timeout(held, delay).unwrap_or_else(|e| e.into_inner()));
    }
}

/// Ends the episode if no wait is under way and the last ended a second
/// ago or more: said in a line if it took a second or more.
fn end_episode() {
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_ref() else { return };
    let Some(ended) = e.ended else { return };
    if IN_WAIT.load(Ordering::Relaxed) != 0 || ended.elapsed() < Duration::from_secs(1) {
        return;
    }
    let took = ended.duration_since(e.began);
    if took >= Duration::from_secs(1) {
        tracing::debug!(
            frames_begun_meanwhile = crate::frame::current().saturating_sub(e.frame),
            first_frame = e.frame,
            s = format_args!("{:.1}", took.as_secs_f64()),
            pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
            waits = e.waits,
            longest_s = format_args!("{:.1}", e.longest.as_secs_f64()),
            still_being_made = waiting(),
            "pipelines: title threads waited for pipelines being made"
        );
    } else {
        SHORT[0].fetch_add(1, Ordering::Relaxed);
        SHORT[1].fetch_add(took.as_millis() as u64, Ordering::Relaxed);
    }
    *episode = None;
}

/// Says an episode under way every 30 s (its end is said by
/// [`end_episode`]; in one run it never ended, and no single wait reached
/// the minute that [`wait_for`] warns at): how long so far, the pipelines
/// made meanwhile (by anyone: loaded or compiled), and who is making what.
fn tell_episode() {
    const EVERY: Duration = Duration::from_secs(30);
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_mut() else { return };
    if e.told.unwrap_or(e.began).elapsed() < EVERY {
        return;
    }
    e.told = Some(Instant::now());
    let workers = WORKERS.load(Ordering::Relaxed);
    let busy = BUSY.load(Ordering::Relaxed);
    tracing::debug!(
        s = e.began.elapsed().as_secs(),
        first_frame = e.frame,
        frames_begun_meanwhile = crate::frame::current().saturating_sub(e.frame),
        pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
        made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
        waits_ended = e.waits,
        title_threads_waiting = IN_WAIT.load(Ordering::Relaxed),
        title_threads_making = HERE_NOW.load(Ordering::Relaxed),
        workers_making = busy,
        workers_idle = workers.saturating_sub(busy),
        being_made = waiting(),
        "pipelines: title threads are waiting for pipelines being made (every 30 s while it lasts)"
    );
}

/// Starts, once, the thread that feeds the title's watchdog twice a second
/// while pipelines are queued or being made ([`WAITING`]) or a title thread
/// waits for one, or all the time ([`feeds_always`]) (its heartbeat changes,
/// as when the title advances: the watchdog ends the title after 30 seconds
/// without a change), and ends the wait episodes ([`end_episode`]).
///
/// While the queue is not empty, and not only while a title thread waits
/// in here: at its start the title maps its memory pool for some hundred
/// frames' worth of time without ending a frame, in no call of ours, and
/// that stretch grows with what the workers compile beside it (2.3 s with
/// every pipeline loaded from its blob in one run; with the blobs refused
/// and compiled anew, 88 s in another, and three more were ended by
/// the watchdog 30 s into it with no wait of ours under way).
fn feeder() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new().name("larp-watchdog-feed".into()).spawn(|| {
            let mut fed = false;
            loop {
                std::thread::sleep(Duration::from_millis(500));
                if !recovering_preloads() && HERE_STARTS.has_long_compile(Instant::now()) {
                    drivercache::long_wait();
                }
                let at = HEARTBEAT.load(Ordering::Relaxed);
                if at != 0
                    && (WAITING.load(Ordering::Relaxed) != 0
                        || IN_WAIT.load(Ordering::Relaxed) != 0
                        || AT_PHASES.load(Ordering::Relaxed)
                        || cache_needs_watchdog(
                            WARMING_CACHE.load(Ordering::Relaxed), PROBING_CACHE.load(Ordering::Acquire),
                        )
                        || crate::stall::feeds_title_watchdog()
                        || feeds_always())
                {
                    // SAFETY: the heartbeat of this build of the title
                    // (`larp_loader::watchdog_heartbeat`), an aligned
                    // 8-byte value in its mapped data; the title only
                    // stores times there and compares them.
                    unsafe { (*(at as *const AtomicU64)).fetch_add(1, Ordering::Relaxed) };
                    FEEDS.fetch_add(1, Ordering::Relaxed);
                    if !fed {
                        fed = true;
                        if feeds_always() {
                            tracing::info!("title's watchdog: fed for the whole run (GPU-based validation is on)");
                        } else {
                            tracing::info!("title's watchdog: fed while pipelines are being made");
                        }
                    }
                }
                end_episode();
                tell_episode();
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "title's watchdog: no thread to feed it");
        }
    });
}

/// Times the watchdog was fed ([`feeder`]).
static FEEDS: AtomicU64 = AtomicU64::new(0);

/// The waits past the frame's budget ([`wait_lasting`]) go only to work
/// the title asks for once (as first made they did not):
///
/// - Only in the frame a pipeline is first asked for. A program the title
///   runs every frame asks again in the next one and loses one frame's
///   output; one it runs once has no next frame. At world entry in one cold run
///   753 pipelines' lasting work and 562 others
///   were dropped in one frame; "made after drops" showed most of them
///   running every frame (CS_ComputeImposterTransform: 16,294 dispatches
///   dropped over 54 frames), and 15 of the 17 waits were lost, at
///   4 s a frame, until the 60 s the run had were gone.
/// - The pipeline waited for goes to the front of the queue: it waited
///   behind the 1,145 asked for before it, which a 4 s wait cannot outlast.
/// - In place of 60 s per run: waits bank a quarter of the time that
///   passes, up to this, so later once-work (a character baked as it
///   streams in) still finds some, and frames are held for no more than a
///   quarter of any long stretch.
const LASTING_BANK: Duration = Duration::from_secs(8);

/// Puts `p`, asked for and not taken by a worker yet, at the front of the queue.
fn bump(p: &Arc<Pending>) {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).bump(p);
}

/// A draw or dispatch keeps what it would write when its pipeline is still
/// being made:
///
/// - A graphics pipeline no worker has taken yet is made by the title's
///   thread that waits for it, within the frame's wait ([`wait`]), not
///   behind the queued ones. In one run the workers were
///   at the compute programs a change had made new (1,757 queued), and the
///   decoration bake's first draw (`PS_BakeDecorations`) waited
///   its 500 ms for one of them to come free and was dropped: its pipeline
///   was made 0.8 s after its first bind, the driver's part in 11 ms.
///   Graphics pipelines took a driver at most 2.1 s in those runs
///   (90% under 0.45 s); compute pipelines up to 14 s (90% under 2.6 s),
///   and are left to the workers.
/// - A draw or dispatch whose loss lasts ([`Pending::lasting`]) waits on
///   past the frame's wait ([`wait_lasting`]).
///
/// Takes `p` from the queue for the calling thread to make, if it is queued
/// and no worker has taken it ([`Queue::pop`] passes it over then); whether
/// it did.
fn claim(p: &Pending) -> bool {
    let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let state = p.queue_state.load(Ordering::Relaxed);
    if state != QUEUED && state != REQUESTED {
        return false;
    }
    p.queue_state.store(MAKING, Ordering::Relaxed);
    true
}

// Several title threads can compile concurrently. Track their starts
// separately so consecutive short compiles cannot add up to a long wait.
#[derive(Default)]
struct CompileStarts(Mutex<Vec<Instant>>);

impl CompileStarts {
    fn begin(&self, start: Instant) -> impl Drop + '_ {
        struct Active<'a> {
            starts: &'a Mutex<Vec<Instant>>,
            start: Instant,
        }
        impl Drop for Active<'_> {
            fn drop(&mut self) {
                let mut starts = self.starts.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(index) = starts.iter().position(|&start| start == self.start) {
                    starts.swap_remove(index);
                }
            }
        }
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push(start);
        Active { starts: &self.0, start }
    }

    fn has_long_compile(&self, now: Instant) -> bool {
        // Never block the watchdog on a descheduled title thread.
        self.0.try_lock().is_ok_and(|starts| {
            starts.iter().any(|&start| now.saturating_duration_since(start) >= Duration::from_secs(1))
        })
    }
}

static HERE_STARTS: CompileStarts = CompileStarts(Mutex::new(Vec::new()));

/// Makes `p` on this thread ([`claim`]ed): counted as a worker counts it,
/// and the last one made says the queue ran out as a worker would (in one run
/// title threads made the last ones of world entry, and the "all
/// made" line after it never came).
fn make_here(p: &Pending) {
    HERE_NOW.fetch_add(1, Ordering::Relaxed);
    let active = drivercache::adaptive().then(|| HERE_STARTS.begin(Instant::now()));
    p.make_caught();
    drop(active);
    HERE_NOW.fetch_sub(1, Ordering::Relaxed);
    MADE_HERE.fetch_add(1, Ordering::Relaxed);
    finished();
}

/// Pipelines made by the title's threads that waited for them ([`claim`]).
static MADE_HERE: AtomicU64 = AtomicU64::new(0);
/// Title threads making a pipeline now ([`make_here`]), workers making one
/// now, and workers started ([`workers`]).
static HERE_NOW: AtomicU64 = AtomicU64::new(0);
static BUSY: AtomicU64 = AtomicU64::new(0);
static WORKERS: AtomicU64 = AtomicU64::new(0);

/// Pipelines being made now, by workers and by title threads.
pub(crate) fn making_now() -> u64 {
    BUSY.load(Ordering::Relaxed) + HERE_NOW.load(Ordering::Relaxed)
}

/// What all of a frame's waits past its budget may take ([`wait_lasting`]).
const LASTING_FRAME: Duration = Duration::from_secs(4);

/// Waits on for `p` after the frame's budget ([`wait`]) when what its draw
/// or dispatch writes would be lost for good: up to [`LASTING_FRAME`] for
/// all of a frame's such waits together, and what is banked
/// ([`LASTING_BANK`]), so no frame is held anywhere near the title's watchdog (about 30 s
/// without its main thread advancing, `larp-loader` `hooks`). A compute
/// pipeline is waited for, not made here: one can take a driver many
/// seconds, and a wait can end.
fn wait_lasting(p: &Arc<Pending>, frame: u64) {
    let _zone = larp_tracy::zone!("pipeline: wait past the frame's budget");
    /// The frame `frame_spent` is of; what was taken of it; what is
    /// banked ([`LASTING_BANK`]) and when that was last counted.
    struct Spent {
        frame: u64,
        frame_spent: Duration,
        bank: Option<(Duration, Instant)>,
    }
    static SPENT: Mutex<Spent> = Mutex::new(Spent {
        frame: u64::MAX,
        frame_spent: Duration::ZERO,
        bank: None,
    });
    let left = {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.frame != frame {
            (spent.frame, spent.frame_spent) = (frame, Duration::ZERO);
        }
        let now = Instant::now();
        let (banked, at) = spent.bank.unwrap_or((LASTING_BANK, now));
        let room = (banked + now.duration_since(at) / 4).min(LASTING_BANK);
        spent.bank = Some((room, now));
        let left = LASTING_FRAME.saturating_sub(spent.frame_spent).min(room);
        spent.frame_spent += left;
        if let Some((banked, _)) = spent.bank.as_mut() {
            *banked = banked.saturating_sub(left);
        }
        left
    };
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    if !p.computes() && inline_allowed(false) && claim(p) {
        make_here(p);
    } else {
        bump(p);
        let _blocking = BlockingWait::enter(p);
        boost_maker(p);
        until_made(p, left);
    }
    let waited = started.elapsed().min(left);
    crate::host::note_hitch_us(crate::host::HITCH_PSO_WAIT, started.elapsed().as_micros() as u64);
    {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.frame == frame {
            spent.frame_spent = spent.frame_spent.saturating_sub(left - waited);
        }
        if let Some((banked, _)) = spent.bank.as_mut() {
            *banked = (*banked + (left - waited)).min(LASTING_BANK);
        }
    }
    #[cfg(feature = "diagnostics")]
    p.evidence.budget_wait_us.fetch_add(waited.as_micros() as u64, Ordering::Relaxed);
    let kept = p.made.get().is_some();
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        tracing::debug!(
            frame,
            ms = waited.as_millis() as u64,
            kept,
            "pipeline: a draw or dispatch whose loss would last waited for it past the frame's budget (the first)"
        );
    });
    KEPT[usize::from(!kept)].fetch_add(1, Ordering::Relaxed);
    KEPT_MS.fetch_add(waited.as_millis() as u64, Ordering::Relaxed);
}

/// Waits past the frames' budgets ([`wait_lasting`]) that ended with the
/// pipeline made, and those that did not; and their milliseconds.
static KEPT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static KEPT_MS: AtomicU64 = AtomicU64::new(0);

/// Waits until `p` is made or `left` has passed.
fn until_made(p: &Pending, left: Duration) {
    if left.is_zero() || p.made.get().is_some() {
        return;
    }
    let started = Instant::now();
    let _waiter = DoneWaiter::enter();
    let (lock, done) = &DONE;
    let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
    while p.made.get().is_none() {
        let rest = left.saturating_sub(started.elapsed());
        if rest.is_zero() {
            break;
        }
        held = done.wait_timeout(held, rest).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// The key of the quad mask variant of the pipeline with `key`.
fn quad_key(key: &str) -> String {
    blake3::hash(format!("{key} quad mask").as_bytes()).to_hex()[..32].to_owned()
}

/// Title pipelines by key: the title's creation of one the list named
/// gets the one queued or made already, and so does a second creation of
/// the same.
static SHARED: Mutex<Option<FastMap<String, Arc<Pending>>>> = Mutex::new(None);

/// The one pipeline with `p`'s key.
pub(crate) fn shared(p: Pending) -> Arc<Pending> {
    let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    let map = shared.get_or_insert_with(FastMap::default);
    // A replay hit needs no owned key. Leave the duplicate Pending (and
    // its shader references) to drop after the guard on the way out.
    if let Some(existing) = map.get(&p.key) {
        return existing.clone();
    }
    let pending = Arc::new(p);
    map.insert(pending.key.clone(), pending.clone());
    pending
}

fn shared_quad(base: &Arc<Pending>) -> Arc<Pending> {
    if let Some(q) = base.quad.get().and_then(std::sync::Weak::upgrade) {
        return q;
    }
    let q = shared(Pending::quad_of(base));
    // Concurrent creators converge on the same SHARED entry.
    let _ = base.quad.set(Arc::downgrade(&q));
    q
}

/// Hands `p` to the workers unless it is queued or made, or one of its
/// shaders is skipped (`LARP_SKIP_PIPELINES`).
fn queue(p: &Arc<Pending>) {
    // One made and released already has its blob: its first draw makes it.
    if p.warmed.load(Ordering::Relaxed) {
        return;
    }
    if super::skipped_shader(&p.shaders).is_none() && !p.shaders.is_empty() {
        start(p, QUEUED);
    }
}

const DRAIN_WORKERS: usize = 2;
const DEFERRED_SCAN: usize = 32;
const DRAIN_RETRY: Duration = Duration::from_secs(1);

fn deferred_drain() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch_on(std::env::var("LARP_DEFERRED_DRAIN").ok().as_deref()))
}

// Lazy creation is Tequila's selective startup. Keep skipped creations
// outside the startup fence and available for immediate demand.
fn defer(p: &Arc<Pending>) {
    if !deferred_drain() || p.shaders.is_empty() || super::skipped_shader(&p.shaders).is_some()
        || p.warmed.load(Ordering::Relaxed) || p.drain_queued.swap(true, Ordering::Relaxed)
    {
        return;
    }
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    queue.deferred.push_back(p.clone());
    if queue.deferred.len() == 1 {
        Work::Any.signal().notify_all();
    }
}

fn drains_deferred(worker: usize, workers: usize, cap: usize, waiting: u64, playing: bool) -> bool {
    playing && waiting == 0 && worker < workers.min(cap).saturating_sub(1).min(DRAIN_WORKERS)
}

/// Lazy mode skips replay of the full creation list. Still prepare the
/// pipelines a cutscene cannot afford to wait on during its first shots.
fn lazy_pipelines() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("LARP_LAZY_PIPELINES")
            .is_ok_and(|v| matches!(v.trim(), "1" | "on" | "true"))
    })
}

/// Share one snapshot with the list reader. A title creation can win the
/// race with listed() and put a pipeline on the workers' queue first.
/// Mark it *before* either path can warm and discard a previously used PSO.
fn prior_draws() -> &'static HashSet<String> {
    static DRAWN: OnceLock<HashSet<String>> = OnceLock::new();
    DRAWN.get_or_init(super::created::drawn)
}

fn prior_quads() -> &'static HashSet<String> {
    static QUADS: OnceLock<HashSet<String>> = OnceLock::new();
    QUADS.get_or_init(super::created::quads)
}

// Whiskey v0.1.1 (@frizzynero) identified these exact stage pairs and
// the 8755... mesh. The other mesh blocked a local first draw at zero RTs.
// A material using the same mesh is a different candidate.
fn cut_pair(a: (&str, &str), b: (&str, &str)) -> bool {
    let (first, pixel) = match (a, b) {
        (stage, ("pixel", ps)) | (("pixel", ps), stage) => (stage, ps),
        _ => return false,
    };
    matches!((first, pixel),
        // Three open-world first-use stalls (625-1286 ms). Ten recorded
        // state combinations. Use the exact pair, never all materials of a mesh.
        (("mesh", "d04087a4bd8de86b"), "31d101adb46262b6") |
        (("mesh", "70c4f59493d78540"), "3212e1d185104746") |
        (("mesh", "d04087a4bd8de86b"), "d5ac07c00db5790d") |
        // First visits to the full-coverage UHD shop and following scene.
        (("mesh", "674e860f9713b8ce"), "fb93cb23cbe58dc0") |
        (("mesh", "c0b56ee903fc6dfb"), "87649fe3f22a8ade") |
        (("mesh", "235e56869c1ea883"), "62f761fb777fc811") |
        (("mesh", "437f1c94d0cac7d3"), "fc1cab9b70dd327a") |
        (("mesh", "5fa075058694eb75"), "de9dbcece5957319") |
        (("mesh", "190b97af9168d89f"), "498ee7c94137af1e") |
        (("vertex", "0260409b066ffdbe"), "cf9264a021fd83a4") |
        (("vertex", "0260409b066ffdbe"), "4144eaa5e864f64c") |
        (("mesh", "49c2ee5f1a758bf0"), "726bf0324e615ffd") |
        (("vertex", "dfafaf385b2f94e8"), "3fcf2e878b000017") |
        (("mesh", "f967ec7ce0b9a469"), "7e32d16aaae63999") |
        (("mesh", "afa8b72f7a6e0236"), "5a85914b4dbf77fa") |
        (("vertex", "6afab03d484fdba3"), "397891dd39597b0b") |
        (("mesh", "51143b3b48a006c2"), "5a85914b4dbf77fa") |
        (("vertex", "f9d0d11bffca1372"), "84115dd138edbac6")
    )
}

/// Leave room for the observed mesh even when many material states are
/// listed first. Apply the same limits before resolving and at admission.
fn cut_limit<'a>(
    mut stages: impl Iterator<Item = (&'a str, &'a str)>,
    zero_targets: impl Fn() -> bool,
) -> usize {
    match (stages.next(), stages.next(), stages.next()) {
        (Some(("mesh", "308fb94acd6bff45")), None, None) if zero_targets() => CUT_LIMIT,
        (Some(("mesh", "87558b78c7580ac2")), None, None) if zero_targets() => CUT_LIMIT - 8,
        (Some(a), Some(b), None) if cut_pair(a, b) => CUT_LIMIT - 8,
        _ => 0,
    }
}

// Keep the two experiments independent and opt-in. The old drawn-only,
// off and explicit broad modes retain their existing semantics.
#[derive(Clone, Copy, Default)]
struct Predictions {
    cuts: bool,
    siblings: bool,
}

fn predictions() -> Predictions {
    static PLAN: OnceLock<Predictions> = OnceLock::new();
    *PLAN.get_or_init(|| {
        let enabled = |name| std::env::var_os(name).is_some_and(|v| v == "1");
        let cuts = enabled("LARP_CUT_PSO_PRELOAD");
        let siblings = enabled("LARP_WARM_SIBLINGS");
        if (cuts || siblings) && preload_no_depth_mode() == PreloadNoDepthMode::Auto {
            Predictions { cuts, siblings }
        } else {
            Predictions::default()
        }
    })
}

// Per process, base PSOs only. Avoid the much broader 1,536-sibling
// working set and never manufacture quad history from a prediction.
const CUT_LIMIT: usize = 64;
const SIBLING_LIMIT: usize = 128;
static CUTS: AtomicUsize = AtomicUsize::new(0);
static PREDICTIONS_SKIPPED: AtomicU64 = AtomicU64::new(0);

fn prediction_room(memory: Option<(u64, u64)>, card: Option<crate::cardmem::Figures>) -> bool {
    memory.is_some_and(|(commit, ram)| commit.min(ram) >= PRELOAD_UNSEEN_FLOOR_BYTES)
        && card_room(card)
}

fn card_room(card: Option<crate::cardmem::Figures>) -> bool {
    card.is_some_and(|f| f.target().saturating_sub(f.used) >= f.reserve())
}

fn mark_prediction(p: &Pending, lazy: bool, cuts: bool, sibling: bool, count: &AtomicUsize) {
    if p.computes() || p.base.is_some() {
        return;
    }
    let tier = p.preload_tier();
    if tier == TIER_DRAWN || tier == TIER_PREDICTED || (!lazy && tier == TIER_NO_DEPTH_SHADOW) {
        return;
    }
    let limit = if cuts {
        cut_limit(
            p.shaders.iter().map(|s| (s.stage, s.hash.as_str())),
            || p.graphics.as_ref().is_none_or(|g| g.targets.NumRenderTargets == 0),
        )
    } else {
        0
    };
    if limit != 0 {
        // The list reader and the title may race to admit the same key.
        if count.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < limit).then_some(n + 1)).is_err() {
            return;
        }
    } else if !sibling || !matches!(tier, TIER_NONE | TIER_NO_DEPTH_OTHER) {
        return;
    }
    if p.preload_tier.compare_exchange(tier, TIER_PREDICTED, Ordering::Relaxed, Ordering::Relaxed).is_err()
        && limit != 0
    {
        count.fetch_sub(1, Ordering::Relaxed);
    }
}

fn preload_on_creation(lazy: bool, compute: bool, tier: u8) -> bool {
    !lazy || compute || matches!(tier, TIER_DRAWN | TIER_PREDICTED)
}

/// Compute dispatches are synchronous. Deferring them to their first
/// dispatch can cost seconds of the opening sequence while its clock runs.
/// In lazy mode use the title's own two creation batches, with the usual
/// startup workers and render-phase fence, without replaying every permutation.
pub(crate) fn created(p: Pending) -> Arc<Pending> {
    static START: std::sync::Once = std::sync::Once::new();
    let lazy = lazy_pipelines();
    let plan = predictions();
    START.call_once(|| {
        let replay_drawn = lazy
            && std::env::var_os("LARP_LAZY_DRAWN_REPLAY").is_some_and(|v| v == "1")
            && preload_floor_for(preload_no_depth_mode(), TIER_DRAWN).is_some()
            && (!prior_draws().is_empty() || !prior_quads().is_empty());
        let predict_list = plan.cuts || (plan.siblings && !prior_draws().is_empty());
        if lazy && !replay_drawn && !predict_list {
            set_worker_phase(&HOLD, true);
            tracing::info!(drawn = prior_draws().len(), "pipelines: selective startup for lazy compilation");
            progress();
        } else {
            listed(lazy, replay_drawn, plan);
        }
    });
    CREATED[usize::from(p.computes())].fetch_add(1, Ordering::Relaxed);
    let p = shared(p);
    super::kin::created(&p);
    // `LARP_PRELOAD_GBUFFER` (opt-in): exact states measured stalling first draws.
    let reported = geometry::reported(&p);
    if !p.computes() && (prior_draws().contains(p.key()) || reported || geometry::first_visit(&p)) {
        p.mark_preload_drawn();
    } else if plan.cuts {
        mark_prediction(&p, lazy, true, false, &CUTS);
    }
    if preload_on_creation(lazy, p.computes(), p.preload_tier()) {
        queue(&p);
    } else {
        defer(&p);
    }
    if lazy && !p.computes()
        && (prior_quads().contains(p.key()) || (reported && p.shaders.iter().any(|s| s.stage == "mesh")))
    {
        let q = shared_quad(&p);
        q.mark_preload_drawn();
        queue(&q);
    }
    p
}

/// Quad history names the recorded stages. A shared shader keeps the stage
/// it was first resolved under, which can differ from this record's stage.
/// Reuse the completed key only for identical inputs (mlmarcus, LarpCity #2905).
fn listed_quad_key<'a>(recorded: &[(&str, String)], p: &'a Pending) -> Cow<'a, str> {
    let names = recorded.iter().map(|(stage, hash)| (*stage, hash.as_str()));
    if names.clone().eq(p.shaders.iter().map(|s| (s.stage, s.hash.as_str()))) {
        Cow::Borrowed(p.key())
    } else {
        Cow::Owned(key_of(names, p.graphics.as_deref()))
    }
}

/// A quad draw also uses the base pipeline. Older histories may contain
/// just the base in quad-pipelines.txt or just the variant's drawn key.
fn drawn_history(key: &str, drawn: &HashSet<String>, quads: &HashSet<String>) -> (bool, bool) {
    let variant = quads.contains(key) || drawn.contains(&quad_key(key));
    (variant || drawn.contains(key), variant)
}

/// Select by recorded stage names and original state before resolving any
/// containers. Exact history never consumes the optional prediction budget.
fn select_lazy(
    list: &mut Vec<super::created::Listed>,
    history: Option<(&HashSet<String>, &HashSet<String>)>,
    siblings: &HashSet<String>,
    predict_cuts: bool,
) {
    let mut cuts = 0;
    list.retain(|record| {
        if record.shaders.is_empty() || matches!(record.shaders.as_slice(), [only] if only.0 == "compute") {
            return false;
        }
        if history.is_some() || !siblings.is_empty() {
            let key = record.key();
            if siblings.contains(&key) || history.is_some_and(|(drawn, quads)| drawn_history(&key, drawn, quads).0) {
                return true;
            }
        }
        if predict_cuts && cuts < cut_limit(
            record.shaders.iter().map(|(stage, hash)| (*stage, hash.as_str())),
            || record.graphics().is_none_or(|g| g.targets.NumRenderTargets == 0),
        ) {
            cuts += 1;
            return true;
        }
        false
    });
}

/// Queues the pipelines the list of earlier runs names
/// (`super::created`), on a thread of its own, and starts the progress
/// ([`progress`]). The title creates its first pipelines in its first
/// seconds, before its menu; from then the workers have the whole set, the
/// second batch included, which the title itself creates only when its
/// world loads.
///
/// With each listed pipeline the quad mask variant ([`Pending::quad_of`])
/// if it draws to a target set a variant was drawn with. The title sets a
/// quad sample mask for the fading draws of its G-buffer draw lists, LOD
/// cross-fades and entity alpha, and one title pipeline serves its masked
/// and unmasked draws:
/// which pipelines fade is said only at the draw, but a creation
/// says what it draws to. In one run 382 of the 451 pipelines with a
/// variant drew to the two six-target sets, which 6,924 of the listed
/// creations do. Lazy replay uses exact mask history. Optional predictions
/// add only bounded base keys before loading any shader containers.
fn listed(lazy: bool, replay_drawn: bool, plan: Predictions) {
    let listing = Listing::begin(&LISTING);
    set_worker_phase(&HOLD, true);
    let spawned = std::thread::Builder::new().name("larp-pipelines-listed".into()).spawn(move || {
        let _listing = listing;
        let began = Instant::now();
        // Before any listed pipeline is queued: those it names with a blob on
        // disk are passed over undescribed (`Pending::make`).
        if !lazy {
            super::manifest::load();
        }
        let predict = (plan.cuts || plan.siblings)
            && prediction_room(avail_memory_headroom(), crate::cardmem::fresh_figures());
        if lazy && !replay_drawn && !predict {
            tracing::info!("pipelines: skipped prediction replay for lack of memory headroom");
            return;
        }
        let mut list = super::created::list();
        let with_variant = prior_quads();
        let drawn_keys = prior_draws();
        let count = list.len();
        let siblings = if predict && plan.siblings {
            super::created::sibling_keys(&list, drawn_keys, SIBLING_LIMIT)
        } else {
            HashSet::new()
        };
        // Some world geometry is created for the first time mid-drive.
        // Lazy creation alone cannot prepare it before the immediate draw.
        // Filter before resolving shaders so unused permutations retain
        // neither a container nor a shared Pending for the entire session.
        let mut containers = if lazy {
            let history = replay_drawn.then_some((drawn_keys, with_variant));
            select_lazy(&mut list, history, &siblings, predict && plan.cuts);
            let hashes = list.iter().flat_map(|record| record.shaders.iter().map(|(_, h)| h.as_str())).collect();
            super::created::selected_containers(&hashes)
        } else {
            super::created::containers()
        };
        let selected = list.len();
        // Creations a W11 profile names a stage of: each may make a twin
        // beside its base (`super::dual`).
        let uber_twin_candidates = super::created::profiled(&list);
        let stored_shaders = containers.len();
        // `LARP_PRELOAD_GBUFFER` (opt-in): before `list` is consumed below.
        let mut geometry = geometry::Plan::new(&list, drawn_keys);
        let mut target_sets = HashSet::new();
        let [mut queued, mut variants, mut without_shader, mut drawn_marked] = [0u64; 4];
        let resolved = list.into_iter().filter_map(|listed| {
            let shaders: Option<Vec<Arc<Shader>>> = listed
                .shaders
                .iter()
                .map(|(stage, hash)| containers.get_mut(hash).map(|stored| stored.resolve(stage)))
                .collect();
            let Some(shaders) = shaders else {
                // Even an unavailable shader can identify targets for other records.
                if !lazy && !with_variant.is_empty()
                    && with_variant.contains(&listed.key())
                    && let Some(g) = listed.graphics()
                {
                    target_sets.insert(g.target_set());
                }
                without_shader += 1;
                return None;
            };
            let p = Pending::of_stream(shaders, listed.graphics(), listed.stream());
            if lazy && listed_quad_key(&listed.shaders, &p).as_ref() != p.key() {
                // A shared container resolved with a different stage.
                // Let live creation supply this record instead.
                without_shader += 1;
                return None;
            }
            if !lazy && !with_variant.is_empty()
                && let Some(g) = &p.graphics
                && with_variant.contains(listed_quad_key(&listed.shaders, &p).as_ref())
            {
                target_sets.insert(g.target_set());
            }
            Some(shared(p))
        });
        let mut related_preloads = 0;
        // Coordinator: when manifest::load publishes a nonempty Mode::On manifest, call warm_manifest_loaded there and remove this probe.
        let mut check_warm = !lazy && super::manifest::mode() == super::manifest::Mode::On;
        let mut enqueue = |p: Arc<Pending>, variant: bool| {
            let reported = geometry::reported(&p);
            if (lazy && variant) || reported || drawn_keys.contains(p.key()) || geometry::first_visit(&p) {
                p.mark_preload_drawn();
                drawn_marked += 1;
            } else if predict {
                let sibling = siblings.contains(p.key());
                mark_prediction(&p, lazy, plan.cuts, sibling, &CUTS);
                if sibling && p.preload_tier() == TIER_PREDICTED {
                    related_preloads += 1;
                }
            }
            if !preload_on_creation(lazy, p.computes(), p.preload_tier()) {
                defer(&p);
                return;
            }
            // Use the first matching key until the loader exposes its entry count.
            if check_warm {
                if startup_cache_cold(uncached_creations()) {
                    check_warm = false;
                } else if super::manifest::expected(p.key()).is_some() {
                    check_warm = false;
                    warm_manifest_loaded();
                }
            }
            geometry.protect(&p);
            queue(&p);
            queued += 1;
            if variant || (reported && p.shaders.iter().any(|s| s.stage == "mesh")) {
                let q = shared_quad(&p);
                if lazy || reported || drawn_keys.contains(q.key()) {
                    q.mark_preload_drawn();
                    drawn_marked += 1;
                }
                geometry.protect(&q);
                queue(&q);
                variants += 1;
            }
        };
        if lazy {
            for p in resolved {
                let (_, variant) = drawn_history(p.key(), drawn_keys, with_variant);
                enqueue(p, variant);
            }
        } else if with_variant.is_empty() {
            resolved.for_each(|p| enqueue(p, false));
        } else {
            // A late record can select an earlier pipeline. Consume the list
            // into shared handles, releasing its shader names as we go, then
            // queue bases and variants in the original order.
            let pending: Vec<_> = resolved.collect();
            // Every variant whose target set a recorded quad draw used is
            // queued, prewarm or not (as in 0.4.0). 0.4.1 queued only the ones
            // drawn before: the rest were drawn whole at their first fade,
            // and peds fading in (bind pose, near-zero coverage) flashed.
            for p in pending {
                let target_hit = !target_sets.is_empty()
                    && p.graphics.as_ref().is_some_and(|g| target_sets.contains(&g.target_set()));
                enqueue(p, target_hit);
            }
        }
        geometry.report();
        tracing::info!(
            listed = count,
            drawn_only = lazy && replay_drawn && !predict,
            related_preloads,
            selected,
            uber_twin_candidates,
            stored_shaders,
            queued,
            quad_mask_variants = variants,
            drawn_preloads = drawn_marked,
            their_target_sets = target_sets.len(),
            without_a_stored_shader = without_shader,
            ms = began.elapsed().as_millis() as u64,
            "pipelines: those of the title's creations in earlier runs are queued"
        );
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread to queue the listed ones");
    }
    progress();
}

/// The once-only reader can still be resolving its first job when the
/// live creation queue empties. Register before spawning. Dropping the
/// closure on spawn failure or unwinding the reader also clears the gate.
static LISTING: AtomicBool = AtomicBool::new(false);

struct Listing<'a>(&'a AtomicBool);

impl<'a> Listing<'a> {
    fn begin(active: &'a AtomicBool) -> Self {
        active.store(true, Ordering::Release);
        Self(active)
    }
}

impl Drop for Listing<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn phases_pending(listing: &AtomicBool, waiting: &AtomicU64) -> bool {
    // Observe the reader's final submissions before sampling the counter.
    listing.load(Ordering::Acquire) || waiting.load(Ordering::Relaxed) != 0
}

/// Initial compilation stays in burst mode through the first uninterrupted
/// empty interval, including when the player has already pressed Start.
static HOLD: AtomicBool = AtomicBool::new(false);

pub(super) fn startup_active() -> bool {
    HOLD.load(Ordering::Relaxed)
}

fn end_startup() {
    set_worker_phase(&HOLD, false);
    prebind::finish();
    // The DXCache pages warming read stay in the system's file cache, not
    // in this process's working set (`LARP_DRIVER_CACHE_TRIM_AFTER_STARTUP`).
    crate::drivercache::startup_warming_finished();
}

const HOLD_EMPTY: Duration = Duration::from_secs(3);

/// Whether the title stands in [`wait_until_all_made`] (its watchdog is
/// fed meanwhile, [`feeder`]).
static AT_PHASES: AtomicBool = AtomicBool::new(false);

// A worker may pick up a previously drawn pipeline during the constructor,
// before AT_PHASES is set. The scope only enables memory recovery. Keep the
// worker caps, menu gate, priorities and watchdog tied to their own phases.
#[derive(Default)]
struct PhasePreloads(AtomicUsize);

impl PhasePreloads {
    fn during<R>(&self, f: impl FnOnce() -> R) -> R {
        struct Active<'a>(&'a AtomicUsize);
        impl Drop for Active<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::Relaxed);
            }
        }
        self.0.fetch_add(1, Ordering::Relaxed);
        let _active = Active(&self.0);
        f()
    }

    fn enabled(&self, bulk: bool) -> bool {
        bulk || self.0.load(Ordering::Relaxed) != 0
    }
}

static PHASE_PRELOADS: PhasePreloads = PhasePreloads(AtomicUsize::new(0));
static WARMING_CACHE: AtomicBool = AtomicBool::new(false);

// The driver-cache API here exposes the mapping, but no independent
// probe lifetime. Cover the entire synchronous warm call and prevent
// title-thread compiles from racing it, even if the trimmer sees a mapping.
static PROBING_CACHE: AtomicBool = AtomicBool::new(false);

fn inline_allowed(startup: bool) -> bool {
    !drivercache::adaptive() || (!PROBING_CACHE.load(Ordering::Acquire) && (startup || drivercache::warm_mapped()))
}

fn cache_needs_watchdog(warming: bool, probing: bool) -> bool {
    warming || probing
}

fn process_thread_ids() -> Vec<u32> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First,
        Thread32Next,
    };

    // SAFETY: the snapshot belongs to this function and THREADENTRY32
    // has its size set on each call. Close the snapshot before returning.
    let me = unsafe { GetCurrentProcessId() };
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return Vec::new();
    }
    let mut tids = Vec::with_capacity(128);
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<THREADENTRY32>() as u32;
    if unsafe { Thread32First(snap, &mut entry) } != 0 {
        loop {
            if entry.th32OwnerProcessID == me && entry.th32ThreadID != 0 {
                tids.push(entry.th32ThreadID);
            }
            entry.dwSize = size_of::<THREADENTRY32>() as u32;
            if unsafe { Thread32Next(snap, &mut entry) } == 0 {
                break;
            }
        }
    }
    unsafe { CloseHandle(snap) };
    tids
}

/// The old warm API has no probe handle. Only on its timeout path, find
/// the named worker in this process and wait on its handle, never on the
/// driver. A worker that has already exited needs no further wait.
fn wait_for_cache_probe(began: Instant) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        GetThreadDescription, OpenThread, THREAD_QUERY_LIMITED_INFORMATION,
        THREAD_SYNCHRONIZE, WaitForSingleObject,
    };
    const LIMIT: Duration = Duration::from_secs(600);
    for tid in process_thread_ids() {
        // SAFETY: query and wait on the same live handle. The OS returns
        // a NUL-terminated description owned by us until LocalFree.
        unsafe {
            let thread = OpenThread(THREAD_QUERY_LIMITED_INFORMATION | THREAD_SYNCHRONIZE, 0, tid);
            if thread.is_null() {
                continue;
            }
            let mut name = std::ptr::null_mut();
            let probe = if GetThreadDescription(thread, &mut name) >= 0 && !name.is_null() {
                let matches = windows::core::PCWSTR(name).as_wide().iter().copied().eq("larp-cache-probe".encode_utf16());
                LocalFree(name.cast());
                matches
            } else {
                false
            };
            if probe {
                loop {
                    let left = LIMIT.saturating_sub(began.elapsed());
                    if left.is_zero() {
                        tracing::error!("NVIDIA driver cache probe exceeded 600 s");
                        break;
                    }
                    let timeout = left.as_millis().clamp(1, 15_000) as u32;
                    if WaitForSingleObject(thread, timeout) != WAIT_TIMEOUT {
                        break;
                    }
                    tracing::info!(elapsed_s = began.elapsed().as_secs(), "driver shader cache: waiting for startup probe");
                }
            }
            CloseHandle(thread);
            if probe {
                return true;
            }
        }
    }
    false
}

/// Include both the title's creation calls and the subsequent host wait in
/// the first cache check, even if the initial menu queue drained earlier.
pub fn with_render_phase_preloads<R>(create_and_wait: impl FnOnce() -> R) -> R {
    PHASE_PRELOADS.during(|| {
        let result = create_and_wait();
        if drivercache::adaptive() {
            static WARM: std::sync::Once = std::sync::Once::new();
            WARM.call_once(|| {
                struct Warming;
                impl Drop for Warming {
                    fn drop(&mut self) {
                        PROBING_CACHE.store(false, Ordering::Release);
                        WARMING_CACHE.store(false, Ordering::Relaxed);
                        headroom::invalidate();
                    }
                }
                // The render-phase fence has cleared AT_PHASES and the
                // queue can be empty. Keep feeding through the scan too.
                feeder();
                WARMING_CACHE.store(true, Ordering::Relaxed);
                let _warming = Warming;
                PROBING_CACHE.store(true, Ordering::Release);
                WARMING_CACHE.store(false, Ordering::Relaxed);
                let began = Instant::now();
                drivercache::warm_at_startup();
                // This drivercache can detach a slow probe after 15 s.
                // Keep the phase held while it finishes the driver CRC walk.
                if began.elapsed() >= Duration::from_secs(15) {
                    wait_for_cache_probe(began);
                }
            });
        }
        result
    })
}

pub(crate) fn recovering_preloads() -> bool {
    PHASE_PRELOADS.enabled(bulk_building())
}

/// Whether the start went on without the pipelines still being made.
static STARTUP_GAVE_UP: AtomicBool = AtomicBool::new(false);

/// How long the start waits while not one pipeline is finished
/// (`LARP_STARTUP_STALL_S`, seconds; 0: for ever).
fn startup_stall_limit() -> Option<Duration> {
    static LIMIT: OnceLock<Option<Duration>> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        let seconds = std::env::var("LARP_STARTUP_STALL_S").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(240);
        (seconds != 0).then_some(Duration::from_secs(seconds))
    })
}

/// Tells a queue that no longer moves from a slow one: a compile the driver
/// never returns from keeps the count above 0 for good. After LMB 0.8.1.
struct Patience {
    finished: u64,
    idle: Duration,
    seen: Instant,
}

impl Patience {
    fn new(finished: u64, now: Instant) -> Self {
        Self { finished, idle: Duration::ZERO, seen: now }
    }

    /// `moving`: something other than a finished pipeline shows progress.
    fn over(&mut self, finished: u64, moving: bool, now: Instant, limit: Option<Duration>) -> bool {
        // One look counts for a second at most: a PC that slept is no stall.
        let step = now.duration_since(self.seen).min(Duration::from_secs(1));
        self.seen = now;
        if moving || finished != self.finished {
            self.finished = finished;
            self.idle = Duration::ZERO;
        } else {
            self.idle += step;
        }
        limit.is_some_and(|limit| self.idle >= limit)
    }
}

fn give_up_startup(place: &str) {
    STARTUP_GAVE_UP.store(true, Ordering::Relaxed);
    tracing::warn!(
        place, left = WAITING.load(Ordering::Relaxed), finished = FINISHED.load(Ordering::Relaxed),
        driver = %super::blobs::stall_note(),
        "pipelines: the start is stuck, the title goes on without the rest (LARP_STARTUP_STALL_S)"
    );
    notify_done();
}

/// Returns when no pipeline is queued or being made: called on the
/// title's thread where the title itself waits for all its pipeline jobs,
/// at the end of the routine that builds its render phases
/// (`frame_render_phases_create`).
/// That routine's constructors create the
/// title's second batch, some 23,500 pipelines, after the start is
/// pressed, and then wait with no limit for the console's compiles; here
/// a creation returns at once, so that wait is over at once and the world
/// started 23 s later with the batch still being made. In a run whose
/// list named the batch ([`listed`]) the queue is empty by then, and this
/// returns at once; in a first run the title stands on its loading screen
/// until the batch is made, the count at the top ([`progress`]).
pub fn wait_until_all_made() {
    let began = Instant::now();
    let waiting = WAITING.load(Ordering::Relaxed);
    feeder();
    set_worker_phase(&AT_PHASES, true);
    sync_driver_compiler_priority(true);
    let mut patience = Patience::new(FINISHED.load(Ordering::Relaxed), began);
    while phases_pending(&LISTING, &WAITING) {
        std::thread::sleep(Duration::from_millis(50));
        let (finished, listing) = (FINISHED.load(Ordering::Relaxed), LISTING.load(Ordering::Acquire));
        if patience.over(finished, listing, Instant::now(), startup_stall_limit()) {
            give_up_startup("render phases");
            break;
        }
    }
    set_worker_phase(&AT_PHASES, false);
    sync_driver_compiler_priority(false);
    super::shed_dxil();
    crate::drivercache::startup_warming_finished();
    let held_ms = began.elapsed().as_millis() as u64;

    super::blobs::report_cache_reuse("render phases");
    tracing::info!(
        queued_at_its_start = waiting,
        ms = held_ms,
        skipped_with_blob = super::blobs::PASSED_OVER.load(Ordering::Relaxed),
        manifest_skipped = super::manifest::SKIPPED.load(Ordering::Relaxed),
        kept_compute = KEPT_COMPUTE.load(Ordering::Relaxed),
        retention = ?retention_mode(),
        screen_admitted = SCREEN_ADMITTED.load(Ordering::Relaxed),
        released_unasked = RELEASED.load(Ordering::Relaxed),
        preload_ram_skipped = PRELOAD_RAM_SKIPPED.load(Ordering::Relaxed),
        kept_preloaded = KEPT_PRELOADED.load(Ordering::Relaxed),
        cut_preloads = CUTS.load(Ordering::Relaxed),
        predictions_skipped = PREDICTIONS_SKIPPED.load(Ordering::Relaxed),
        "pipelines: the title's render phases are built, it was held until every queued pipeline was made"
    );
    #[cfg(feature = "replay")]
    if let Some(dir) = crate::capture::folder() {
        capture_ready_graphics(dir);
    }
}

/// A clean queue alone cannot prove a particular missing draw was fixed.
/// Record successful graphics PSOs at the phase fence for visual runs.
#[cfg(feature = "replay")]
fn capture_ready_graphics(dir: &std::path::Path) {
    use std::io::Write;
    let mut keys: Vec<_> = SHARED.lock().unwrap_or_else(|e| e.into_inner())
        .iter().flat_map(|map| map.values())
        .filter(|p| !p.computes() && matches!(p.made.get(), Some(Some(_))))
        .map(|p| p.key().to_owned()).collect();
    keys.sort_unstable();
    let path = dir.join("phase-ready-graphics.txt");
    if let Err(error) = std::fs::File::create_new(&path)
        .and_then(|mut f| f.write_all(keys.join("\n").as_bytes()))
    {
        tracing::warn!(%error, "capture: could not record ready graphics pipelines");
    }
}

/// Pipelines made of those ever queued (by workers and by title threads).
static FINISHED: AtomicU64 = AtomicU64::new(0);

/// One left the queue made.
fn finished() {
    FINISHED.fetch_add(1, Ordering::Relaxed);
    if WAITING.fetch_sub(1, Ordering::Relaxed) == 1 {
        say_drained();
    }
}

/// `LARP_HIDE_PIPELINE_BANNER`: hides the top-of-screen "Compiling pipelines"
/// progress banner while keeping startup holding and background compilation intact.
fn hide_pipeline_banner() -> bool {
    static HIDE: OnceLock<bool> = OnceLock::new();
    *HIDE.get_or_init(|| {
        std::env::var("LARP_HIDE_PIPELINE_BANNER").ok().is_some_and(|v| {
            matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
        })
    })
}

// Adapted from hodenbaer #1201. New submissions can replace completed
// jobs between samples, leaving the queue length unchanged.
#[derive(Default)]
struct StallWatch {
    last: (u64, u64),
    since: Option<Instant>,
}

impl StallWatch {
    fn check(&mut self, waiting: u64, finished: u64, now: Instant, report: impl FnOnce() -> bool) {
        if (waiting, finished) != self.last {
            self.last = (waiting, finished);
            self.since = (waiting != 0).then_some(now);
        } else if let Some(since) = self.since
            && now.duration_since(since) >= Duration::from_secs(30)
            && report()
        {
            self.since = None;
        }
    }
}

const STALLED_TAIL: usize = 4;

fn stalled_jobs(
    map: &FastMap<String, Arc<Pending>>,
    startup: bool,
) -> Option<Vec<(&'static str, Arc<Pending>)>> {
    // A single job can stall a full startup listing (#1142) before it
    // enters the driver. Once per stall, look through the whole startup
    // map. Keep the smaller bound during gameplay to limit lock time.
    if !startup && map.capacity() > 4096 {
        return None;
    }
    Some(
        map.values()
            .filter_map(|p| Some((p.pending_state()?, p.clone())))
            .take(STALLED_TAIL)
            .collect(),
    )
}

fn report_stall(waiting: u64, finished: u64) -> bool {
    if waiting > STALLED_TAIL as u64 {
        // A large backlog (#1142) says little about which jobs are active.
        // Avoid both the shared map scan and the driver registry lock.
        tracing::warn!(
            waiting, finished,
            workers = WORKERS.load(Ordering::Relaxed),
            workers_making = BUSY.load(Ordering::Relaxed),
            title_threads_making = HERE_NOW.load(Ordering::Relaxed),
            listing = LISTING.load(Ordering::Relaxed),
            hold = HOLD.load(Ordering::Relaxed),
            at_phases = AT_PHASES.load(Ordering::Relaxed),
            "pipelines: no progress for 30 seconds"
        );
        return true;
    }
    let Ok(shared) = SHARED.try_lock() else { return false };
    let pending = shared.as_ref().and_then(|map| stalled_jobs(map, recovering_preloads()));
    drop(shared);
    tracing::warn!(
        waiting, finished, pending_keys_available = pending.is_some(),
        sampled_pending = pending.as_ref().map_or(0, Vec::len),
        driver = %super::blobs::stall_note(),
        "pipelines: no progress for 30 seconds"
    );
    for (state, p) in pending.into_iter().flatten() {
        tracing::warn!(state, key = %p.key, shaders = ?p.shaders, "pipelines: still pending");
    }
    true
}

fn pipeline_banner_visible(
    banner: &str,
    hidden: bool,
    hold: bool,
    at_phases: bool,
    waiting: u64,
    of: u64,
) -> bool {
    // The menu hold can end before the title waits for its second batch.
    // Only the default mode uses a batch threshold to avoid flashes in play.
    const SHOWN_FROM: u64 = 10;
    if hidden || matches!(banner, "off" | "0") {
        return false;
    }
    let eligible = if banner == "startup" { at_phases } else { of >= SHOWN_FROM };
    hold || (waiting != 0 && eligible)
}

/// Starts the thread that shows the queue's progress across the top of
/// the picture while pipelines are being made, a bar and "made / of" for
/// the batch since the queue was last empty, and that ends the hold.
fn progress() {
    let banner = std::env::var("LARP_PIPELINE_BANNER").unwrap_or_default().trim().to_ascii_lowercase();
    let hide_banner = hide_pipeline_banner();
    let spawned = std::thread::Builder::new().name("larp-pipelines-progress".into()).spawn(move || {
        // What was finished when the batch began, and since when the queue is empty.
        let mut batch_from = FINISHED.load(Ordering::Relaxed);
        let mut empty_since: Option<Instant> = None;
        let mut shown = None;
        let mut stall = StallWatch::default();
        let mut patience = Patience::new(batch_from, Instant::now());
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let waiting = WAITING.load(Ordering::Relaxed);
            let finished = FINISHED.load(Ordering::Relaxed);
            let made = finished.saturating_sub(batch_from);
            let of = made + waiting;
            let hold = HOLD.load(Ordering::Relaxed);
            // Report once per stall, even with the banner hidden.
            stall.check(waiting, finished, Instant::now(), || report_stall(waiting, finished));
            // The barrier has its own patience. This one frees the menu, and
            // the title's threads that wait before the barrier is reached.
            let starting = waiting != 0 && (hold || recovering_preloads());
            let moving = !starting || LISTING.load(Ordering::Acquire) || AT_PHASES.load(Ordering::Relaxed);
            if patience.over(finished, moving, Instant::now(), startup_stall_limit())
                && (hold || !STARTUP_GAVE_UP.load(Ordering::Relaxed))
            {
                give_up_startup("start-up queue");
                if hold {
                    end_startup();
                    sync_driver_compiler_priority(false);
                }
            }
            if waiting == 0 {
                let since = *empty_since.get_or_insert_with(Instant::now);
                if hold && !phases_pending(&LISTING, &WAITING) && since.elapsed() >= HOLD_EMPTY {
                    end_startup();
                    sync_driver_compiler_priority(false);
                    super::blobs::startup_drained();
                    tracing::info!(
                        made,
                        skipped_with_blob = super::blobs::PASSED_OVER.load(Ordering::Relaxed),
                        manifest_skipped = super::manifest::SKIPPED.load(Ordering::Relaxed),
                        kept_compute = KEPT_COMPUTE.load(Ordering::Relaxed),
                        kept_preloaded = KEPT_PRELOADED.load(Ordering::Relaxed),
                        preload_ram_skipped = PRELOAD_RAM_SKIPPED.load(Ordering::Relaxed),
                        "pipelines: startup queue drained, switching to steady workers"
                    );
                    super::shed_dxil();
                }
                if !HOLD.load(Ordering::Relaxed) {
                    batch_from = FINISHED.load(Ordering::Relaxed);
                    if shown.take().is_some() {
                        crate::overlay::hide_top();
                    }
                    continue;
                }
            } else {
                empty_since = None;
            }
            let at_phases = AT_PHASES.load(Ordering::Relaxed);
            let visible = pipeline_banner_visible(&banner, hide_banner, hold, at_phases, waiting, of);
            // Read the actual admission decision, including its recovery
            // thresholds. Never poll Windows or hold QUEUE during rendering.
            let pressure = if visible && waiting != 0 && bulk_building() {
                QUEUE.lock().unwrap_or_else(|e| e.into_inner())
                    .pressure(WORKERS.load(Ordering::Relaxed) as usize)
            } else {
                None
            };
            if visible && shown != Some((made, of, pressure)) {
                shown = Some((made, of, pressure));
                crate::overlay::show_at_top(progress_panel(made, of, pressure));
            } else if !visible && shown.take().is_some() {
                crate::overlay::hide_top();
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread for their progress, the title is not held at its menu");
        end_startup();
    }
}

/// The progress panel: the count, and a bar under it.
fn progress_panel(made: u64, of: u64, pressure: Option<Pressure>) -> crate::overlay::Panel {
    use crate::overlay::{Band, Panel, Row, Span, Tone};
    const COLUMNS: u16 = 40;
    let count = format!("{made} / {of}");
    let filled = if of == 0 { u16::MAX } else { (made * u64::from(u16::MAX) / of) as u16 };
    let mut panel = Panel {
        columns: COLUMNS,
        rows: vec![
            Row {
                band: Band::Plain,
                spans: vec![
                    Span { column: 0, text: "Compiling pipelines".into(), tone: Tone::Text },
                    Span { column: COLUMNS - count.len() as u16, text: count, tone: Tone::Value },
                ],
            },
            Row {
                band: Band::Meter { parts: vec![(filled, crate::overlay::accent_rgb())], mark: None, thick: 4 },
                spans: Vec::new(),
            },
        ],
        tabs: Vec::new(),
        active_tab: 0,
    };
    if let Some(Pressure { resource, slots }) = pressure {
        let resource = match resource {
            super::MemoryLimit::Commit => "virtual memory",
            super::MemoryLimit::Ram => "free RAM",
        };
        let workers = if slots == 1 { "worker" } else { "workers" };
        panel.rows.push(Row {
            band: Band::Plain,
            spans: vec![Span {
                column: 0,
                text: format!("Low {resource} - up to {slots} {workers}"),
                tone: Tone::Value,
            }],
        });
    }
    panel
}

/// Title pipelines created (with shaders): graphics and mesh, compute.
static CREATED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Waits for `p` while frame `frame` has budget left ([`WAIT_BUDGET`]).
///
/// The frame's budget is one for all threads together: a thread that
/// waits takes what is left of it and gives back what it did not use.
/// Counted only when a wait had ended, the budget was one per thread: each
/// of the title's five recording threads began its first wait of a frame
/// with nothing counted yet and waited the whole half second, 2.5 s of
/// waiting in every frame in which pipelines were being made (several runs:
/// "2504 ms waiting for pipelines" in each such frame).
fn wait(p: &Pending, frame: u64) {
    let _zone = larp_tracy::zone!("pipeline: wait in the frame's budget");
    // The frame the budget belongs to, and what was waited of it (or is
    // taken by a thread waiting now).
    static SPENT: Mutex<(u64, Duration)> = Mutex::new((u64::MAX, Duration::ZERO));
    let left = {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.0 != frame {
            *spent = (frame, Duration::ZERO);
        }
        let left = WAIT_BUDGET.saturating_sub(spent.1);
        spent.1 += left;
        left
    };
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    // (A graphics pipeline takes a driver well under the budget mostly;
    // one made here can take longer, and the frame's budget is spent then.)
    if !p.slow.load(Ordering::Relaxed) && !p.computes() && inline_allowed(false) && claim(p) {
        make_here(p);
    } else {
        let _blocking = BlockingWait::enter(p);
        boost_maker(p);
        until_made(p, left);
    }
    let waited = started.elapsed().min(left);
    // Inline makes and waits here stall the title's recording thread like
    // any other pipeline wait: attributed to `pso_wait` in `hitch:` lines
    // rather than left inside `thin_wait`/`prep` with `pso_wait_ms=0.0`.
    crate::host::note_hitch_us(crate::host::HITCH_PSO_WAIT, started.elapsed().as_micros() as u64);
    {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        // A frame that began meanwhile has its own budget.
        if spent.0 == frame {
            spent.1 = spent.1.saturating_sub(left - waited);
        }
    }
    #[cfg(feature = "diagnostics")]
    crate::copystat::add(
        crate::copystat::C::PipelineWaitUs,
        started.elapsed().as_micros() as u64,
    );
    #[cfg(feature = "diagnostics")]
    p.evidence.budget_wait_us.fetch_add(waited.as_micros() as u64, Ordering::Relaxed);
}

/// Where a pipeline stands with the makers.
const NOT_QUEUED: u8 = 0;
/// Listed, or created by the title, and asked for by nothing yet.
const QUEUED: u8 = 1;
/// A draw or dispatch asks for it now ([`ready`]): ahead of the queued.
const REQUESTED: u8 = 2;
const MAKING: u8 = 3;

/// How far into the graphics lane [`Queue::pop`] looks for a pipeline
/// whose new shaders no other worker is compiling: a material's variants
/// run to more than 64 in the world's load.
const GRAPHICS_SCAN: usize = 256;

struct Queue {
    /// Compute pipelines, made ahead of the graphics variants: the slowest
    /// to make start with every worker free, not as the last few.
    compute_queued: VecDeque<Arc<Pending>>,
    /// Previously drawn, bake, and cull graphics pipelines (highest graphics
    /// preload priority).
    preload_drawn: VecDeque<Arc<Pending>>,
    /// Depth-only shadow casters (`graphics_no_depth`, `rts == 0`).
    preload_shadows: VecDeque<Arc<Pending>>,
    /// Remaining non-depth-tested graphics pipelines (`graphics_no_depth`).
    preload_other: VecDeque<Arc<Pending>>,
    queued: VecDeque<Arc<Pending>>,
    holding: bool,
    deferred: VecDeque<Arc<Pending>>,
    requested: VecDeque<Arc<Pending>>,
    /// Shaders whose first pipeline is still being made, and by which
    /// worker, until that worker pops again ([`Queue::done`]).
    compiling: Vec<(usize, usize)>,
    bulk_limit: BulkLimit,
    // Only opt-in reserves can grow the fitted pool. The first phase to
    // finish closes admission permanently, even during worker creation.
    recovery: Option<StartupRecovery>,
    // Only automatically sized pools are refitted at the next bulk phase.
    automatic: Option<usize>,
    reserves_retired: bool,
    // Tighter resource at the last worker admission check (#1195).
    tighter: super::MemoryLimit,
    // One shared grace interval for previously drawn graphics. An expired
    // deadline stays expired even if more jobs or workers arrive.
    preload_deadline: Option<Instant>,
}

impl Queue {
    const fn new() -> Self {
        Self {
            compute_queued: VecDeque::new(),
            preload_drawn: VecDeque::new(),
            preload_shadows: VecDeque::new(),
            preload_other: VecDeque::new(),
            queued: VecDeque::new(),
            holding: false,
            deferred: VecDeque::new(),
            requested: VecDeque::new(),
            compiling: Vec::new(),
            bulk_limit: BulkLimit::Full,
            recovery: None,
            automatic: None,
            reserves_retired: false,
            tighter: super::MemoryLimit::Ram,
            preload_deadline: None,
        }
    }

    /// Worker `worker` made what it popped last.
    fn done(&mut self, worker: usize) {
        self.compiling.retain(|&(w, _)| w != worker);
    }

    fn has_jobs(&self) -> bool {
        !(self.requested.is_empty() && self.compute_queued.is_empty()
            && self.preload_drawn.is_empty() && self.preload_shadows.is_empty()
            && self.preload_other.is_empty() && self.queued.is_empty())
    }

    fn finish_spawning(&mut self, initial: usize, started: usize) {
        if started > initial && !self.reserves_retired {
            self.recovery = Some(StartupRecovery::new(initial, started));
            tracing::info!(initial, ceiling = started, "host pipeline workers: startup recovery enabled");
        }
    }

    fn begin_phase(&mut self) {
        if let Some(ceiling) = self.automatic {
            let mut fit = StartupRecovery::new(ceiling, ceiling);
            fit.rested = true;
            self.recovery = Some(fit);
        }
    }

    fn end_phase(&mut self, still_bulk: bool) {
        // Gameplay jobs can keep HOLD alive indefinitely after the fence.
        // Preserve the fitted burst and its memory limits until HOLD ends.
        self.reserves_retired = true;
        self.recovery = None;
        if !still_bulk {
            self.bulk_limit = BulkLimit::Full;
        }
    }

    fn retire_worker(&mut self, worker: usize, plan: &WorkerPlan, holding: bool) -> bool {
        if leaves(worker, plan.steady, holding) || (self.reserves_retired && worker >= plan.initial) {
            self.done(worker);
            return true;
        }
        false
    }

    /// Whether warm-start worker `worker` leaves because the cache it was
    /// added for turned out cold ([`startup_cache_cold`]).
    fn retire_warm_worker(&mut self, worker: usize, uncached: u64) -> bool {
        if !startup_cache_cold(uncached) {
            return false;
        }
        self.done(worker);
        // An extra worker may have consumed the only wake for a queued job.
        if self.has_jobs() {
            Work::Any.signal().notify_one();
        }
        static TOLD: AtomicBool = AtomicBool::new(false);
        if !TOLD.swap(true, Ordering::Relaxed) {
            tracing::info!(
                uncached,
                "host pipeline workers: pipelines are compiled without a cached blob, the warm-start workers leave"
            );
        }
        true
    }

    fn pressure(&self, workers: usize) -> Option<Pressure> {
        // Parked reserves aren't evidence of low RAM or commit.
        let workers = self.recovery.as_ref().map_or(workers, |r| workers.min(r.slots));
        let slots = self.bulk_limit.slots(workers);
        (slots < workers && self.has_jobs()).then_some(Pressure {
            resource: self.tighter,
            slots,
        })
    }

    // Called under QUEUE immediately before claiming work, including
    // after a wakeup. No sleeping or driver work while holding this lock.
    #[cfg(test)]
    fn pause_for_memory(&mut self, worker: usize, sample: impl FnOnce() -> Option<(u64, u64)>) -> bool {
        let generation = self.recovery.as_ref().map_or(0, |r| r.generation);
        self.pause_for_sample(worker, || sample().map(|(commit, ram)| (commit, ram, generation)))
    }

    fn pause_for_sample(&mut self, worker: usize, sample: impl FnOnce() -> Option<headroom::Sample>) -> bool {
        if worker == 0 || !self.has_jobs() {
            return false;
        }
        let sample = sample();
        let available = sample.map(|(commit, phys, _)| (commit, phys));
        if let Some(sample) = available {
            self.tighter = super::MemoryLimit::tighter(sample);
        }
        let headroom = available.map(|(commit, phys)| commit.min(phys));
        let next = self.bulk_limit.update(headroom);
        if next != self.bulk_limit {
            self.bulk_limit = next;
            if let Some((commit, phys)) = available
                && next != BulkLimit::Full
            {
                static WARNED: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];
                if !WARNED[usize::from(next == BulkLimit::Critical)].swap(true, Ordering::Relaxed) {
                    tracing::warn!(
                        avail_commit_mb = commit >> 20,
                        avail_phys_mb = phys >> 20,
                        workers = next.slots(usize::MAX),
                        "host pipeline workers: low Windows memory headroom, throttling bulk compile"
                    );
                }
            }
        }
        let slots = if let Some(recovery) = &mut self.recovery {
            recovery.observe_sample(headroom, sample.map(|s| s.2), Instant::now());
            recovery.refit_warm(next, headroom);
            recovery.admitted()
        } else {
            usize::MAX
        };
        worker >= next.slots(slots)
    }

    // A transient DXCache mapping can consume the entire preload lane in
    // skipped blob hits before a trim frees RAM. Leave unrequested
    // work in QUEUED so it can still be promoted. Never delay a draw or a
    // compute job, or wait for commit pressure to be relieved by a trim.
    fn preload_delay(
        &mut self,
        floor: u64,
        now: Instant,
        sample: impl FnOnce() -> Option<(u64, u64)>,
    ) -> Option<Duration> {
        // Match pop's treatment of promoted and title-claimed entries.
        // Stale priority entries cannot bypass the grace or trigger it
        // when the last drawn pipeline was already claimed.
        while self.preload_drawn.front().is_some_and(|p| p.queue_state.load(Ordering::Relaxed) != QUEUED) {
            self.preload_drawn.pop_front();
        }
        if self.preload_drawn.is_empty() {
            return None;
        }
        while self.requested.front().is_some_and(|p| p.queue_state.load(Ordering::Relaxed) != REQUESTED) {
            self.requested.pop_front();
        }
        while self.compute_queued.front().is_some_and(|p| p.queue_state.load(Ordering::Relaxed) != QUEUED) {
            self.compute_queued.pop_front();
        }
        if !self.requested.is_empty() || !self.compute_queued.is_empty() {
            return None;
        }
        if self.preload_deadline.is_some_and(|end| now >= end) {
            return None;
        }
        let (commit, ram) = sample()?;
        let needed = if self.preload_deadline.is_some() { floor + PRELOAD_RECOVERY_MARGIN } else { floor };
        if commit < floor || ram >= needed {
            return None;
        }
        // Two 1 s samples on the cache worker plus a short allowance for
        // the first mapped pages. Polling is bounded even on a busy host.
        let end = *self.preload_deadline.get_or_insert_with(|| {
            tracing::info!(physical_mb = ram >> 20, "pipelines: briefly deferring drawn preloads under RAM pressure");
            now + Duration::from_millis(2500)
        });
        Some((end - now).min(Duration::from_millis(100)))
    }

    // Pipelines queued before listed() began arrived in FIFO order. Establish
    // the same stable order that partition_point requires for later arrivals.
    fn order_for_hold(&mut self) {
        for lane in [&mut self.compute_queued, &mut self.queued] {
            lane.make_contiguous().sort_by_key(|p| std::cmp::Reverse(p.largest_stage()));
        }
    }

    // Entries arrive while the workers are already draining the queue.
    // Longest first during startup only. Keep equal-sized pipelines in arrival order.
    fn enqueue_background(lane: &mut VecDeque<Arc<Pending>>, p: &Arc<Pending>, hold: bool) {
        if hold {
            let bytes = p.largest_stage();
            let at = lane.partition_point(|other| other.largest_stage() >= bytes);
            lane.insert(at, p.clone());
        } else {
            lane.push_back(p.clone());
        }
    }

    fn pop_deferred(&mut self, worker: usize) -> Option<Arc<Pending>> {
        for _ in 0..DEFERRED_SCAN {
            let p = self.deferred.pop_front()?;
            let untouched = p.queue_state.load(Ordering::Relaxed) == NOT_QUEUED
                && p.asked.load(Ordering::Relaxed) == u64::MAX
                && !p.warmed.load(Ordering::Relaxed)
                && p.made.get().is_none();
            if untouched {
                self.begin(worker, &p);
                return Some(p);
            }
        }
        None
    }

    /// Queues a pipeline, or puts a queued one among those asked for.
    /// Returns whether it is new to the queue, or `None` if nothing changed.
    fn push(&mut self, p: &Arc<Pending>, priority: u8) -> Option<bool> {
        let prev = p.queue_state.load(Ordering::Relaxed);
        // A worker can release the PSO between queue()'s fast check and this lock.
        if prev >= priority || (priority == QUEUED && p.warmed.load(Ordering::Relaxed)) {
            return None;
        }
        p.queue_state.store(priority, Ordering::Relaxed);
        if priority == REQUESTED {
            self.requested.push_back(p.clone());
        } else if p.computes() {
            Self::enqueue_background(&mut self.compute_queued, p, self.holding);
        } else {
            match p.preload_tier() {
                TIER_DRAWN => self.preload_drawn.push_back(p.clone()),
                TIER_NO_DEPTH_SHADOW => self.preload_shadows.push_back(p.clone()),
                TIER_NO_DEPTH_OTHER if p.screen_pass() => self.preload_other.push_front(p.clone()),
                TIER_NO_DEPTH_OTHER | TIER_PREDICTED | TIER_RELATED | TIER_LOW_GUESS => self.preload_other.push_back(p.clone()),
                _ => Self::enqueue_background(&mut self.queued, p, self.holding),
            }
        }
        Some(prev == NOT_QUEUED)
    }

    /// [`bump`]'s work.
    fn bump(&mut self, p: &Arc<Pending>) {
        if p.queue_state.load(Ordering::Relaxed) == REQUESTED {
            // The entry further back is passed over once a worker has taken it.
            self.requested.push_front(p.clone());
        }
    }

    fn begin(&mut self, worker: usize, p: &Pending) {
        for (key, started) in p.stage_keys() {
            // The queue lock serializes first use. Only a quad pixel
            // program has the low bit set in its stage key.
            let mask = 1 << (key & 1);
            let seen = started.load(Ordering::Relaxed);
            if seen & mask == 0 {
                started.store(seen | mask, Ordering::Relaxed);
                self.compiling.push((worker, key));
            }
        }
        p.queue_state.store(MAKING, Ordering::Relaxed);
    }

    fn pop_requested(&mut self, worker: usize) -> Option<Arc<Pending>> {
        self.done(worker);
        let p = std::iter::from_fn(|| self.requested.pop_front())
            .find(|p| p.queue_state.load(Ordering::Relaxed) == REQUESTED)?;
        self.begin(worker, &p);
        Some(p)
    }

    fn pop(&mut self, worker: usize) -> Option<Arc<Pending>> {
        self.done(worker);
        // A requested entry can have been claimed by a title thread ([`claim`]).
        let requested = std::iter::from_fn(|| self.requested.pop_front())
            .find(|p| p.queue_state.load(Ordering::Relaxed) == REQUESTED);
        // Compute pipelines ahead of graphics preloads (drawn -> rts=0 shadows
        // -> other graphics_no_depth -> async depth-tested geometry), using
        // lookahead to avoid compiling the same brand-new shader on two workers.
        let p = requested
            .or_else(|| {
                std::iter::from_fn(|| self.compute_queued.pop_front())
                    .find(|p| p.queue_state.load(Ordering::Relaxed) == QUEUED)
            })
            .or_else(|| Self::pop_from_graphics(&mut self.preload_drawn, &self.compiling))
            .or_else(|| Self::pop_from_graphics(&mut self.preload_shadows, &self.compiling))
            .or_else(|| Self::pop_from_graphics(&mut self.preload_other, &self.compiling))
            .or_else(|| Self::pop_from_graphics(&mut self.queued, &self.compiling))?;
        self.begin(worker, &p);
        Some(p)
    }

    /// The first queued graphics pipeline in `lane` none of whose shaders
    /// another worker is compiling for the first time, within [`GRAPHICS_SCAN`]
    /// of the front; else the front one (larpcity/larp#4434: -14% cold CPU).
    fn pop_from_graphics(
        lane: &mut VecDeque<Arc<Pending>>,
        compiling: &[(usize, usize)],
    ) -> Option<Arc<Pending>> {
        while lane.front().is_some_and(|p| p.queue_state.load(Ordering::Relaxed) != QUEUED) {
            lane.pop_front();
        }
        let at = if compiling.is_empty() {
            0
        } else {
            lane.iter()
                .take(GRAPHICS_SCAN)
                .position(|p| {
                    p.queue_state.load(Ordering::Relaxed) == QUEUED
                        && !p.stage_keys().any(|(k, _)| compiling.iter().any(|&(_, c)| c == k))
                })
                .unwrap_or(0)
        };
        lane.remove(at)
    }
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue::new());

// A shared notify_one can wake a worker that cannot take the only queued PSO.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Work {
    Any,
    Requested,
    Parked,
}

impl Work {
    fn for_worker(worker: usize, cap: usize, requested_cap: usize, bulk: bool) -> Self {
        if bulk || worker < cap {
            Self::Any
        } else if worker < requested_cap {
            Self::Requested
        } else {
            Self::Parked
        }
    }

    fn wake_targets(priority: u8) -> &'static [Self] {
        if priority == REQUESTED {
            &[Self::Any, Self::Requested]
        } else {
            &[Self::Any]
        }
    }

    fn signal(self) -> &'static Condvar {
        static AVAILABLE: [Condvar; 3] = [const { Condvar::new() }; 3];
        &AVAILABLE[self as usize]
    }
}

fn set_worker_phase(flag: &AtomicBool, active: bool) {
    // Reclassify sleepers under the same lock as the eligibility check and wait.
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if active && !bulk_building() {
        headroom::invalidate();
        queue.begin_phase();
    }
    if std::ptr::eq(flag, &HOLD) {
        if active && !queue.holding {
            queue.order_for_hold();
        }
        queue.holding = active;
    }
    flag.store(active, Ordering::Relaxed);
    if !active {
        queue.end_phase(bulk_building());
    }
    for work in [Work::Any, Work::Requested, Work::Parked] {
        work.signal().notify_all();
    }
}

/// When all spawns failed, a draw must still serialize with a warm-up's
/// decision to release. Either the producer sees the request and keeps its
/// result, or the draw claims the released pipeline here. Drop the guard
/// before making it, since the release path also locks QUEUE.
fn claim_without_workers(p: &Pending, priority: u8) -> bool {
    let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if p.queue_state.load(Ordering::Relaxed) != NOT_QUEUED
        || (priority == QUEUED && p.warmed.load(Ordering::Relaxed))
    {
        return false;
    }
    p.queue_state.store(MAKING, Ordering::Relaxed);
    true
}

/// Queues `p`, or puts it ahead of the queued for a draw that asks. Queue
/// changes and worker claims happen under the same lock.
fn start(p: &Arc<Pending>, priority: u8) {
    // An ask looks under the lock ([`Queue::push`]): a worker may be about
    // to release the pipeline it is making ([`Pending::make`]).
    if priority != REQUESTED && p.queue_state.load(Ordering::Relaxed) >= priority {
        return;
    }
    if !workers() {
        if claim_without_workers(p, priority) {
            p.make_caught();
        }
        return;
    }
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(new) = queue.push(p, priority) {
        if new {
            PEAK.fetch_max(WAITING.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
        }
        drop(queue);
        for work in Work::wake_targets(priority) {
            work.signal().notify_one();
        }
    }
}

/// The most in-world workers [`in_world_default_cap`] gives with
/// `LARP_IN_WORLD_WORKERS_WIDE` on (3 with it off).
const IN_WORLD_WIDE_MOST: usize = 4;

/// `LARP_IN_WORLD_WORKERS_WIDE` (default on; `0`/`off` restores the cap of 3).
fn in_world_wide() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch_on(std::env::var("LARP_IN_WORLD_WORKERS_WIDE").ok().as_deref()))
}

/// The in-world worker cap for `logical` processors: a sixth of them, 1 to
/// 3 (MiniXS #501, 2 on 6C/12T), or to [`IN_WORLD_WIDE_MOST`] with `wide`:
/// 4 on a 24-thread CPU (8P+8E), whose idle efficiency cores drain the
/// pipelines a drive's cell crossings and a fight's first effects ask for;
/// unchanged under 24 threads.
fn in_world_default_cap(logical: usize, wide: bool) -> usize {
    (logical / 6).clamp(1, if wide { IN_WORLD_WIDE_MOST } else { 3 })
}

/// The workers that take pipelines draws are waiting for in-world: a third
/// of the processors, 2 to 3, and at least the cap ([`in_world_default_cap`]);
/// with the cap at [`IN_WORLD_WIDE_MOST`], one more past it, so an asked-for
/// pipeline finds a worker free while the others make queued ones.
fn in_world_requested_default(logical: usize, cap: usize, wide: bool) -> usize {
    let extra = usize::from(wide && cap >= IN_WORLD_WIDE_MOST);
    (logical / 3).clamp(2, 3).max(cap + extra)
}

/// How many pipeline workers may run concurrently during active gameplay
/// (`!bulk_building()`): [`in_world_default_cap`], overrideable via
/// `LARP_IN_WORLD_PIPELINE_WORKERS`.
fn in_world_worker_cap() -> usize {
    static CAP: OnceLock<usize> = OnceLock::new();
    *CAP.get_or_init(|| {
        let logical = std::thread::available_parallelism().map_or(4, |n| n.get());
        let default = in_world_default_cap(logical, in_world_wide());
        let cap = std::env::var("LARP_IN_WORLD_PIPELINE_WORKERS")
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .map(|n| n.max(1))
            .unwrap_or(default);
        tracing::info!(
            in_world_cap = cap,
            logical,
            wide = in_world_wide(),
            "host pipeline workers: in-world concurrency cap (LARP_IN_WORLD_WORKERS_WIDE)"
        );
        cap
    })
}

fn in_world_requested_cap() -> usize {
    static CAP: OnceLock<usize> = OnceLock::new();
    *CAP.get_or_init(|| {
        let logical = std::thread::available_parallelism().map_or(4, |n| n.get());
        in_world_requested_default(logical, in_world_worker_cap(), in_world_wide())
    })
}

/// `LARP_IN_PLAY_WORKERS` (Wave 6H, LMB v0.6.3 `in_play_worker_cap`):
/// how many workers make pipelines once gameplay has begun
/// ([`IN_PLAY_AFTER_PRESENTS`], no startup hold, no render-phase wait), for
/// queued and asked-for ones alike, so a fight's first effects do not have
/// the driver's compiler (`nvgpucomp64.dll`) spread over 12 to 24 threads
/// that starve the title's render threads. Default 2; `0` keeps the in-world
/// caps ([`in_world_worker_cap`], [`in_world_requested_cap`]); `None`: no cap.
fn in_play_worker_cap(configured: Option<&str>) -> Option<usize> {
    match configured.and_then(|v| v.trim().parse::<usize>().ok()) {
        Some(0) => None,
        Some(n) => Some(n),
        None => Some(IN_PLAY_WORKERS),
    }
}

/// [`in_play_worker_cap`]'s default.
const IN_PLAY_WORKERS: usize = 2;

/// [`in_play_worker_cap`], read once.
fn in_play_cap() -> Option<usize> {
    static CAP: OnceLock<Option<usize>> = OnceLock::new();
    *CAP.get_or_init(|| {
        let cap = in_play_worker_cap(std::env::var("LARP_IN_PLAY_WORKERS").ok().as_deref());
        tracing::info!(
            in_play_cap = ?cap,
            after_presents = IN_PLAY_AFTER_PRESENTS,
            "host pipeline workers: in-play concurrency cap (LARP_IN_PLAY_WORKERS)"
        );
        cap
    })
}

/// The in-world caps (any work, asked-for work) under the in-play cap
/// `play` once `capped` ([`play_capped`]).
///
/// The cap holds whatever the backlog once the world is drawn: 0.4.1 lifted
/// it from 2048 waiting pipelines, and a first start after an update (the
/// whole startup list queued again) then took every core in the world, with
/// hitches and late textures until it drained.
fn capped_for_play((cap, req_cap): (usize, usize), play: Option<usize>, capped: bool) -> (usize, usize) {
    match play {
        Some(most) if capped => (cap.min(most), req_cap.min(most)),
        _ => (cap, req_cap),
    }
}

/// Draws per frame from which the world counts as drawn: the menu and
/// loading screens draw a few tens, the world thousands.
const WORLD_DRAWS_PER_FRAME: u64 = 1000;

/// Whether the in-play cap applies: in play ([`in_play`]) with the world
/// drawn. The in-play signal (presents past the title's splash) fires at the
/// menu, long before the startup list has drained; until the world is drawn
/// every worker keeps building, as before play.
fn play_capped(playing: bool, draws_per_frame: u64) -> bool {
    playing && draws_per_frame >= WORLD_DRAWS_PER_FRAME
}

/// Whether the workers last looked at the queue under the in-play cap
/// ([`play_capped`], [`next`]).
static IN_PLAY: AtomicBool = AtomicBool::new(false);

/// Whether burst worker `index` leaves once startup compilation ends
/// (`index >= steady && !holding`).
fn leaves(index: usize, steady: usize, holding: bool) -> bool {
    index >= steady && !holding
}

// Explicit worker counts are capped at 32. Size dynamically for the "low"
// and "medium" presets on hosts with many processor groups.
static PIPELINE_WORKER_SLOTS: OnceLock<Box<[WorkerSlot]>> = OnceLock::new();

fn boost_pipeline_owner(p: &Pending) {
    let Some(slots) = PIPELINE_WORKER_SLOTS.get() else { return };
    static PRIORITY: OnceLock<i32> = OnceLock::new();
    let level = *PRIORITY.get_or_init(|| match std::env::var("LARP_PIPELINE_HOLD_PRIORITY") {
        Ok(v) if v.trim().eq_ignore_ascii_case("normal") => 0,
        _ => 1,
    });
    // Only a full wait warrants donation. Reserve ABOVE_NORMAL for loading.
    donate_priority(p, slots, if bulk_building() { level } else { BOOST_MAKER_LEVEL });
}

/// Avoid priority inversion on long, blocking waits. Ordinary requests,
/// budgeted effects and optional quads never touch the worker slot. Only
/// the current owner can inherit priority, until its guard drops.
fn boost_maker(p: &Pending) {
    boost_maker_with(p, PIPELINE_WORKER_SLOTS.get().map(|s| &s[..]), bulk_building());
}

/// [`boost_maker`] with the workers' `slots` and whether a bulk build runs.
fn boost_maker_with(p: &Pending, slots: Option<&[WorkerSlot]>, bulk: bool) {
    if bulk {
        return;
    }
    if let Some(slots) = slots {
        donate_priority(p, slots, BOOST_MAKER_LEVEL);
    }
}

/// `THREAD_PRIORITY_NORMAL`: what [`boost_maker`] lends.
const BOOST_MAKER_LEVEL: i32 = 0;

fn donate_priority(p: &Pending, slots: &[WorkerSlot], level: i32) {
    let Some((index, epoch)) = unpack_owner(p.owner.load(Ordering::SeqCst)) else { return };
    let Some(slot) = slots.get(index) else { return };
    slot.boost_if_epoch_with(epoch, false, |handle, _, _| {
        // SAFETY: the registration keeps the duplicate alive under the slot lock.
        let raised = handle != 0 && unsafe {
            windows_sys::Win32::System::Threading::SetThreadPriority(handle as _, level) != 0
        };
        if raised {
            lend_all_cores(handle);
        }
        raised
    });
}

/// Lifts a worker's in-play selection of the slower cores
/// (`crate::host::background_thread`) while a draw waits, or will wait, for
/// what it compiles: raised priority alone left the title's thread standing
/// behind a compile on an E-core. `handle` 0 is the calling thread. Its own
/// guard puts the selection back ([`PipelineOwnerGuard`]).
fn lend_all_cores(handle: usize) -> bool {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadSelectedCpuSets};
    // SAFETY: the pseudo-handle, or a registration's duplicate kept alive by
    // the slot lock. No sets and a count of zero clear the selection.
    unsafe {
        let thread = if handle == 0 { GetCurrentThread() } else { handle as _ };
        SetThreadSelectedCpuSets(thread, std::ptr::null(), 0) != 0
    }
}

struct PipelineOwnerGuard<'a> {
    p: Arc<Pending>,
    slot: &'a WorkerSlot,
    token: u64,
    bulk: bool,
    /// The worker compiles this one on any core ([`lend_all_cores`]).
    all_cores: bool,
    current_bulk: &'a mut Option<bool>,
}

impl<'a> PipelineOwnerGuard<'a> {
    fn begin(
        p: Arc<Pending>, slot: &'a WorkerSlot, index: usize, bulk: bool,
        current_bulk: &'a mut Option<bool>,
    ) -> Self {
        let token = pack_owner(index, slot.begin_recording());
        p.owner.store(token, Ordering::SeqCst);
        Self { p, slot, token, bulk, all_cores: false, current_bulk }
    }

    fn prepare(&mut self) {
        let current_bulk = &mut *self.current_bulk;
        // REQUESTED means queue order only. A first draw can fall back or
        // return immediately without ever blocking on this worker.
        if *current_bulk != Some(self.bulk) {
            self.slot.if_unboosted(|| sync_worker_priority(self.bulk, current_bulk));
        }
        // A draw with one of these waits in full however long it takes, so
        // it starts on the fast cores, at the background priority.
        if !self.bulk && self.p.blocks_draw() {
            self.all_cores = lend_all_cores(0);
        }
        if !self.bulk && self.p.blocking.load(Ordering::SeqCst) != 0
            && let Some((_, epoch)) = unpack_owner(self.token)
        {
            self.slot.boost_if_epoch_with(epoch, true, |_, _, _| {
                self.all_cores |= lend_all_cores(0);
                set_compile_priority(BOOST_MAKER_LEVEL)
            });
        }
    }
}

fn set_compile_priority(level: i32) -> bool {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority};
    // SAFETY: synchronous call on the compiling thread.
    unsafe { SetThreadPriority(GetCurrentThread(), level) != 0 }
}

impl Drop for PipelineOwnerGuard<'_> {
    fn drop(&mut self) {
        // An unasked warm-up can release and requeue this same Pending
        // before returning. Never clear its successor's owner.
        let _ = self.p.owner.compare_exchange(self.token, 0, Ordering::Release, Ordering::Relaxed);
        self.slot.end_recording();
        // A donation can beat prepare() after a bulk transition. The restored
        // baseline then belongs to this job, not to the cached worker mode.
        let raised = self.slot.is_boosted();
        let baseline = if self.bulk { 0 } else { -1 };
        self.slot.ensure_normal_with(|_, _, _| set_compile_priority(baseline));
        if raised || self.all_cores {
            // Forget the background selection a donation cleared, so the
            // worker's next look at its priority makes it again.
            crate::host::background_thread(false);
            *self.current_bulk = None;
        }
    }
}

/// What a worker does next ([`next`]).
enum Job<'a> {
    /// Make a queued or asked-for pipeline.
    Make(PipelineOwnerGuard<'a>),
    /// Jobs outside WAITING still accept priority donations.
    Deferred(PipelineOwnerGuard<'a>),
    /// Load one released pipeline from its blob while idle in play (`hydrate`).
    Hydrate(Arc<Pending>),
    /// Make one again that was let go as cold (`again`).
    Again(PipelineOwnerGuard<'a>),
}

fn next<'a>(
    worker: usize,
    plan: &WorkerPlan,
    current_bulk: &'a mut Option<bool>,
    mut hydration: Option<&mut hydrate::Pass>,
) -> Option<Job<'a>> {
    let drawn_floor = drawn_preload_floor();
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let world_caps = (in_world_worker_cap(), in_world_requested_cap());
    loop {
        if queue.retire_worker(worker, plan, startup_active()) {
            return None;
        }
        // Only warm additions have indices beyond the original pool,
        // including any recovery reserves counted in plan.spawn.
        if worker >= plan.spawn && queue.retire_warm_worker(worker, uncached_creations()) {
            return None;
        }
        let bulk = bulk_building();
        let playing = in_play(bulk, crate::queue::presented());
        let capped = play_capped(playing, crate::host::recent_draws_per_frame());
        if IN_PLAY.load(Ordering::Relaxed) != capped {
            // Workers asleep on a lane they no longer serve (or may serve
            // again) look at the queue again under the new caps.
            IN_PLAY.store(capped, Ordering::Relaxed);
            for work in [Work::Any, Work::Requested, Work::Parked] {
                work.signal().notify_all();
            }
        }
        let (cap, req_cap) = capped_for_play(world_caps, in_play_cap(), capped);
        let mut headroom = None;
        let mut sample = || *headroom.get_or_insert_with(|| headroom::sample(headroom::MAX_AGE));
        if bulk && queue.pause_for_sample(worker, &mut sample) {
            queue.done(worker);
            // Hand the wake to another eligible worker before parking. Worker
            // zero always drains, even if this was the only job enqueued.
            Work::Any.signal().notify_one();
            queue = Work::Parked.signal().wait_timeout(queue, Duration::from_millis(100))
                .unwrap_or_else(|e| e.into_inner()).0;
            continue;
        }
        let work = Work::for_worker(worker, cap, req_cap, bulk);
        // At phase creation HOLD may have cleared. Only workers eligible
        // to pop a preload can wait here or consume a compute notification.
        if matches!(work, Work::Any) && crate::drivercache::pressure_check_pending()
            && PHASE_PRELOADS.enabled(bulk)
            && let Some(floor) = drawn_floor
            && let Some(delay) = queue.preload_delay(floor, Instant::now(), || sample().map(|(c, p, _)| (c, p)))
        {
            queue.done(worker);
            queue = work.signal().wait_timeout(queue, delay)
                .unwrap_or_else(|e| e.into_inner()).0;
            continue;
        }
        let popped = match work {
            Work::Any => queue.pop(worker),
            Work::Requested => queue.pop_requested(worker),
            Work::Parked => {
                queue.done(worker);
                None
            }
        };
        if let Some(p) = popped {
            // Publish while still holding QUEUE. A failed claim can now
            // immediately donate priority, even before the first make call.
            let slot = &PIPELINE_WORKER_SLOTS.get().unwrap()[worker];
            return Some(Job::Make(PipelineOwnerGuard::begin(p, slot, worker, bulk, current_bulk)));
        }
        // Reserve a worker for demand and recheck after sampling outside QUEUE.
        let has_deferred = worker < DRAIN_WORKERS && !queue.deferred.is_empty();
        let can_drain = || drains_deferred(
            worker, plan.steady.min(WORKERS.load(Ordering::Relaxed) as usize), cap,
            waiting(), in_play_now() && !recovering_preloads(),
        );
        if has_deferred && can_drain() {
            drop(queue);
            let room = avail_memory_headroom().is_some_and(|(commit, ram)| commit.min(ram) >= RESUME_BYTES);
            queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            if !can_drain() || queue.has_jobs() {
                continue;
            }
            if room {
                if let Some(p) = queue.pop_deferred(worker) {
                    let slot = &PIPELINE_WORKER_SLOTS.get().unwrap()[worker];
                    return Some(Job::Deferred(PipelineOwnerGuard::begin(p, slot, worker, false, current_bulk)));
                }
                continue;
            }
        }
        // With nothing to make in play, one worker makes those let go as cold
        // again, a few milliseconds apart (`again`).
        if playing && worker == again::worker(cap, plan.steady) && let Some(due) = again::due() {
            if due.is_zero() && let Some(p) = again::claim() {
                let slot = &PIPELINE_WORKER_SLOTS.get().unwrap()[worker];
                return Some(Job::Again(PipelineOwnerGuard::begin(p, slot, worker, bulk, current_bulk)));
            }
            if let Some(due) = again::due() {
                queue = work.signal().wait_timeout(queue, due.max(again::GAP)).unwrap_or_else(|e| e.into_inner()).0;
                continue;
            }
        }
        // Wave 6H: with nothing to make in play, one worker loads released
        // pipelines from their blobs while nothing else is made or waited
        // for (`hydrate`), a few milliseconds apart.
        if let Some(pass) = hydration.as_deref_mut()
            && playing
            && work != Work::Parked
            && !pass.exhausted()
        {
            if pass.delay().is_zero() {
                if hydrate::idle() {
                    drop(queue);
                    // This worker may have slept across the end of a bulk build.
                    sync_worker_priority(false, current_bulk);
                    let ready = pass.prepare();
                    queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
                    if ready && !bulk_building() && hydrate::idle() && let Some(p) = pass.claim() {
                        return Some(Job::Hydrate(p));
                    }
                    continue;
                }
                pass.postpone();
            }
            let delay = pass.delay().max(hydrate::GAP);
            queue = work.signal().wait_timeout(queue, delay).unwrap_or_else(|e| e.into_inner()).0;
            continue;
        }
        queue = if has_deferred {
            work.signal().wait_timeout(queue, DRAIN_RETRY).unwrap_or_else(|e| e.into_inner()).0
        } else {
            work.signal().wait(queue).unwrap_or_else(|e| e.into_inner())
        };
    }
}

#[repr(C)]
struct MemoryStatusEx {
    dw_length: u32,
    dw_memory_load: u32,
    ull_total_phys: u64,
    ull_avail_phys: u64,
    ull_total_page_file: u64,
    ull_avail_page_file: u64,
    ull_total_virtual: u64,
    ull_avail_virtual: u64,
    ull_avail_extended_virtual: u64,
}

fn memory_status() -> Option<MemoryStatusEx> {
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }
    let mut mem = MemoryStatusEx {
        dw_length: size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };
    // SAFETY: valid initialized MEMORYSTATUSEX with dw_length == 64.
    (unsafe { GlobalMemoryStatusEx(&mut mem) } != 0).then_some(mem)
}

/// Installed physical RAM in GiB (rounded down), or `None` if unavailable.
fn total_ram_gib() -> Option<u64> {
    memory_status().filter(|m| m.ull_total_phys > 0).map(|m| m.ull_total_phys >> 30)
}

// VGLALALA #1161, vodka-rdna #27 and v1.3.0 (#41, #47). The breakable-glass
// prepass can hang or crash amdxc64 on RDNA 2 and 4. Offline preparation
// and live creation must skip the same shader even with a cached blob.
static GLASS: GlassPolicy = GlassPolicy { device: AtomicU32::new(0), asked: OnceLock::new() };

#[derive(Default)]
struct GlassPolicy {
    device: AtomicU32,
    asked: OnceLock<Option<bool>>,
}

/// Called for the selected AMD adapter before starting pipeline workers.
pub(crate) fn set_glass_safe_device(device: u32) {
    GLASS.device.store(device, Ordering::Relaxed);
}

fn glass_safe_device(device: u32) -> bool {
    // Radeon RX display IDs from pciutils/pciids (vendor 1002). Use explicit
    // IDs because the RX 7600M XT (0x73F0) falls among the older Navi IDs.
    matches!(
        device,
        0x744C // Navi 31
        | 0x747E // Navi 32
        | 0x73F0 | 0x7480 | 0x7483 | 0x7499 | 0x749F // Navi 33
    )
}

fn glass_override(value: Result<String, std::env::VarError>) -> (Option<bool>, &'static str) {
    match value.as_deref().map(str::trim) {
        Ok("1") => (Some(true), "1"),
        Ok("0") => (Some(false), "0"),
        Err(std::env::VarError::NotPresent) => (None, "absent"),
        _ => (None, "invalid"),
    }
}

impl GlassPolicy {
    fn skip(
        &self,
        hash: &str,
        amd: bool,
        read: impl FnOnce() -> Result<String, std::env::VarError>,
    ) -> bool {
        if !amd || !hash.eq_ignore_ascii_case("cad3ecfdcdcf2a7d") {
            return false;
        }
        let device = self.device.load(Ordering::Relaxed);
        let safe = glass_safe_device(device);
        // Report what this process actually received on the first glass decision (#1142).
        let asked = self.asked.get_or_init(|| {
            let (asked, setting) = glass_override(read());
            let action = |compile| if compile { "compile" } else { "skip" };
            tracing::info!(
                device = format_args!("{device:#06x}"),
                default = action(safe),
                LARP_AMD_GLASS_PREPASS = setting,
                effective = action(asked.unwrap_or(safe)),
                "pipelines: AMD glass prepass policy"
            );
            asked
        });
        !asked.unwrap_or(safe)
    }
}

pub(crate) fn left_out_on_amd(hash: &str) -> bool {
    GLASS.skip(hash, larp_shader::emit::host_is_amd(), || std::env::var("LARP_AMD_GLASS_PREPASS"))
}

/// The most pipeline workers a PC's physical memory lets compile concurrently
/// (~400–600 MB driver working set each; 32 GiB capped at 8 so PCs with
/// background apps open do not exhaust physical RAM and thrash the pagefile, #239).
fn memory_cap(ram_gib: Option<u64>) -> usize {
    match ram_gib {
        Some(gb) if gb <= 16 => 4,
        Some(gb) if gb <= 24 => 6,
        Some(gb) if gb <= 32 => 8,
        Some(gb) if gb <= 64 => 16,
        Some(_) => 24,
        None => 8,
    }
}

/// Steady worker count: three quarters of logical processors, capped by RAM.
fn default_workers_for(logical: usize, ram_gib: Option<u64>) -> usize {
    (logical * 3 / 4).clamp(2, 24).min(memory_cap(ram_gib)).max(2)
}

/// Startup menu-hold burst worker count: up to 100% of logical processors
/// (capped at 24 and by RAM) while the title waits at its menu; extra workers
/// past `steady` exit once the hold ends (`larpcity/larp`).
fn hold_workers_for(logical: usize, ram_gib: Option<u64>) -> usize {
    logical.clamp(2, 24).min(memory_cap(ram_gib)).max(default_workers_for(logical, ram_gib))
}

// AMD's driver compiler can crash with more than eight jobs in flight
// (larp #208). Keep explicit overrides and the lower memory caps.
fn worker_limits(logical: usize, ram_gib: Option<u64>, asked: Option<usize>, amd: bool) -> (usize, usize) {
    if let Some(n) = asked {
        return (n, n);
    }
    let cap = if amd { 8 } else { usize::MAX };
    (default_workers_for(logical, ram_gib).min(cap), hold_workers_for(logical, ram_gib).min(cap))
}

/// Free physical RAM each pipeline worker is sized for at the start
/// ([`fit_to_free_ram`]): a translation and the driver's compile, with the
/// title loading alongside (#244: 8 workers on a 32 GiB PC still ran it
/// out of physical RAM).
const PHYS_PER_WORKER: u64 = 3 << 29;

/// `(steady, while_held)` worker counts fitted to `avail_phys` bytes of free
/// physical RAM at the start: one per [`PHYS_PER_WORKER`] at most, never
/// under [`THROTTLED_WORKERS`] (nor over the counts given); as given when
/// it is not known.
fn fit_to_free_ram(counts: (usize, usize), avail_phys: Option<u64>) -> (usize, usize) {
    let (steady, while_held) = counts;
    let Some(avail) = avail_phys else {
        return counts;
    };
    let cap = usize::try_from(avail / PHYS_PER_WORKER).unwrap_or(usize::MAX).max(THROTTLED_WORKERS);
    (steady.min(cap), while_held.min(cap))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WorkerPlan {
    steady: usize,
    initial: usize,
    spawn: usize,
}

fn worker_plan(
    logical: usize,
    ram_gib: Option<u64>,
    asked: Option<usize>,
    amd: bool,
    avail_phys: Option<u64>,
    in_world: Option<usize>,
    recover: bool,
) -> WorkerPlan {
    let limits = worker_limits(logical, ram_gib, asked, amd);
    let (steady, initial) = if asked.is_some() { limits } else { fit_to_free_ram(limits, avail_phys) };
    WorkerPlan {
        // Never let reserve threads raise the retirement threshold.
        steady: in_world.map_or(steady, |n| n.clamp(1, initial.max(1))),
        initial,
        spawn: if recover && asked.is_none() { limits.1 } else { initial },
    }
}

fn intel_cpu() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        let cpu = std::arch::x86_64::__cpuid(0);
        [cpu.ebx, cpu.edx, cpu.ecx] == [*b"Genu", *b"ineI", *b"ntel"].map(u32::from_le_bytes)
    }
    #[cfg(not(target_arch = "x86_64"))]
    false
}

/// Apply Intel's compiler cap to the warm burst as well, preserving
/// explicit counts and any tighter RAM or AMD driver limit.
fn cap_compilers(
    mut plan: WorkerPlan, ceiling: Option<usize>, asked: Option<usize>,
    intel: bool,
) -> (WorkerPlan, Option<usize>) {
    if asked.is_none() && intel {
        const CAP: usize = 16;
        plan.steady = plan.steady.min(CAP);
        plan.initial = plan.initial.min(CAP);
        plan.spawn = plan.spawn.min(CAP);
        (plan, ceiling.map(|n| n.min(CAP)))
    } else {
        (plan, ceiling)
    }
}

/// `LARP_PIPELINE_WORKERS` (or `LARP_PRELOAD_THREADS` / `LARP_PRELOAD_CPU`:
/// `low`, `medium`, `high`, `max`, or a number) overrides both counts.
/// Also returns the ceiling for additional warm startup workers.
fn worker_count() -> (WorkerPlan, Option<usize>, bool) {
    let logical = std::thread::available_parallelism().map_or(4, |n| n.get());
    let ram_gib = total_ram_gib();
    let env_val = std::env::var("LARP_PIPELINE_WORKERS")
        .or_else(|_| std::env::var("LARP_PRELOAD_THREADS"))
        .or_else(|_| std::env::var("LARP_PRELOAD_CPU"))
        .ok();
    let asked = match env_val.as_deref().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("low") => Some((logical / 4).max(1)),
        Some("medium" | "med") => Some((logical / 2).max(2)),
        Some("high") => Some((logical * 3 / 4).clamp(2, 24)),
        Some("max" | "full") => Some(logical.clamp(2, 32)),
        Some(n) => n.parse::<usize>().ok().map(|v| v.clamp(1, 32)),
        None => None,
    };
    let avail_phys = memory_status().map(|m| m.ull_avail_phys);
    let in_world = std::env::var("LARP_IN_WORLD_PIPELINE_WORKERS")
        .ok().and_then(|n| n.trim().parse::<usize>().ok());
    let recover = startup_active()
        && std::env::var_os("LARP_PIPELINE_RECOVERY").is_some_and(|v| v == "1")
        && !QUEUE.lock().unwrap_or_else(|e| e.into_inner()).reserves_retired;
    let amd = larp_shader::emit::host_is_amd();
    let plan = worker_plan(logical, ram_gib, asked, amd, avail_phys, in_world, recover);
    let (plan, ceiling) = cap_compilers(
        plan, warm_ceiling(logical, asked, amd, recover), asked, intel_cpu(),
    );
    tracing::info!(
        workers = plan.steady, while_held = plan.initial, logical,
        ram_gib = ?ram_gib, avail_phys_mb = ?avail_phys.map(|b| b >> 20),
        "host pipeline workers: started"
    );
    (plan, ceiling, asked.is_none())
}

// Adapted from VODKA v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later
/// Free memory budgeted for each warm-start worker. It mostly creates
/// pipelines from their blobs, without the translation and compile that
/// [`PHYS_PER_WORKER`] allows for. This still covers the driver's working
/// set for the one compile it may have begun when the cache proves cold.
const WARM_BYTES_PER_WORKER: u64 = 1 << 29;

/// Pipelines this run may compile without a usable blob before the warm-start
/// workers leave. A warm start has next to none. After a driver update every
/// blob is refused, so the first jobs of the pool already pass this.
const WARM_UNCACHED_LIMIT: u64 = 8;

/// The most workers a warm start may run: one per logical processor, at
/// most 24. `None` keeps the pool as planned: the count was asked for, the
/// AMD driver caps it (larp #208), or the opt-in recovery grows it.
fn warm_ceiling(logical: usize, asked: Option<usize>, amd: bool, recover: bool) -> Option<usize> {
    (asked.is_none() && !amd && !recover).then(|| logical.clamp(2, 24))
}

/// Successful uncached creations in this run, including refused or damaged
/// blobs rebuilt by the driver. The 0.4.3 counter advances on completion.
fn uncached_creations() -> u64 {
    // Coordinator: use blobs::cache_summary() no_entry + damaged + refused once exposed, to count before compilation.
    super::blobs::MADE.load(Ordering::Relaxed)
}

fn startup_cache_cold(uncached: u64) -> bool {
    uncached > WARM_UNCACHED_LIMIT
}

/// How many warm-start workers fit in `headroom` (physical or commit, the
/// tighter) on top of a pool of `started`. It first keeps [`PHYS_PER_WORKER`]
/// for each worker of the pool and [`RESUME_BYTES`] clear of the memory
/// throttle. Only the rest is shared out, so a 16 GB PC gains few or none.
fn warm_room(started: usize, headroom: u64) -> usize {
    let kept = started as u64 * PHYS_PER_WORKER + RESUME_BYTES;
    usize::try_from(headroom.saturating_sub(kept) / WARM_BYTES_PER_WORKER).unwrap_or(usize::MAX)
}

/// The pool [`workers`] started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pool {
    plan: WorkerPlan,
    ceiling: Option<usize>,
    started: usize,
    prebind: bool,
}

impl Pool {
    /// The worker count for a warm start, never under those started. The
    /// free `headroom` (physical or commit, the tighter) first keeps
    /// [`PHYS_PER_WORKER`] for each worker already running and
    /// [`RESUME_BYTES`] clear of the memory throttle. Only the rest is
    /// shared out, so a 16 GB PC gains few workers or none.
    fn warm_target(&self, holding: bool, uncached: u64, headroom: Option<u64>) -> usize {
        let (Some(ceiling), Some(headroom)) = (self.ceiling, headroom) else { return self.started };
        // A failed spawn is no reason to start more threads.
        if !holding || self.started != self.plan.spawn || startup_cache_cold(uncached) {
            return self.started;
        }
        self.started.saturating_add(warm_room(self.started, headroom)).min(ceiling).max(self.started)
    }
}

/// The pool's start and the warm manifest's load happen on different threads
/// in either order. One lock holds both, so whichever comes second, and only
/// that one, adds the warm-start workers.
struct WarmStart {
    pool: Option<Pool>,
    manifest: bool,
    taken: bool,
}

impl WarmStart {
    const fn new() -> Self {
        Self { pool: None, manifest: false, taken: false }
    }

    fn pool_started(&mut self, pool: Pool) -> Option<Pool> {
        self.pool = Some(pool);
        self.take()
    }

    fn manifest_loaded(&mut self) -> Option<Pool> {
        self.manifest = true;
        self.take()
    }

    fn take(&mut self) -> Option<Pool> {
        if self.taken || !self.manifest {
            return None;
        }
        let pool = self.pool?;
        self.taken = true;
        Some(pool)
    }
}

static WARM_START: Mutex<WarmStart> = Mutex::new(WarmStart::new());

/// The warm manifest has entries (`super::manifest::load`). The startup queue
/// is then mostly blob loads, while the RAM caps on the pool are sized for
/// compiles (#244), so more workers drain it sooner. They stop at the
/// render-phase fence or with the startup hold ([`Queue::retire_worker`]),
/// pause under memory pressure like the others ([`next`]), and leave if the
/// cache proves cold ([`Queue::retire_warm_worker`]).
pub(super) fn warm_manifest_loaded() {
    let pool = WARM_START.lock().unwrap_or_else(|e| e.into_inner()).manifest_loaded();
    if let Some(pool) = pool {
        add_warm_start_workers(pool);
    }
}

/// Called without `WARM_START` held.
fn add_warm_start_workers(pool: Pool) {
    // A phase that ends after this check retires them on their first poll.
    let holding = startup_active() && !QUEUE.lock().unwrap_or_else(|e| e.into_inner()).reserves_retired;
    let headroom = avail_memory_headroom().map(|(commit, phys)| commit.min(phys));
    let target = pool.warm_target(holding, uncached_creations(), headroom);
    if let Some(fit) = &mut QUEUE.lock().unwrap_or_else(|e| e.into_inner()).recovery {
        fit.add_warm(target - pool.started);
    }
    let mut workers = pool.started;
    while workers < target && spawn_worker(workers, pool.plan, pool.prebind).is_some() {
        workers += 1;
    }
    if workers > pool.started {
        tracing::info!(
            added = workers - pool.started,
            workers,
            headroom_mb = ?headroom.map(|b| b >> 20),
            "host pipeline workers: warm start, more until the startup queue is drained"
        );
    }
}

/// Tightest of Windows virtual commit headroom (`ullAvailPageFile`) and
/// physical free RAM (`ullAvailPhys`): monitoring both prevents high-core
/// compile bursts from exhausting physical RAM and disk-thrashing a System
/// Managed pagefile while virtual commit still looks healthy (#239).
pub(crate) fn avail_memory_headroom() -> Option<(u64, u64)> {
    memory_status().map(|m| (m.ull_avail_page_file, m.ull_avail_phys))
}

const CRITICAL_BYTES: u64 = 1 << 30;
const COMMIT_LOW_BYTES: u64 = 2 << 30;
const RESUME_BYTES: u64 = 3 << 30;
const THROTTLED_WORKERS: usize = 2;

struct StartupRecovery {
    initial: usize,
    slots: usize,
    ceiling: usize,
    rested: bool,
    generation: u64,
    warm: usize,
    warm_admitted: usize,
    // First and most recent qualifying samples for the next slot.
    healthy: Option<(Instant, Instant)>,
}

impl StartupRecovery {
    const INTERVAL: Duration = Duration::from_secs(2);
    // Reserves recheck every 100 ms. Don't count a queue lull or a long
    // stall between two good samples as sustained headroom.
    const MAX_GAP: Duration = Duration::from_millis(500);

    fn new(initial: usize, ceiling: usize) -> Self {
        Self {
            initial, slots: initial, ceiling, healthy: None, rested: false,
            generation: headroom::generation(), warm: 0, warm_admitted: 0,
        }
    }

    /// Workers below this index may work. Warm-start workers stand past
    /// `ceiling`, so they work only with the whole pool.
    fn admitted(&self) -> usize {
        if self.slots >= self.ceiling { self.ceiling + self.warm_admitted } else { self.slots }
    }

    /// `workers` warm-start workers join, in memory just found free for them.
    fn add_warm(&mut self, workers: usize) {
        self.warm = workers;
        self.warm_admitted = workers;
    }

    /// Throttling takes the warm-start workers' memory back. The pool may
    /// return at [`RESUME_BYTES`], they only with the reserve they were added
    /// for ([`warm_room`]).
    fn refit_warm(&mut self, limit: BulkLimit, headroom: Option<u64>) {
        if limit != BulkLimit::Full || self.slots < self.ceiling {
            self.warm_admitted = 0;
        } else if self.warm_admitted < self.warm
            && let Some(bytes) = headroom
        {
            self.warm_admitted = self.warm_admitted.max(warm_room(self.ceiling, bytes).min(self.warm));
        }
    }

    #[cfg(test)]
    fn observe(&mut self, headroom: Option<u64>, now: Instant) {
        self.observe_sample(headroom, Some(self.generation), now);
    }

    fn observe_sample(&mut self, headroom: Option<u64>, generation: Option<u64>, now: Instant) {
        let Some(bytes) = headroom else {
            self.healthy = None;
            return;
        };
        // The first known sample of a new phase can lower the baseline.
        // A later trim may only raise it: active jobs consume their reserve.
        let generation = generation.unwrap_or(self.generation);
        let trimmed = std::mem::replace(&mut self.generation, generation) != generation;
        if std::mem::take(&mut self.rested) {
            self.initial = fit_to_free_ram((self.ceiling, self.ceiling), Some(bytes)).0;
            self.slots = self.initial;
            self.healthy = None;
            return;
        }
        // Drop speculative additions in the pressure band. BulkLimit
        // still cuts the fitted pool to two or one immediately.
        if bytes < RESUME_BYTES {
            self.slots = self.initial;
            self.healthy = None;
            return;
        }
        if trimmed {
            self.slots = self.slots.max(fit_to_free_ram((self.ceiling, self.ceiling), Some(bytes)).0);
            self.healthy = None;
            return;
        }
        if self.slots >= self.ceiling || bytes < (self.slots + 1) as u64 * PHYS_PER_WORKER {
            self.healthy = None;
            return;
        }
        let since = match self.healthy {
            Some((since, last)) if now.duration_since(last) <= Self::MAX_GAP => since,
            _ => now,
        };
        self.healthy = Some((since, now));
        if now.duration_since(since) >= Self::INTERVAL {
            self.slots += 1;
            self.healthy = None;
            tracing::info!(
                workers = self.slots, ceiling = self.ceiling, headroom_mb = bytes >> 20,
                "host pipeline workers: recovered one startup slot"
            );
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pressure {
    resource: super::MemoryLimit,
    slots: usize,
}

// #244: two workers still exhausted physical memory. Limit new starts
// without suspending a job after it has already left the queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BulkLimit {
    Full,
    Low,
    Critical,
}

impl BulkLimit {
    fn update(self, headroom: Option<u64>) -> Self {
        match headroom {
            Some(n) if n < CRITICAL_BYTES || (self == Self::Critical && n < COMMIT_LOW_BYTES) => Self::Critical,
            Some(n) if n < COMMIT_LOW_BYTES || (self != Self::Full && n < RESUME_BYTES) => Self::Low,
            _ => Self::Full,
        }
    }

    fn slots(self, max_threads: usize) -> usize {
        let max = max_threads.max(1);
        match self {
            Self::Full => max,
            Self::Low => max.min(THROTTLED_WORKERS),
            Self::Critical => 1,
        }
    }
}

/// The offline pool polls before each admission. Use the same entry thresholds
/// as the live queue, without carrying hysteresis between independent runs.
pub(crate) fn effective_compile_slots(max_threads: usize, headroom: Option<u64>) -> usize {
    BulkLimit::Full.update(headroom).slots(max_threads)
}

/// Whether bulk startup/loading pipeline compilation is active (menu hold or
/// render-phase wait, before gameplay). During bulk builds workers run at
/// normal priority so Alt-Tabbing to another app (like a browser) does not
/// starve or EcoQoS-throttle compilation; during gameplay they drop back to
/// below-normal so stray compiles never preempt title render/audio threads.
/// The blob writers follow it too (`super::blobs`).
pub(super) fn bulk_building() -> bool {
    HOLD.load(Ordering::Relaxed) || AT_PHASES.load(Ordering::Relaxed)
}

/// Keeps a pipeline worker (or a blob writer, `super::blobs`) at
/// `THREAD_PRIORITY_NORMAL` during bulk startup /
/// loading builds (`bulk == true`) and `THREAD_PRIORITY_BELOW_NORMAL` during
/// gameplay (`bulk == false`), avoiding redundant syscalls in steady state.
pub(super) fn sync_worker_priority(bulk: bool, current_bulk: &mut Option<bool>) {
    if *current_bulk == Some(bulk) {
        return;
    }
    // SAFETY: a plain call on our own thread.
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
            THREAD_PRIORITY_NORMAL,
        };
        let prio = if bulk { THREAD_PRIORITY_NORMAL } else { THREAD_PRIORITY_BELOW_NORMAL };
        // Retry a rejected transition on the next job.
        *current_bulk = SetThreadPriority(GetCurrentThread(), prio).is_ok().then_some(bulk);
    }
    crate::host::background_thread(!bulk);
}

pub(super) fn sync_writer_priority(bulk: bool, current_bulk: &mut Option<bool>) {
    if *current_bulk == Some(bulk) {
        return;
    }
    sync_worker_priority(bulk, current_bulk);
    if bulk {
        crate::host::disable_thread_power_throttling();
    } else {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadInformation, THREAD_POWER_THROTTLING_CURRENT_VERSION,
            THREAD_POWER_THROTTLING_STATE, ThreadPowerThrottling,
        };
        // Restore automatic policy only for background writers. Compilers
        // can receive priority donations at any time, so stay opted out.
        let state = THREAD_POWER_THROTTLING_STATE {
            Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: 0,
            StateMask: 0,
        };
        // SAFETY: the structure lives through the synchronous call.
        unsafe {
            let _ = SetThreadInformation(
                GetCurrentThread(), ThreadPowerThrottling, (&raw const state).cast(), size_of_val(&state) as u32,
            );
        }
    }
}

/// Opt-in driver shader compiler thread throttling (`LARP_THROTTLE_NV_COMPILER=1`).
/// Disabled by default: lowering `"D3D Background Thread 0..N"` below `NORMAL`
/// causes multi-second priority-inversion stalls whenever `larp-list-*` waits
/// synchronously inside `CreateGraphicsPipelineState`.
fn sync_driver_compiler_priority(bulk: bool) {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    if !*ENABLED.get_or_init(|| {
        std::env::var("LARP_THROTTLE_NV_COMPILER")
            .is_ok_and(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("on"))
    }) {
        return;
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        use std::collections::HashMap;
        use std::ffi::c_void;
        use std::sync::atomic::AtomicU64;
        use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleA;
        use windows_sys::Win32::System::ProcessStatus::{K32GetModuleInformation, MODULEINFO};
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, OpenThread, SetThreadPriority,
            THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_NORMAL,
            THREAD_QUERY_LIMITED_INFORMATION, THREAD_SET_LIMITED_INFORMATION,
        };

        #[link(name = "ntdll", kind = "raw-dylib")]
        unsafe extern "system" {
            fn NtQueryInformationThread(
                thread: *mut c_void,
                class: u32,
                info: *mut c_void,
                len: u32,
                ret_len: *mut u32,
            ) -> i32;
        }

        #[link(name = "kernelbase", kind = "raw-dylib")]
        unsafe extern "system" {
            fn GetThreadDescription(thread: *mut c_void, description: *mut *mut u16) -> i32;
        }

        // Throttle periodic sweeps to at most once every 5s when the state didn't change.
        static LAST_STATE: AtomicU8 = AtomicU8::new(u8::MAX);
        static LAST_SWEEP_MS: AtomicU64 = AtomicU64::new(0);
        static LAST_CHANGED: AtomicUsize = AtomicUsize::new(0);
        static START: OnceLock<Instant> = OnceLock::new();
        let now_ms = START.get_or_init(Instant::now).elapsed().as_millis() as u64;
        let want_state = u8::from(bulk);
        let prev_state = LAST_STATE.load(Ordering::Relaxed);
        let prev_ms = LAST_SWEEP_MS.load(Ordering::Relaxed);
        if prev_state == want_state && now_ms.saturating_sub(prev_ms) < 5_000 {
            return;
        }
        LAST_SWEEP_MS.store(now_ms, Ordering::Relaxed);
        LAST_STATE.store(want_state, Ordering::Relaxed);

        let module_range = |name: &std::ffi::CStr| -> Option<(usize, usize)> {
            // SAFETY: querying module bounds in our own process.
            unsafe {
                let h = GetModuleHandleA(name.as_ptr().cast());
                if h.is_null() {
                    return None;
                }
                let mut mi: MODULEINFO = std::mem::zeroed();
                if K32GetModuleInformation(
                    GetCurrentProcess(),
                    h,
                    &mut mi,
                    size_of::<MODULEINFO>() as u32,
                ) == 0
                {
                    return None;
                }
                let base = mi.lpBaseOfDll as usize;
                Some((base, base.saturating_add(mi.SizeOfImage as usize)))
            }
        };

        let nvcomp = module_range(c"nvgpucomp64.dll");
        let nvwgf = module_range(c"nvwgf2umx.dll");

        let tids = process_thread_ids();

        // UTF-16 prefix for "D3D Background Thread" (D3D12Core.dll background shader compiler pool).
        const D3D_BG_PREFIX: &[u16] = &[
            b'D' as u16, b'3' as u16, b'D' as u16, b' ' as u16,
            b'B' as u16, b'a' as u16, b'c' as u16, b'k' as u16,
            b'g' as u16, b'r' as u16, b'o' as u16, b'u' as u16,
            b'n' as u16, b'd' as u16, b' ' as u16, b'T' as u16,
            b'h' as u16, b'r' as u16, b'e' as u16, b'a' as u16,
            b'd' as u16,
        ];

        // Inspect thread descriptions ("D3D Background Thread *") and Win32 start addresses.
        const THREAD_QUERY_SET_WIN32_START_ADDRESS: u32 = 9;
        let mut direct_targets: Vec<u32> = Vec::new();
        let mut d3d_bg_count = 0usize;
        let mut nvwgf_by_start: HashMap<usize, Vec<u32>> = HashMap::new();
        for tid in tids {
            // SAFETY: querying description and start address of a thread in our own process.
            let h = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, tid) };
            if h.is_null() {
                continue;
            }
            let mut desc_ptr: *mut u16 = std::ptr::null_mut();
            let mut matched_desc = false;
            if unsafe { GetThreadDescription(h, &mut desc_ptr) } >= 0 && !desc_ptr.is_null() {
                // SAFETY: GetThreadDescription returns a NUL-terminated UTF-16 string.
                unsafe {
                    let mut len = 0usize;
                    while len < D3D_BG_PREFIX.len() && *desc_ptr.add(len) != 0 {
                        len += 1;
                    }
                    if len == D3D_BG_PREFIX.len()
                        && std::slice::from_raw_parts(desc_ptr, len) == D3D_BG_PREFIX
                    {
                        matched_desc = true;
                    }
                    LocalFree(desc_ptr.cast());
                }
            }
            if matched_desc {
                unsafe { CloseHandle(h) };
                direct_targets.push(tid);
                d3d_bg_count += 1;
                continue;
            }
            let mut start_addr = 0usize;
            let st = unsafe {
                NtQueryInformationThread(
                    h,
                    THREAD_QUERY_SET_WIN32_START_ADDRESS,
                    (&raw mut start_addr).cast(),
                    size_of::<usize>() as u32,
                    std::ptr::null_mut(),
                )
            };
            unsafe { CloseHandle(h) };
            if st < 0 || start_addr == 0 {
                continue;
            }
            if nvcomp.is_some_and(|(lo, hi)| start_addr >= lo && start_addr < hi) {
                direct_targets.push(tid);
            } else if nvwgf.is_some_and(|(lo, hi)| start_addr >= lo && start_addr < hi) {
                nvwgf_by_start.entry(start_addr).or_default().push(tid);
            }
        }
        for (_addr, group) in nvwgf_by_start {
            if group.len() >= 3 {
                direct_targets.extend(group);
            }
        }
        if direct_targets.is_empty() {
            return;
        }
        static IN_WORLD_PRIO: OnceLock<i32> = OnceLock::new();
        let in_world_prio = *IN_WORLD_PRIO.get_or_init(|| {
            std::env::var("LARP_NV_COMPILER_PRIO")
                .ok()
                .and_then(|s| s.trim().parse::<i32>().ok())
                .map(|p| p.clamp(-15, 0))
                .unwrap_or(THREAD_PRIORITY_BELOW_NORMAL)
        });
        let target_prio = if bulk { THREAD_PRIORITY_NORMAL } else { in_world_prio };
        let mut changed = 0usize;
        for tid in direct_targets {
            let h = unsafe { OpenThread(THREAD_SET_LIMITED_INFORMATION, 0, tid) };
            if !h.is_null() {
                if unsafe { SetThreadPriority(h, target_prio) } != 0 {
                    changed += 1;
                }
                unsafe { CloseHandle(h) };
            }
        }
        let prev_changed = LAST_CHANGED.swap(changed, Ordering::Relaxed);
        if changed > 0 && (prev_state != want_state || prev_changed != changed) {
            tracing::info!(
                threads = changed,
                d3d_bg = d3d_bg_count,
                bulk,
                priority = target_prio,
                "D3D12/NVIDIA driver shader compiler pool priority adjusted"
            );
        }
    }
}

/// Starts the workers ([`worker_count`]) on first use.
fn workers() -> bool {
    static RUNNING: OnceLock<bool> = OnceLock::new();
    *RUNNING.get_or_init(|| {
        let mut started = 0;
        // A cold, lazy run can queue its first pipeline before translation
        // or manifest loading has probed the adapter.
        let host = crate::host::host();
        crate::drivercache::start();
        // The root signatures of earlier runs, made again in their order
        // before any worker makes a pipeline (`super::roots`): the driver's
        // shader cache finds those pipelines only by them.
        if let Some(host) = host {
            super::roots::replay(&host.device);
        }
        let (plan, ceiling, automatic) = worker_count();
        // A warm start can add workers up to `ceiling`. Each needs a slot.
        PIPELINE_WORKER_SLOTS.get_or_init(|| {
            (0..plan.spawn.max(ceiling.unwrap_or(0))).map(|_| WorkerSlot::new()).collect()
        });
        let prebind = prebind::enabled();
        for _ in 0..plan.spawn {
            // Failed spawns must not leave a hole at worker zero, the only
            // worker guaranteed to drain under critical memory pressure.
            if spawn_worker(started, plan, prebind).is_some() {
                started += 1;
            }
        }
        // start() cannot enqueue until this OnceLock returns. Use the
        // actual contiguous pool size in case some spawns failed.
        if automatic && started > 0 {
            let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            queue.automatic = Some(started.min(plan.initial));
            queue.finish_spawning(plan.initial, started);
            if queue.recovery.is_none() {
                queue.begin_phase();
            }
        }
        let pool = Pool { plan, ceiling, started, prebind };
        let warm = WARM_START.lock().unwrap_or_else(|e| e.into_inner()).pool_started(pool);
        if let Some(pool) = warm {
            add_warm_start_workers(pool);
        }
        started != 0
    })
}

/// Start worker i in an already allocated slot. Indices from plan.spawn
/// onward are temporary warm workers, checked again at each queue poll.
fn spawn_worker(i: usize, plan: WorkerPlan, prebind_on_worker: bool) -> Option<std::thread::JoinHandle<()>> {
    WORKERS.fetch_add(1, Ordering::Relaxed);
    let spawned = super::worker_builder()
        .name(format!("larp-pipelines-{i}"))
        .spawn(move || {
            // ThreadPowerThrottling is independent of SetThreadPriority.
            // Keep the opt-out through donation and return to below-normal.
            crate::host::disable_thread_power_throttling();
            // Its blobs wait for room in the writers' queue; a
            // title thread's do not (`super::blobs::queue`).
            super::blobs::waits_for_room();
            let _registration = PIPELINE_WORKER_SLOTS.get().unwrap()[i].register_current_thread();
            let mut current_bulk = None;
            sync_worker_priority(bulk_building(), &mut current_bulk);
            // One worker, never worker zero (the one that always
            // drains), loads released pipelines while idle in play.
            let mut hydration = (i == 1).then(hydrate::Pass::new).flatten();
            let mut hydration_bytes = 384 << 20;
            loop {
                if leaves(i, plan.steady, startup_active()) {
                    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).done(i);
                    WORKERS.fetch_sub(1, Ordering::Relaxed);
                    return;
                }
                let bulk = bulk_building();
                sync_worker_priority(bulk, &mut current_bulk);
                if !bulk {
                    sync_driver_compiler_priority(false);
                }
                let asked = Instant::now();
                let job = match next(i, &plan, &mut current_bulk, hydration.as_mut()) {
                    None => {
                        WORKERS.fetch_sub(1, Ordering::Relaxed);
                        return;
                    }
                    Some(Job::Hydrate(p)) => {
                        if let Some(pass) = hydration.as_mut() {
                            super::blobs::cached_only(&mut hydration_bytes, hydrate::idle, || pass.make(&p));
                            if hydration_bytes == 0 {
                                hydration = None;
                            }
                        }
                        continue;
                    }
                    Some(Job::Again(mut job)) => {
                        job.prepare();
                        BUSY.fetch_add(1, Ordering::Relaxed);
                        job.p.make_caught();
                        BUSY.fetch_sub(1, Ordering::Relaxed);
                        again::made();
                        continue;
                    }
                    Some(Job::Deferred(mut job)) => {
                        job.prepare();
                        BUSY.fetch_add(1, Ordering::Relaxed);
                        job.p.make_caught();
                        BUSY.fetch_sub(1, Ordering::Relaxed);
                        drop(job);
                        super::maybe_shed_dxil();
                        continue;
                    }
                    Some(Job::Make(job)) => job,
                };
                let mut job = job;
                job.prepare();
                worker_makes(&job.p, asked, |p| p.make(prebind_on_worker));
                if prebind_on_worker {
                    cold_prebound(&job.p);
                }
                // End any priority donation before periodic cache maintenance.
                drop(job);
                // Check for memory pressure on workers every 128
                // translations or 30 s, never on a draw thread.
                super::maybe_shed_dxil();
            }
        });
    spawned
        .inspect_err(|e| {
            WORKERS.fetch_sub(1, Ordering::Relaxed);
            tracing::warn!(error = %e, "host pipeline workers: one not started");
        })
        .ok()
}

/// A once-set slot that can be emptied again (Wave 6H): what
/// `OnceLock<T>` was for [`Pending::made`], with [`Slot::take_if`] beside
/// it. Reads are one acquire load, with no lock and no shared write: every
/// draw reads it.
///
/// A taken value is not freed with the slot's borrows outstanding: its box
/// is handed back to the caller, which keeps it ([`evict`]: in [`LIMBO`] for
/// [`LIMBO_US`] and [`LIMBO_FRAMES`] frames, then behind the submissions in
/// flight) far longer than any draw holds what [`Slot::get`] lent it (one
/// list's recording).
pub(crate) struct Slot<T> {
    ptr: AtomicPtr<T>,
    owns: std::marker::PhantomData<Box<T>>,
}

impl<T> Slot<T> {
    pub(crate) const fn new() -> Self {
        Self { ptr: AtomicPtr::new(std::ptr::null_mut()), owns: std::marker::PhantomData }
    }

    /// The value, if set.
    pub(crate) fn get(&self) -> Option<&T> {
        // SAFETY: a published box is freed only by `Drop` (`&mut self`, no
        // borrow left) or by the owner of a box `take_if` handed out, after
        // its grace (type comment).
        unsafe { self.ptr.load(Ordering::Acquire).as_ref() }
    }

    /// Sets the value unless one is set (`OnceLock::set`): `Err(value)` then.
    pub(crate) fn set(&self, value: T) -> Result<(), T> {
        let boxed = Box::into_raw(Box::new(value));
        match self.ptr.compare_exchange(std::ptr::null_mut(), boxed, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => Ok(()),
            // SAFETY: never published, still ours alone.
            Err(_) => Err(*unsafe { Box::from_raw(boxed) }),
        }
    }

    /// Empties the slot if its value is set and `take` says so: the value's
    /// box, which the caller must keep past every borrow [`Slot::get`] lent
    /// (type comment).
    pub(crate) fn take_if(&self, take: impl FnOnce(&T) -> bool) -> Option<Box<T>> {
        let ptr = self.ptr.load(Ordering::Acquire);
        // SAFETY: as in `get`.
        let value = unsafe { ptr.as_ref() }?;
        if !take(value) {
            return None;
        }
        self.ptr
            .compare_exchange(ptr, std::ptr::null_mut(), Ordering::AcqRel, Ordering::Acquire)
            .ok()
            // SAFETY: unpublished by the exchange; the box is the caller's now.
            .map(|ptr| unsafe { Box::from_raw(ptr) })
    }
}

impl<T> Drop for Slot<T> {
    fn drop(&mut self) {
        let ptr = *self.ptr.get_mut();
        if !ptr.is_null() {
            // SAFETY: published by `set` and never taken.
            drop(unsafe { Box::from_raw(ptr) });
        }
    }
}

/// [`Pending::shadow`]'s states.
const UNKNOWN: u8 = 0;
const NO: u8 = 1;
const YES: u8 = 2;

/// [`Pending::cold`]'s states: not bound since it was made, in the cold book,
/// or never to be let go ([`cold_pinned`], or no blob to make it from).
const COLD_UNTRACKED: u8 = 0;
const COLD_TRACKED: u8 = 1;
const COLD_PINNED: u8 = 2;

/// A bind more recent than the last one noted by this much is noted
/// ([`cold_touch`]): one store a second at most for each drawn pipeline.
const TOUCH_EVERY_US: u64 = 1_000_000;

/// The coarse clock's frame and time ([`coarse_us`]).
static CLOCK_FRAME: AtomicU64 = AtomicU64::new(u64::MAX);
static CLOCK_US: AtomicU64 = AtomicU64::new(0);

/// `crate::host::now_us` as of the current title frame's first draw that
/// asked: one clock read a frame, for all the draws' binds ([`cold_touch`]).
fn coarse_us() -> u64 {
    let frame = crate::frame::current();
    if CLOCK_FRAME.load(Ordering::Relaxed) != frame && CLOCK_FRAME.swap(frame, Ordering::Relaxed) != frame {
        CLOCK_US.fetch_max(crate::host::now_us(), Ordering::Relaxed);
    }
    CLOCK_US.load(Ordering::Relaxed)
}

/// A draw bound `p`, made: its last bind for the cold book, a load and a
/// compare on most binds ([`TOUCH_EVERY_US`]); its first bind puts it in
/// the book ([`cold_register`]). Whether it is never let go.
#[inline]
fn cold_touch(p: &Arc<Pending>) -> bool {
    match p.cold.load(Ordering::Relaxed) {
        COLD_TRACKED => {
            let now = coarse_us();
            if now.saturating_sub(p.last_us.load(Ordering::Relaxed)) >= TOUCH_EVERY_US {
                p.last_us.store(now, Ordering::Relaxed);
            }
            false
        }
        COLD_UNTRACKED => cold_register(p, false),
        _ => true,
    }
}

/// Whether the cold book never lets `p` go: compute and lasting pipelines
/// (slow to make again, and what a dispatch writes is read later) and the
/// culling chain.
fn cold_pinned(p: &Pending) -> bool {
    p.computes() || p.lasting() || p.culls()
}

/// The cold book (Wave 5L `super::created::cold::Cold`, wired by Wave 6H):
/// every made graphics pipeline that was bound, by key, and the same
/// pipelines in a list to read their last binds from before a sweep. One
/// never bound is not in it: it has nothing on the card.
#[derive(Default)]
struct ColdBook {
    cold: super::created::cold::Cold<Arc<Pending>>,
    tracked: Vec<Arc<Pending>>,
}

static COLD: Mutex<Option<ColdBook>> = Mutex::new(None);

/// Puts `p` (made, bound now) in the cold book, or marks it as never to be
/// let go ([`cold_pinned`], or `LARP_COLD_PSO_EVICT` off): whether it is.
/// Starts the sweeper ([`cold_sweeper`]) with the first. A title thread never
/// waits for a sweep: busy, a later bind puts it in the book; `wait`: for the
/// book's lock (a worker, with no later bind to do it).
fn cold_register(p: &Arc<Pending>, wait: bool) -> bool {
    let pinned = !super::created::cold::enabled() || cold_pinned(p);
    let to = if pinned { COLD_PINNED } else { COLD_TRACKED };
    if p.cold.compare_exchange(COLD_UNTRACKED, to, Ordering::Relaxed, Ordering::Relaxed).is_err() {
        return false;
    }
    if pinned {
        return true;
    }
    let now = crate::host::now_us();
    p.last_us.store(now, Ordering::Relaxed);
    {
        let mut book = if wait {
            COLD.lock().unwrap_or_else(|e| e.into_inner())
        } else {
            match COLD.try_lock() {
                Ok(book) => book,
                Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => {
                    p.cold.store(COLD_UNTRACKED, Ordering::Relaxed);
                    return false;
                }
            }
        };
        let book = book.get_or_insert_default();
        book.cold.made(&p.key, p.clone(), now);
        book.tracked.push(p.clone());
    }
    cold_sweeper();
    false
}

/// A worker made `p`: bound ahead of its draws (`prebind`), it has its code
/// on the card as a drawn one has, and stands in the book like one.
fn cold_prebound(p: &Arc<Pending>) {
    if p.last_us.load(Ordering::Relaxed) != 0 && p.cold.load(Ordering::Relaxed) == COLD_UNTRACKED {
        cold_register(p, true);
    }
}

/// Pipelines let go as cold ([`evict`]), and those made again since.
static EVICTED: AtomicU64 = AtomicU64::new(0);

/// Host pipelines held now: kept for draws, preloaded, compute, hydrated,
/// less those let go as cold. (`super::host_counts` counts every one made
/// or loaded since the start, those released at once and let go among them.)
pub(crate) fn live_count() -> u64 {
    let kept = KEPT_FOR_DRAWS.load(Ordering::Relaxed)
        + KEPT_PRELOADED.load(Ordering::Relaxed)
        + KEPT_COMPUTE.load(Ordering::Relaxed)
        + hydrate::HYDRATED.load(Ordering::Relaxed);
    kept.saturating_sub(EVICTED.load(Ordering::Relaxed))
}

/// How long and how many title frames a let-go host pipeline stays in
/// [`LIMBO`] before it waits for the submissions in flight as well: far past
/// any list's recording that may have bound it just before it was let go. A
/// draw borrows the host pipeline from its slot ([`Slot::get`]) for the
/// recording, before any submission names it, so the submissions alone would
/// not cover it.
const LIMBO_US: u64 = 30_000_000;
const LIMBO_FRAMES: u64 = 8;
/// The most [`release_limbo`] destroys at a time.
const RELEASE_MOST: usize = 64;

/// A let-go host pipeline (its box, lent out by [`Slot::get`] until now).
struct Limbo {
    /// When it was let go, by the clock and in title frames.
    at_us: u64,
    at_frame: u64,
    /// The last submission sent when that was long enough ago.
    sent: Option<u64>,
    held: Box<Option<HostPipeline>>,
    /// What makes it again once it is gone.
    p: Arc<Pending>,
}
// SAFETY: D3D12 objects are free-threaded (as `Pending`).
unsafe impl Send for Limbo {}

static LIMBO: Mutex<VecDeque<Limbo>> = Mutex::new(VecDeque::new());

/// Lets `chosen` go (a sweep chose them, not drawn for `after_us`), under
/// one hold of the queue's lock for all: empties each one's slot if it is
/// made and still cold, and stands it as not queued, as a released
/// pipeline, until it is made again: by a worker once the host pipeline,
/// which goes to [`LIMBO`], is gone ([`again`]), or by a draw before that
/// ([`Pending::evicted`]). How many were let go. Every one leaves the book:
/// its next bind puts it back.
fn evict(chosen: &[Arc<Pending>], now_us: u64, after_us: u64) -> usize {
    let at_frame = crate::frame::current();
    let mut taken = Vec::with_capacity(chosen.len());
    {
        let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        for p in chosen {
            if let Some(held) = evict_slot(&p.made, &p.queue_state, p.last_us.load(Ordering::Relaxed), now_us, after_us) {
                p.evicted.store(true, Ordering::Relaxed);
                if p.asked.load(Ordering::Relaxed) == u64::MAX {
                    // Bound ahead of its draws and never drawn: the title's
                    // creation does not queue it.
                    p.warmed.store(true, Ordering::Relaxed);
                }
                taken.push(Limbo { at_us: now_us, at_frame, sent: None, held, p: p.clone() });
            }
            p.cold.store(COLD_UNTRACKED, Ordering::Relaxed);
        }
    }
    let let_go = taken.len();
    if let_go != 0 {
        LIMBO.lock().unwrap_or_else(|e| e.into_inner()).extend(taken);
        EVICTED.fetch_add(let_go as u64, Ordering::Relaxed);
    }
    let_go
}

/// [`evict`]'s slot work, under the queue's lock: takes a made value (not
/// a refusal) out of `slot` if the pipeline is retained (`MAKING`: not
/// queued, asked for or being made again) and was not bound for more than
/// `after_us` since `last_us` (a bind after the sweep chose it keeps it);
/// stands it as not queued then.
fn evict_slot<T>(
    slot: &Slot<Option<T>>, state: &AtomicU8, last_us: u64, now_us: u64, after_us: u64,
) -> Option<Box<Option<T>>> {
    if state.load(Ordering::Relaxed) != MAKING || now_us.saturating_sub(last_us) <= after_us {
        return None;
    }
    let taken = slot.take_if(Option::is_some)?;
    state.store(NOT_QUEUED, Ordering::Relaxed);
    Some(taken)
}

/// Destroys what has waited in [`LIMBO`] long enough and for the submissions
/// in flight then (`started` and `finished`: `crate::host`'s), here and not on
/// the thread that lands submissions; then they may be made again ([`again`]).
/// How many.
fn release_limbo(now_us: u64, frame: u64, started: u64, finished: u64) -> usize {
    let mut done = Vec::new();
    {
        let mut limbo = LIMBO.lock().unwrap_or_else(|e| e.into_inner());
        for l in limbo.iter_mut().filter(|l| l.sent.is_none()) {
            if now_us.saturating_sub(l.at_us) < LIMBO_US || frame < l.at_frame.saturating_add(LIMBO_FRAMES) {
                break;
            }
            l.sent = Some(started);
        }
        while done.len() < RELEASE_MOST && limbo.front().is_some_and(|l| l.sent.is_some_and(|sent| sent <= finished)) {
            done.extend(limbo.pop_front());
        }
    }
    let gone: Vec<Arc<Pending>> = done
        .into_iter()
        .map(|Limbo { held, p, .. }| {
            drop(held);
            p
        })
        .collect();
    let released = gone.len();
    again::add(gone);
    released
}

/// Sweeps the cold book once if memory is short (`wanted`,
/// `crate::cardmem::cold_pipelines_wanted`), each pipeline chosen let go
/// ([`evict`]): not bound for `after_us`, the oldest first, at most `most`.
/// Nothing is read past an empty book; with no memory pressure (a 16 GB card
/// at pressure level 0) a sweep looks at nothing.
fn cold_sweep(now_us: u64, after_us: u64, most: usize, wanted: impl FnOnce() -> bool) -> usize {
    let empty = COLD.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_none_or(|b| b.tracked.is_empty());
    // The figures are read with the book free: title threads put their
    // first binds in it meanwhile.
    if empty || !wanted() {
        return 0;
    }
    let (mut chosen, tracking) = {
        let mut held = COLD.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ColdBook { cold, tracked }) = held.as_mut() else { return 0 };
        // Those let go (or made again and put back meanwhile) once each.
        let mut seen = HashSet::with_capacity(tracked.len());
        tracked.retain(|p| p.cold.load(Ordering::Relaxed) == COLD_TRACKED && seen.insert(Arc::as_ptr(p) as usize));
        for p in tracked.iter() {
            cold.drawn(&p.key, p.last_us.load(Ordering::Relaxed));
        }
        let mut chosen = Vec::new();
        cold.sweep(now_us, after_us, most, true, |p| chosen.push(p));
        (chosen, cold.len())
    };
    // One with no blob on disk would be compiled again: kept from now on.
    let cold = chosen.len();
    chosen.retain(|p| {
        let on_disk = p.blob_on_disk();
        if !on_disk {
            p.cold.store(COLD_PINNED, Ordering::Relaxed);
        }
        on_disk
    });
    if chosen.len() != cold {
        tracing::debug!(cold, with_a_blob = chosen.len(), "pipelines: those with no blob on disk are never let go");
    }
    let let_go = evict(&chosen, now_us, after_us);
    if let_go != 0 {
        tracing::info!(
            let_go,
            total = EVICTED.load(Ordering::Relaxed),
            tracking,
            live = live_count(),
            after_s = after_us / 1_000_000,
            "pipelines: host pipelines not drawn for minutes let go, the card's memory is short (made again in the \
             background once the driver has given them up)"
        );
    }
    let_go
}

/// The last cold sweep's time (`crate::host::now_us`; `u64::MAX`: none yet).
static SWEPT_US: AtomicU64 = AtomicU64::new(u64::MAX);

/// `super::sweep_cold_now`: destroys [`LIMBO`]'s old host pipelines
/// ([`release_limbo`]) and, unless `LARP_COLD_PSO_EVICT` is off, with memory
/// short and the last sweep's all gone and made again, sweeps the cold book
/// ([`cold_sweep`]). At most once a second, whoever calls and however often:
/// a load and a clock read otherwise. Never on a draw thread (the memory
/// figures, the book's lock, the driver's part of the let go).
pub(super) fn sweep_cold() -> usize {
    use super::created::cold;
    let now = crate::host::now_us();
    let last = SWEPT_US.load(Ordering::Relaxed);
    if (last != u64::MAX && now.saturating_sub(last) < cold::SWEEP_EVERY_US)
        || SWEPT_US.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_err()
    {
        return 0;
    }
    release_limbo(now, crate::frame::current(), crate::host::started(), crate::host::finished());
    again::wake();
    // What the last sweep won shows only once those are gone: more at a time
    // would let go far past what is needed.
    if again::left() != 0 || !LIMBO.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
        return 0;
    }
    match cold::when() {
        cold::When::Never => 0,
        cold::When::Short => {
            let after_us = cold::after_us(crate::cardmem::recovering());
            cold_sweep(now, after_us, cold::SWEEP_MOST, crate::cardmem::cold_pipelines_wanted)
        }
        cold::When::Always => cold_sweep(now, cold::after_us(true), usize::MAX, || true),
    }
}

/// Starts the cold book's sweeper once: a thread that calls
/// `super::sweep_cold_now` each second ([`sweep_cold`]).
fn cold_sweeper() {
    // The unit tests drive the book themselves, with no card to read.
    if cfg!(test) {
        return;
    }
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new().name("larp-pipelines-cold".into()).spawn(|| {
            // SAFETY: a plain call on our own thread.
            unsafe {
                use windows_sys::Win32::System::Threading::{
                    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
                };
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }
            loop {
                // Past the sweep's own least interval (`SWEEP_EVERY_US`).
                std::thread::sleep(Duration::from_millis(1050));
                super::sweep_cold_now();
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "pipelines: the cold pipeline sweeper did not start; none is let go");
        }
    });
}

/// A worker makes `p`, which it asked for at `asked` ([`next`]), and counts
/// it: also when `make` ([`Pending::make`]; a parameter for the tests)
/// panics, so that the worker goes on to the next one with nothing left
/// counted as busy or waiting ([`Pending::make_with`]).
fn worker_makes(p: &Pending, asked: Instant, make: impl FnOnce(&Pending)) {
    let began = Instant::now();
    BUSY.fetch_add(1, Ordering::Relaxed);
    p.make_with(make);
    BUSY.fetch_sub(1, Ordering::Relaxed);
    let ns = |d: Duration| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
    WORKER_NS[0].fetch_add(ns(began - asked), Ordering::Relaxed);
    WORKER_NS[1].fetch_add(ns(began.elapsed()), Ordering::Relaxed);
    finished();
}

/// The workers' time since the start, in ns: waiting for a pipeline to
/// make, and making them (of which the translations' and the host's are
/// `TRANSLATION_NS` and the blobs' counts). Read by [`say_drained`].
static WORKER_NS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The most pipelines waiting at once since the workers last ran out.
static PEAK: AtomicU64 = AtomicU64::new(0);

/// The workers ran out of work: the "host pipelines: all made" line, after
/// a batch of 10 or more.
fn say_drained() {
    use super::blobs::{LOADED, MADE};
    let peak = PEAK.swap(0, Ordering::Relaxed);
    if peak >= 10 {
        // The last finisher can be a title thread. Scanning every shader
        // here turns a short in-world burst into synchronous maintenance.
        // Gameplay already has the workers' time/count-based pressure pass.
        if !in_play_now() {
            super::shed_dxil();
        }
        tracing::debug!(
            made = MADE.load(Ordering::Relaxed),
            loaded = LOADED.load(Ordering::Relaxed),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed),
            kept_for_draws = KEPT_FOR_DRAWS.load(Ordering::Relaxed),
            kept_preloaded = KEPT_PRELOADED.load(Ordering::Relaxed),
            preload_ram_skipped = PRELOAD_RAM_SKIPPED.load(Ordering::Relaxed),
            kept_compute = KEPT_COMPUTE.load(Ordering::Relaxed),
            released_unasked = RELEASED.load(Ordering::Relaxed),
            not_made_blob_on_disk = super::blobs::PASSED_OVER.load(Ordering::Relaxed),
            manifest_skipped = super::manifest::SKIPPED.load(Ordering::Relaxed),
            lasting_waits_kept = KEPT[0].load(Ordering::Relaxed),
            lasting_waits_lost = KEPT[1].load(Ordering::Relaxed),
            lasting_wait_ms = KEPT_MS.load(Ordering::Relaxed),
            quad_variant_fallbacks = quad_wait_counts().0,
            quad_variant_wait_ms = quad_wait_counts().1,
            viking_left_out = VIKING_LEFT_OUT.load(Ordering::Relaxed),
            viking_grace_over = VIKING_GRACE_OVER.load(Ordering::Relaxed),
            viking_waited_ms = VIKING_WAITED_US.load(Ordering::Relaxed) / 1000,
            cold_let_go = EVICTED.load(Ordering::Relaxed),
            live_host_pipelines = live_count(),
            hydrated = hydrate::HYDRATED.load(Ordering::Relaxed),
            created_graphics = CREATED[0].load(Ordering::Relaxed),
            created_compute = CREATED[1].load(Ordering::Relaxed),
            short_wait_episodes = SHORT[0].load(Ordering::Relaxed),
            short_wait_episode_ms = SHORT[1].load(Ordering::Relaxed),
            watchdog_feeds = FEEDS.load(Ordering::Relaxed),
            resident_gb = format_args!("{:.1}", crate::host::private_resident() as f64 / 1e9),
            workers_waiting_s = WORKER_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
            workers_making_s = WORKER_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
            translating_s = super::TRANSLATION_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
            waiting_for_translations_s =
                super::TRANSLATION_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
            "host pipelines: all made"
        );
        super::cs_canon::report();
        super::gfx_canon::report();
        super::meshtrim::report();
        crate::uber_guard::report();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_driver_probe_is_waited_out_after_the_warm_call_returns() {
        let (entered, ready) = std::sync::mpsc::channel();
        let worker = std::thread::Builder::new().name("larp-cache-probe".into()).spawn(move || {
            entered.send(()).unwrap();
            std::thread::sleep(Duration::from_secs(1));
        }).unwrap();
        ready.recv().unwrap();
        let found = wait_for_cache_probe(Instant::now());
        let completed = worker.is_finished();
        worker.join().unwrap();
        assert!(found && completed);
    }

    #[test]
    fn the_watchdog_is_fed_through_the_startup_probe() {
        assert!(!cache_needs_watchdog(false, false));
        assert!(cache_needs_watchdog(true, false));
        assert!(cache_needs_watchdog(false, true));
    }

    #[test]
    fn bulk_phases_refit_and_warm_workers_require_their_reserve_after_pressure() {
        let mut q = Queue::new();
        q.automatic = Some(4);
        q.begin_phase();
        q.push(&Arc::new(Pending::new(Vec::new(), None)), QUEUED);
        q.recovery.as_mut().unwrap().add_warm(4);
        let working = |q: &mut Queue, ram| {
            (0..8).filter(|&w| !q.pause_for_memory(w, || Some((20 * GIB, ram)))).count()
        };
        assert_eq!(working(&mut q, 11 * GIB), 8);
        assert_eq!(working(&mut q, GIB - 1), 1);
        assert_eq!(working(&mut q, RESUME_BYTES), 4);
        assert_eq!(working(&mut q, 10 * GIB), 6);
        assert_eq!(working(&mut q, 11 * GIB), 8);
        q.end_phase(false);
        q.begin_phase();
        assert_eq!(working(&mut q, 5 * GIB / 2), THROTTLED_WORKERS);
    }

    #[test]
    fn intel_caps_automatic_workers_and_respects_explicit_counts() {
        let wide = WorkerPlan { steady: 18, initial: 20, spawn: 24 };
        let capped = WorkerPlan { steady: 16, initial: 16, spawn: 16 };
        assert_eq!(cap_compilers(wide, Some(24), None, true), (capped, Some(16)));
        assert_eq!(cap_compilers(wide, None, Some(24), true), (wide, None));
        assert_eq!(cap_compilers(wide, Some(24), None, false), (wide, Some(24)));
    }

    #[test]
    fn deferred_jobs_reserve_a_worker_and_skip_stale_claims() {
        assert!(drains_deferred(0, 8, 2, 0, true));
        assert!(!drains_deferred(1, 8, 2, 0, true));
        assert!(!drains_deferred(0, 1, 8, 0, true));
        assert!(!drains_deferred(0, 8, 2, 1, true));
        assert!(!drains_deferred(0, 8, 2, 0, false));
        assert!(!drains_deferred(2, 8, 8, 0, true));
        let mut q = Queue::new();
        let stale = Arc::new(Pending::new(Vec::new(), None));
        let fresh = Arc::new(Pending::new(Vec::new(), None));
        q.deferred.extend(std::iter::repeat_n(stale.clone(), DEFERRED_SCAN));
        q.deferred.push_back(fresh.clone());
        assert!(!q.has_jobs());
        assert_eq!(q.push(&stale, REQUESTED), Some(true));
        assert!(q.pop_deferred(0).is_none());
        assert!(Arc::ptr_eq(&q.pop_requested(0).unwrap(), &stale));
        assert!(Arc::ptr_eq(&q.pop_deferred(0).unwrap(), &fresh));
        assert_eq!(fresh.queue_state.load(Ordering::Relaxed), MAKING);
    }

    #[test]
    fn world_wait_is_bounded_and_marks_slow() {
        let p = Arc::new(Pending::new(vec![test_shader("pixel", "0123456789abcdef")], None));
        assert_eq!(worker_wait_limit(&p, false), Some(Duration::from_secs(4)));
        let bound = Duration::from_millis(50);
        let started = Instant::now();
        wait_for_worker(&p, 42, started, Some(bound));
        assert!(started.elapsed() >= bound);
        assert!(p.slow.load(Ordering::Relaxed));
        assert!(p.made.get().is_none());
        // A second request must leave the slow job for a worker, even if
        // it could otherwise be claimed for synchronous compilation.
        p.queue_state.store(REQUESTED, Ordering::Relaxed);
        wait_until_ready(&p, 43);
        assert_eq!(p.queue_state.load(Ordering::Relaxed), REQUESTED);
        assert!(p.made.get().is_none());

        let compute = Pending::new(vec![test_shader("compute", "0123456789abcdef")], None);
        assert_eq!(worker_wait_limit(&compute, false), Some(lasting_wait().max(Duration::from_secs(10))));
        wait_for_worker(&compute, 44, Instant::now(), Some(Duration::ZERO));
        assert!(compute.slow.load(Ordering::Relaxed));
    }

    #[test]
    fn cull_wait_is_unbounded_in_world() {
        for stage in ["pixel", "compute"] {
            let mut shader = test_shader(stage, "0123456789abcdef");
            Arc::get_mut(&mut shader).unwrap().cull = true;
            let p = Pending::new(vec![shader], None);
            assert_eq!(worker_wait_limit(&p, false), None);
        }
    }

    #[test]
    fn a_start_gives_up_only_when_nothing_moves() {
        let limit = Some(Duration::from_secs(3));
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut p = Patience::new(5, start);
        assert!(!p.over(5, false, at(1), limit));
        assert!(!p.over(5, false, at(2), limit));
        assert!(!p.over(6, false, at(3), limit)); // one finished
        assert!(!p.over(6, false, at(900), limit)); // the PC slept
        assert!(!p.over(6, true, at(901), limit)); // still reading the list
        assert!(!p.over(6, false, at(902), limit));
        assert!(!p.over(6, false, at(903), limit));
        assert!(!p.over(6, false, at(904), None)); // switched off
        assert!(p.over(6, false, at(905), limit));
    }

    #[test]
    fn startup_wait_is_unbounded() {
        let p = Pending::new(Vec::new(), None);
        let phases = PhasePreloads::default();
        phases.during(|| {
            let limit = worker_wait_limit(&p, phases.enabled(false));
            assert_eq!(limit, None);
            // The waiter must stay until publication, even after a spurious wake.
            std::thread::scope(|scope| {
                let waiter = scope.spawn(|| {
                    let now = Instant::now();
                    let started = now.checked_sub(Duration::from_secs(11)).unwrap_or(now);
                    wait_for_worker(&p, 7, started, limit);
                });
                std::thread::sleep(Duration::from_millis(50));
                notify_done();
                std::thread::sleep(Duration::from_millis(50));
                let returned_early = waiter.is_finished();
                assert!(p.made.set(None).is_ok());
                notify_done();
                waiter.join().unwrap();
                assert!(!returned_early);
                assert!(!p.slow.load(Ordering::Relaxed));
            });
        });
    }

    #[test]
    fn long_compile_requires_one_continuous_job() {
        let starts = CompileStarts::default();
        let t = Instant::now();
        let first = starts.begin(t);
        let second = starts.begin(t + Duration::from_millis(600));
        drop(first);
        assert!(!starts.has_long_compile(t + Duration::from_millis(1200)));
        let third = starts.begin(t + Duration::from_millis(1300));
        assert!(starts.has_long_compile(t + Duration::from_millis(1600)));
        drop(second);
        assert!(!starts.has_long_compile(t + Duration::from_millis(1600)));
        drop(third);
        assert!(!starts.has_long_compile(t + Duration::from_secs(5)));
    }

    #[test]
    fn warning_schedule() {
        let mut next = FIRST_WARNING;
        let warnings: Vec<_> = (0..=41).filter(|&s| warning_due(Duration::from_secs(s), &mut next)).collect();
        assert_eq!(warnings, [5, 10, 20, 40]);
    }

    #[cfg(feature = "diagnostics")]
    #[test]
    fn drop_evidence_distinguishes_preload_admission_from_tier_and_prior_warming() {
        let p = Pending::new(Vec::new(), None);
        p.mark_preload_drawn();
        assert_eq!(p.first_request_frame(), None);
        assert_eq!(p.evidence.request_age_ms(), None);
        assert_eq!(p.evidence.make_kind(), "unknown");
        p.evidence.record_make(false, false, true, false);
        assert_eq!(p.evidence.make_kind(), "warming");
        p.evidence.record_make(false, true, false, false);
        assert_eq!(p.evidence.make_kind(), "preload");
        p.warmed.store(true, Ordering::Relaxed);
        p.asked.store(0, Ordering::Relaxed);
        assert_eq!(p.first_request_frame(), Some(0));
        p.evidence.record_make(false, false, false, true);
        assert_eq!(p.evidence.make_kind(), "requested");
        p.evidence.record_make(false, true, false, true);
        assert_eq!(p.evidence.make_kind(), "requested");
    }

    #[cfg(feature = "diagnostics")]
    #[test]
    fn late_drop_and_panicked_make_do_not_strand_diagnostic_records() {
        let late = Pending::new(Vec::new(), None);
        assert!(late.made.set(None).is_ok());
        late.report_drops();
        note_dropped(&late);
        assert!(late.dropped.lock().unwrap().is_none());

        let pending = Pending::new(Vec::new(), None);
        note_dropped(&pending);
        assert!(pending.dropped.lock().unwrap().is_some());
        pending.make_with(|_| panic!("test interrupted publication"));
        assert!(pending.dropped.lock().unwrap().is_none());
    }

    #[test]
    fn amd_pipeline_exceptions_are_narrow_and_overridable() {
        assert_eq!(worker_limits(32, Some(128), None, true), (8, 8));
        assert_eq!(worker_limits(32, Some(128), None, false), (24, 24));
        assert_eq!(worker_limits(32, Some(16), None, true), (4, 4));
        assert_eq!(worker_limits(32, Some(128), Some(12), true), (12, 12));
    }

    #[test]
    fn glass_prepass_defaults_to_known_rdna3_devices() {
        for id in [0x744C, 0x747E, 0x73F0, 0x7480, 0x7483, 0x7499, 0x749F] {
            assert!(glass_safe_device(id), "{id:#06x}");
        }
        // Navi 21–24 were previously enabled. The compiler can hang during preparation.
        for id in [0x73A5, 0x73AF, 0x73BF, 0x73DF, 0x73EF, 0x73FF, 0x7424, 0x743F] {
            let policy = GlassPolicy::default();
            policy.device.store(id, Ordering::Relaxed);
            assert!(
                policy.skip("cad3ecfdcdcf2a7d", true, || Err(std::env::VarError::NotPresent)),
                "{id:#06x}"
            );
        }
        // Unset, APU, RDNA 1, USB, Instinct, unknown, RX 9070 and RX 9060.
        for id in [0, 0x164E, 0x731F, 0x73A4, 0x7408, 0x74A1, 0x74FF, 0x7550, 0x7590] {
            assert!(!glass_safe_device(id), "{id:#06x}");
        }
    }

    #[test]
    fn glass_prepass_overrides_only_affect_the_amd_glass_shader() {
        let glass = "CAD3ECFDCDCF2A7D";
        for (device, default_skip) in [(0x73df, true), (0x73f0, false), (0x7550, true)] {
            for (value, label, skip) in [
                (Err(std::env::VarError::NotPresent), "absent", default_skip),
                (Err(std::env::VarError::NotUnicode("bad".into())), "invalid", default_skip),
                (Ok("".into()), "invalid", default_skip),
                (Ok("true".into()), "invalid", default_skip),
                (Ok(" 0 ".into()), "0", true),
                (Ok(" 1 ".into()), "1", false),
            ] {
                assert_eq!(glass_override(value.clone()).1, label);
                let policy = GlassPolicy::default();
                policy.device.store(device, Ordering::Relaxed);
                assert!(!policy.skip(glass, false, || panic!("non-AMD")));
                assert!(!policy.skip("cad3ecfdcdcf2a7e", true, || panic!("unrelated shader")));
                assert_eq!(policy.skip(glass, true, || value), skip);
                assert_eq!(policy.skip("cad3ecfdcdcf2a7d", true, || panic!("read twice")), skip);
            }
        }
    }

    const GIB: u64 = 1 << 30;

    #[test]
    fn gameplay_requests_stay_below_normal_until_a_blocking_wait_donates() {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority};
        std::thread::spawn(|| {
            // SAFETY: querying this test thread synchronously.
            let priority = || unsafe { GetThreadPriority(GetCurrentThread()) };
            let slots = [WorkerSlot::new(), WorkerSlot::new()];
            let _registered = slots[1].register_current_thread();
            let mut current = Some(false);
            assert!(set_compile_priority(-1));
            let mut queue = Queue::new();
            for requested in [false, true] {
                let p = Arc::new(Pending::new(Vec::new(), None));
                queue.push(&p, if requested { REQUESTED } else { QUEUED });
                let p = queue.pop(1).unwrap();
                let mut guard = PipelineOwnerGuard::begin(p.clone(), &slots[1], 1, false, &mut current);
                guard.prepare();
                assert_eq!(priority(), -1);
                assert!(!claim(&p));
                std::thread::scope(|s| {
                    s.spawn(|| donate_priority(&p, &slots, 1)).join().unwrap();
                });
                assert_eq!(priority(), 1);
                guard.prepare();
                assert_eq!(priority(), 1);
                drop(guard);
                assert_eq!(current, None);
                assert_eq!(priority(), -1);
                assert_eq!(p.owner.load(Ordering::Acquire), 0);
            }
        }).join().unwrap();
    }

    #[test]
    fn blocking_wait_before_worker_claim_donates_only_for_that_job() {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority};
        std::thread::spawn(|| {
            let slot = WorkerSlot::new();
            let _registered = slot.register_current_thread();
            let mut current = Some(false);
            assert!(set_compile_priority(-1));
            let p = Arc::new(Pending::new(Vec::new(), None));
            let waiting = BlockingWait::enter(&p);
            let mut job = PipelineOwnerGuard::begin(p.clone(), &slot, 0, false, &mut current);
            job.prepare();
            // SAFETY: querying the calling thread.
            assert_eq!(unsafe { GetThreadPriority(GetCurrentThread()) }, BOOST_MAKER_LEVEL);
            drop(waiting);
            drop(job);
            assert_eq!(p.blocking.load(Ordering::Acquire), 0);
            // SAFETY: querying the calling thread.
            assert_eq!(unsafe { GetThreadPriority(GetCurrentThread()) }, -1);
        }).join().unwrap();
    }

    /// How many processors the calling thread selects (0: any).
    fn selected_cpu_sets() -> u32 {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadSelectedCpuSets};
        let (mut ids, mut count) = ([0u32; 64], 0u32);
        // SAFETY: the array holds as many ids as said, and outlives the call.
        assert_ne!(unsafe { GetThreadSelectedCpuSets(GetCurrentThread(), ids.as_mut_ptr(), 64, &mut count) }, 0);
        count
    }

    fn select_one_cpu_set() {
        use windows_sys::Win32::System::SystemInformation::{GetSystemCpuSetInformation, SYSTEM_CPU_SET_INFORMATION};
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread, SetThreadSelectedCpuSets};
        // SAFETY: the buffer's true size is passed, and the first record is
        // read only after the call filled it.
        unsafe {
            let mut sets = [std::mem::zeroed::<SYSTEM_CPU_SET_INFORMATION>(); 256];
            let mut len = 0;
            let size = std::mem::size_of_val(&sets) as u32;
            assert_ne!(GetSystemCpuSetInformation(sets.as_mut_ptr(), size, &mut len, GetCurrentProcess(), 0), 0);
            let id = sets[0].Anonymous.CpuSet.Id;
            assert_ne!(SetThreadSelectedCpuSets(GetCurrentThread(), &id, 1), 0);
        }
        assert_eq!(selected_cpu_sets(), 1);
    }

    #[test]
    fn a_compile_a_draw_stands_at_runs_on_any_core() {
        std::thread::spawn(|| {
            let slots = [WorkerSlot::new()];
            let _registered = slots[0].register_current_thread();
            let mut current = Some(false);
            // Nothing waits: it stays where the background work goes.
            select_one_cpu_set();
            let p = Arc::new(Pending::new(Vec::new(), None));
            let mut job = PipelineOwnerGuard::begin(p.clone(), &slots[0], 0, false, &mut current);
            job.prepare();
            drop(job);
            assert_eq!((selected_cpu_sets(), current), (1, Some(false)));
            // A draw that comes to wait in the middle of the compile.
            let mut job = PipelineOwnerGuard::begin(p.clone(), &slots[0], 0, false, &mut current);
            job.prepare();
            donate_priority(&p, &slots, BOOST_MAKER_LEVEL);
            assert_eq!(selected_cpu_sets(), 0);
            drop(job);
            // The next look at the priority selects the background's again.
            assert_eq!(current, None);
            // One that waited before the worker took it.
            current = Some(false);
            select_one_cpu_set();
            let waiting = BlockingWait::enter(&p);
            let mut job = PipelineOwnerGuard::begin(p.clone(), &slots[0], 0, false, &mut current);
            job.prepare();
            assert_eq!(selected_cpu_sets(), 0);
            drop(waiting);
            drop(job);
            assert_eq!(current, None);
        }).join().unwrap();
    }

    #[test]
    fn donation_before_bulk_prepare_does_not_leave_gameplay_at_normal_priority() {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority};
        std::thread::spawn(|| {
            let slots = [WorkerSlot::new()];
            let _registered = slots[0].register_current_thread();
            let mut current = Some(false);
            assert!(set_compile_priority(-1));
            let p = Arc::new(Pending::new(Vec::new(), None));
            let mut job = PipelineOwnerGuard::begin(p.clone(), &slots[0], 0, true, &mut current);
            donate_priority(&p, &slots, 1);
            job.prepare();
            drop(job);
            assert_eq!(current, None);
            sync_worker_priority(false, &mut current);
            // SAFETY: synchronous query of the test thread.
            assert_eq!(unsafe { GetThreadPriority(GetCurrentThread()) }, -1);
        }).join().unwrap();
    }

    #[test]
    fn a_finishing_pipeline_rejects_late_donations_and_keeps_its_successor() {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority};
        std::thread::spawn(|| {
            let slots = [WorkerSlot::new(), WorkerSlot::new()];
            let _registered = slots[0].register_current_thread();
            assert!(set_compile_priority(-1));
            let p = Arc::new(Pending::new(Vec::new(), None));
            std::thread::scope(|s| {
                let booster = s.spawn(|| {
                    for _ in 0..2000 { donate_priority(&p, &slots, 1); }
                });
                let (mut a, mut b) = (None, None);
                for _ in 0..200 {
                    let first = PipelineOwnerGuard::begin(p.clone(), &slots[0], 0, false, &mut a);
                    let next = PipelineOwnerGuard::begin(p.clone(), &slots[1], 1, false, &mut b);
                    drop(first);
                    assert_eq!(p.owner.load(Ordering::Acquire), next.token);
                    drop(next);
                }
                booster.join().unwrap();
            });
            // SAFETY: synchronous query of the test thread after both owners finished.
            assert_eq!(unsafe { GetThreadPriority(GetCurrentThread()) }, -1);
        }).join().unwrap();
    }

    #[cfg(panic = "unwind")]
    #[test]
    fn a_make_that_panics_wakes_waiters_and_the_same_worker_runs_the_next_job() {
        let first = Arc::new(Pending::new(Vec::new(), None));
        let second = Pending::new(Vec::new(), None);
        first.queue_state.store(MAKING, Ordering::Relaxed);
        second.queue_state.store(MAKING, Ordering::Relaxed);
        let before = FINISHED.load(Ordering::Relaxed);
        WAITING.fetch_add(2, Ordering::Relaxed);
        let waiting = first.clone();
        let (ready, registered) = std::sync::mpsc::sync_channel(0);
        let waiter = std::thread::spawn(move || {
            let _waiter = DoneWaiter::enter();
            let mut guard = DONE.0.lock().unwrap_or_else(|e| e.into_inner());
            let deadline = Instant::now() + Duration::from_secs(5);
            ready.send(()).unwrap();
            loop {
                let remaining = deadline.checked_duration_since(Instant::now()).expect("waiter deadline");
                let (next, timeout) = DONE.1.wait_timeout(guard, remaining).unwrap_or_else(|e| e.into_inner());
                // A late predicate check alone would pass if nobody notified us.
                assert!(!timeout.timed_out(), "pipeline completion did not wake its waiter");
                guard = next;
                if waiting.made.get().is_some() {
                    break;
                }
            }
            assert!(matches!(waiting.made.get(), Some(None)));
        });
        registered.recv_timeout(Duration::from_secs(5)).unwrap();
        // Ensure the waiter actually released the lock to sleep.
        drop(DONE.0.lock().unwrap_or_else(|e| e.into_inner()));
        worker_makes(&first, Instant::now(), |_| {
            super::super::blobs::unless_on_disk(true, || panic!("index out of bounds in translation"));
        });
        waiter.join().unwrap();
        assert_eq!(WAITING.load(Ordering::Relaxed), 1);
        assert_eq!(BUSY.load(Ordering::Relaxed), 0);
        assert_eq!(first.queue_state.load(Ordering::Relaxed), MAKING);
        assert!(peek(&first).is_none());
        worker_makes(&second, Instant::now(), |p| {
            let _ = p.made.set(None);
        });
        assert!(matches!(second.made.get(), Some(None)));
        assert_eq!(WAITING.load(Ordering::Relaxed), 0);
        assert_eq!(BUSY.load(Ordering::Relaxed), 0);
        assert_eq!(FINISHED.load(Ordering::Relaxed), before + 2);
    }

    #[test]
    fn pipeline_banner_startup_follows_the_render_wait_after_hold() {
        let startup = |hold, at_phases, waiting, of| {
            pipeline_banner_visible("startup", false, hold, at_phases, waiting, of)
        };
        assert!(startup(true, false, 0, 8)); // HOLD's idle interval.
        assert!(!startup(false, false, 20, 20)); // Constructors alone do not count.
        assert!(startup(false, true, 20, 20));
        assert!(startup(false, true, 1, 20));
        assert!(!startup(false, true, 0, 20)); // Drained before the fence clears.
        assert!(!startup(false, false, 10, 10)); // Gameplay.
        assert!(startup(false, true, 1, 2)); // Even a small second batch can block.
    }

    #[test]
    fn pipeline_banner_respects_hide_and_default_batch_threshold() {
        assert!(!pipeline_banner_visible("startup", true, true, false, 1, 1));
        assert!(!pipeline_banner_visible("startup", true, false, true, 10, 10));
        for mode in ["off", "0"] {
            assert!(!pipeline_banner_visible(mode, false, true, false, 10, 10));
            assert!(!pipeline_banner_visible(mode, false, false, true, 10, 10));
        }
        assert!(pipeline_banner_visible("", false, true, false, 1, 1));
        for at_phases in [false, true] {
            assert!(!pipeline_banner_visible("", false, false, at_phases, 1, 9));
            assert!(pipeline_banner_visible("", false, false, at_phases, 1, 10));
            assert!(!pipeline_banner_visible("", false, false, at_phases, 0, 10));
        }
    }

    #[test]
    fn stalled_queue_tracks_completions_and_reports_once_per_stall() {
        let start = Instant::now();
        let mut watch = StallWatch::default();
        let mut reports = Vec::new();
        for (seconds, waiting, finished) in [
            (0, 5022, 10),
            (29, 5022, 10),
            (30, 5022, 11), // A new submission replaced a completed job.
            (59, 5022, 11),
            (60, 5022, 11),
            (91, 5022, 11),
            (92, 5023, 11), // A submission also resets the timer.
            (121, 5023, 11),
            (122, 5023, 11),
            (123, 3, 5031),
            (153, 3, 5031),
            (154, 0, 5034),
            (200, 0, 5034),
        ] {
            watch.check(waiting, finished, start + Duration::from_secs(seconds), || {
                reports.push(seconds);
                true
            });
        }
        assert_eq!(reports, [60, 122, 153]);
    }

    #[test]
    fn stalled_tail_finds_a_single_startup_job_in_a_large_map() {
        let mut map = FastMap::with_capacity_and_hasher(100_000, Default::default());
        let done = Arc::new(Pending::new(Vec::new(), None));
        for i in 0..8192 {
            map.insert(i.to_string(), done.clone());
        }
        assert!(stalled_jobs(&map, false).is_none());
        assert!(stalled_jobs(&map, true).unwrap().is_empty());
        let last = Arc::new(Pending::new(Vec::new(), None));
        last.queue_state.store(MAKING, Ordering::Relaxed);
        *map.values_mut().last().unwrap() = last.clone();
        let jobs = stalled_jobs(&map, true).unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].0, "making");
        assert!(Arc::ptr_eq(&jobs[0].1, &last));
        done.queue_state.store(QUEUED, Ordering::Relaxed);
        assert_eq!(stalled_jobs(&map, true).unwrap().len(), STALLED_TAIL);
    }

    #[test]
    fn stalled_tail_retries_a_busy_snapshot_until_reported() {
        let start = Instant::now();
        let mut watch = StallWatch::default();
        let mut attempts = Vec::new();
        for seconds in [0, 30, 31, 61] {
            watch.check(4, 10, start + Duration::from_secs(seconds), || {
                attempts.push(seconds);
                attempts.len() == 2
            });
        }
        assert_eq!(attempts, [30, 31]);
    }

    #[test]
    fn stalled_tail_ignores_unqueued_released_and_failed_pipelines() {
        let p = Pending::new(Vec::new(), None);
        assert_eq!(p.pending_state(), None);
        for (state, name) in [(QUEUED, "queued"), (REQUESTED, "requested"), (MAKING, "making")] {
            p.queue_state.store(state, Ordering::Relaxed);
            assert_eq!(p.pending_state(), Some(name));
        }
        assert!(p.release_if_unasked());
        assert_eq!(p.pending_state(), None);
        p.queue_state.store(MAKING, Ordering::Relaxed);
        let _ = p.made.set(None);
        assert_eq!(p.pending_state(), None);
    }

    #[test]
    fn fallback_claim_preserves_draws_on_either_side_of_warm_release() {
        // The producer released first. A late preload must not resurrect
        // the work, but a draw must still be able to take it exactly once.
        let released = Pending::new(Vec::new(), None);
        assert!(claim_without_workers(&released, QUEUED));
        assert!(released.release_if_unasked());
        assert!(!claim_without_workers(&released, QUEUED));
        assert_eq!(released.queue_state.load(Ordering::Relaxed), NOT_QUEUED);
        released.asked.store(0, Ordering::Relaxed);
        assert!(claim_without_workers(&released, REQUESTED));
        assert!(!claim_without_workers(&released, REQUESTED));

        // The draw arrived first. The producer retains the answer, so no
        // other caller takes or releases this pipeline.
        let asked = Pending::new(Vec::new(), None);
        assert!(claim_without_workers(&asked, QUEUED));
        asked.asked.store(0, Ordering::Relaxed);
        assert!(!claim_without_workers(&asked, REQUESTED));
        assert!(!asked.release_if_unasked());
        assert_eq!(asked.queue_state.load(Ordering::Relaxed), MAKING);
        assert!(!asked.warmed.load(Ordering::Relaxed));
    }

    #[test]
    fn replay_and_title_creation_share_one_queue_entry_until_a_draw() {
        let mut queue = Queue::new();
        let p = Arc::new(Pending::new(Vec::new(), None));
        p.mark_preload_drawn();
        assert_eq!(queue.push(&p, QUEUED), Some(true));
        assert_eq!(queue.push(&p, QUEUED), None);
        assert!(Arc::ptr_eq(&queue.pop(0).unwrap(), &p));
        assert!(p.release_if_unasked());
        assert_eq!(queue.push(&p, QUEUED), None);
        assert_eq!(queue.push(&p, REQUESTED), Some(true));
        assert!(Arc::ptr_eq(&queue.pop(0).unwrap(), &p));
        assert!(queue.pop(0).is_none());
    }

    #[test]
    fn wake_targets_match_worker_eligibility() {
        for bulk in [false, true] {
            for worker in 0..8 {
                let waiting = Work::for_worker(worker, 2, 3, bulk).signal();
                let notified = |priority| {
                    Work::wake_targets(priority)
                        .iter()
                        .any(|work| std::ptr::eq(work.signal(), waiting))
                };
                assert_eq!(notified(QUEUED), bulk || worker < 2);
                assert_eq!(notified(REQUESTED), bulk || worker < 3);
            }
        }
    }

    #[test]
    fn selective_startup_keeps_blocking_dispatches_and_draw_history() {
        assert!(preload_on_creation(true, true, TIER_NONE));
        assert!(preload_on_creation(true, false, TIER_DRAWN));
        for tier in [TIER_NONE, TIER_NO_DEPTH_SHADOW, TIER_NO_DEPTH_OTHER] {
            assert!(!preload_on_creation(true, false, tier));
            assert!(preload_on_creation(false, false, tier));
        }
    }

    #[test]
    fn broad_graphics_retention_values() {
        for raw in ["", "auto", "off", "0", "unknown", "none", "drawn", " Drawn "] {
            assert_eq!(retention(raw), Retention::Drawn, "{raw:?}");
        }
        assert_eq!(retention(" BASE "), Retention::Base);
        assert_eq!(retention("all"), Retention::All);
        assert_eq!(retention("1"), Retention::All);
        assert_eq!(retention("on"), Retention::All);
    }

    #[test]
    fn drawn_retention_releases_every_never_drawn_pipeline() {
        // Drawn: only drawn and preload-tier pipelines stay (decided outside
        // `extra_retention`); every never-drawn one is released after warming.
        assert!(!retention_admits(Retention::Drawn, false));
        assert!(!retention_admits(Retention::Drawn, true));
        // Base keeps never-drawn base pipelines, not their quad variants.
        assert!(retention_admits(Retention::Base, false));
        assert!(!retention_admits(Retention::Base, true));
        // All keeps both.
        assert!(retention_admits(Retention::All, false));
        assert!(retention_admits(Retention::All, true));
    }

    #[test]
    fn retention_card_headroom_is_none_on_a_tight_budget() {
        let card = crate::cardmem::Figures { budget: 12 * GIB, system: 12 * GIB, used: 4 * GIB };
        assert_eq!(card_headroom(false, Some(card)), Some(8 * GIB));
        assert_eq!(card_headroom(true, Some(card)), Some(0));
        assert_eq!(card_headroom(true, None), Some(0));
        assert_eq!(card_headroom(false, None), None);
        let over = crate::cardmem::Figures { budget: 6 * GIB, system: 6 * GIB, used: 7 * GIB };
        assert_eq!(card_headroom(false, Some(over)), Some(0));
    }

    #[test]
    fn extra_retention_pauses_on_low_vram_even_with_ram_to_spare() {
        let floor = 4 * GIB;
        let ram = || Some((64 * GIB, 48 * GIB));
        let card_resume = RETENTION_VRAM_FLOOR + PRELOAD_RECOVERY_MARGIN;
        let mut checks = RetentionChecks::default();
        assert!(checks.allows(floor, ram, || Some(8 * GIB)));
        let mut checks = RetentionChecks::default();
        assert!(!checks.allows(floor, ram, || Some(RETENTION_VRAM_FLOOR - 1)), "under 3 GiB of VRAM");
        for _ in 1..64 {
            assert!(!checks.allows(floor, ram, || panic!("early recovery check")));
        }
        // Recovery needs the band above the VRAM floor too.
        assert!(!checks.allows(floor, ram, || Some(card_resume - 1)));
        for _ in 1..64 {
            assert!(!checks.allows(floor, ram, || panic!("early recovery check")));
        }
        assert!(checks.allows(floor, ram, || Some(card_resume)));
        // A tight budget reads as no room at all.
        let mut checks = RetentionChecks::default();
        assert!(!checks.allows(floor, ram, || card_headroom(true, None)));
        // Unknown VRAM keeps the RAM-only decision.
        let mut checks = RetentionChecks::default();
        assert!(checks.allows(floor, ram, || None));
        // Near the VRAM floor every admission samples again.
        let mut checks = RetentionChecks::default();
        assert!(checks.allows(floor, ram, || Some(RETENTION_VRAM_FLOOR)));
        assert!(!checks.allows(floor, ram, || Some(RETENTION_VRAM_FLOOR - 1)));
    }

    #[test]
    fn default_on_switches_turn_off_only_on_explicit_off_words() {
        assert!(switch_on(None));
        for on in ["1", "on", "yes", "", "bogus"] {
            assert!(switch_on(Some(on)), "{on:?}");
        }
        for off in ["0", " 0 ", "off", "OFF", "false", "no"] {
            assert!(!switch_on(Some(off)), "{off:?}");
        }
    }

    #[test]
    fn quad_variant_wait_budget_defaults_small_and_is_capped() {
        assert_eq!(parse_quad_wait_ms(None), QUAD_WAIT_DEFAULT);
        assert_eq!(parse_quad_wait_ms(Some("bogus")), QUAD_WAIT_DEFAULT);
        assert_eq!(parse_quad_wait_ms(Some(" 0 ")), Duration::ZERO);
        assert_eq!(parse_quad_wait_ms(Some("12")), Duration::from_millis(12));
        assert_eq!(parse_quad_wait_ms(Some("4000")), QUAD_WAIT_MOST);
        // Far under the 4 s a lasting wait may take in a frame.
        assert!(QUAD_WAIT_DEFAULT < Duration::from_millis(17));
    }

    #[test]
    fn quad_variant_waits_share_one_budget_per_frame() {
        let budget = Duration::from_millis(4);
        let b = FrameBudget::new();
        // The first thread takes all that is left, the second none.
        let first = b.take(7, budget);
        assert_eq!(first, budget);
        assert_eq!(b.take(7, budget), Duration::ZERO);
        // What the first did not wait goes back to the frame.
        b.give_back(7, first, Duration::from_millis(1));
        assert_eq!(b.take(7, budget), Duration::from_millis(3));
        // A new frame has its own budget; a late give-back of an old frame
        // does not inflate it.
        assert_eq!(b.take(8, budget), budget);
        b.give_back(7, budget, Duration::ZERO);
        assert_eq!(b.take(8, budget), Duration::ZERO);
        // Nor can a delayed take re-open an old frame.
        assert_eq!(b.take(7, budget), Duration::ZERO);
        assert_eq!(b.take(8, budget), Duration::ZERO);
        // Late wakeups are charged in full to diagnostics, never refunded.
        assert_eq!(b.take(9, budget), budget);
        b.give_back(9, budget, Duration::from_millis(280));
        let _held = b.state.lock().unwrap();
        assert_eq!(b.take(9, budget), Duration::ZERO);
        // A zero budget never waits.
        assert_eq!(FrameBudget::new().take(1, Duration::ZERO), Duration::ZERO);
    }

    #[test]
    fn wide_in_world_workers_use_idle_cores_only_on_large_cpus() {
        // 24-thread i9-12900K (8P+8E): 4 in-world workers, 5 for asked-for ones.
        assert_eq!(in_world_default_cap(24, true), 4);
        assert_eq!(in_world_requested_default(24, 4, true), 5);
        assert_eq!(in_world_default_cap(32, true), 4);
        // Unchanged under 24 threads (MiniXS #501: 2 on 6C/12T).
        for logical in [1, 4, 6, 8, 12, 16, 20] {
            let cap = in_world_default_cap(logical, true);
            assert_eq!(cap, in_world_default_cap(logical, false), "{logical}");
            assert_eq!(in_world_requested_default(logical, cap, true), in_world_requested_default(logical, cap, false));
        }
        assert_eq!(in_world_default_cap(12, true), 2);
        assert_eq!(in_world_requested_default(12, 2, true), 3);
        // Kill switch: the previous cap of 3.
        assert_eq!(in_world_default_cap(24, false), 3);
        assert_eq!(in_world_default_cap(64, false), 3);
        assert_eq!(in_world_requested_default(24, 3, false), 3);
        // An explicit cap above the default still raises the asked-for workers.
        assert_eq!(in_world_requested_default(24, 6, false), 6);
    }

    #[test]
    fn tequila_defaults_keep_drawn_pipelines_and_fall_back_for_quad_variants() {
        assert_eq!(retention_from(None), Retention::Drawn);
        assert_eq!(retention_from(Some("0")), Retention::Drawn);
        assert_eq!(retention_from(Some("drawn")), Retention::Drawn);
        assert_eq!(retention_from(Some("base")), Retention::Base);
        assert_eq!(retention_from(Some("all")), Retention::All);
        assert!(!quad_variant_wait_requested(None));
        assert!(!quad_variant_wait_requested(Some("off")));
        assert!(quad_variant_wait_requested(Some("1")));
        assert!(!quad_variant_wait_requested(Some(" 0 ")));
    }

    #[test]
    fn extra_retention_floor_rejects_unsafe_or_overflowing_values() {
        for raw in [None, Some("off"), Some("0"), Some("2047"), Some("18446744073709551615")] {
            assert_eq!(retention_floor(raw), 4 * GIB);
        }
        assert_eq!(retention_floor(Some(" 2560 ")), 2560 << 20);
        assert_eq!(retention_floor(Some("8192")), 8 * GIB);
    }

    #[test]
    fn extra_retention_recovers_only_after_both_memory_limits_clear_the_band() {
        let floor = 4 * GIB;
        let resume = floor + (512 << 20);
        let mut checks = RetentionChecks::default();
        let card = || None;
        for low in [None, Some((floor - 1, resume)), Some((resume, floor - 1))] {
            assert!(checks.allows(floor, || Some((floor, floor)), card));
            assert!(!checks.allows(floor, || low, card));
            for sample in [(resume - 1, resume), (resume, resume - 1), (resume, resume)] {
                for _ in 1..64 {
                    assert!(!checks.allows(floor, || panic!("early recovery check"), card));
                }
                assert_eq!(checks.allows(floor, || Some(sample), card), sample == (resume, resume));
            }
            for _ in 1..32 {
                assert!(checks.allows(floor, || panic!("early headroom check"), card));
            }
        }
    }

    #[test]
    fn offline_compile_slots_follow_the_bulk_throttle() {
        // Not known, or at the throttle's line and over: every thread.
        assert_eq!(effective_compile_slots(24, None), 24);
        assert_eq!(effective_compile_slots(24, Some(64 * GIB)), 24);
        assert_eq!(effective_compile_slots(24, Some(COMMIT_LOW_BYTES)), 24);
        // Under it: as many as a throttled run keeps compiling.
        assert_eq!(effective_compile_slots(24, Some(COMMIT_LOW_BYTES - 1)), THROTTLED_WORKERS);
        assert_eq!(effective_compile_slots(24, Some(CRITICAL_BYTES)), THROTTLED_WORKERS);
        assert_eq!(effective_compile_slots(24, Some(CRITICAL_BYTES - 1)), 1);
        assert_eq!(effective_compile_slots(24, Some(0)), 1);
        // Never more than asked, never none.
        assert_eq!(effective_compile_slots(1, Some(0)), 1);
        assert_eq!(effective_compile_slots(0, None), 1);
        assert_eq!(effective_compile_slots(0, Some(0)), 1);
    }

    pub(super) fn test_shader(stage: &'static str, hash: &str) -> Arc<Shader> {
        Arc::new(Shader {
            stage,
            hash: hash.to_owned(),
            cull: false,
            followed: OnceLock::new(),
            container: Vec::new(),
            builder_spilled: OnceLock::new(),
            compile_started: Default::default(),
            translated: OnceLock::new(),
            unreplaced: OnceLock::new(),
            quad: OnceLock::new(),
            unpromoted: OnceLock::new(),
            quad_unpromoted: OnceLock::new(),
            rr_raw: OnceLock::new(),
        })
    }

    #[test]
    fn lazy_replay_can_select_the_recorded_transition_before_its_first_draw() {

        use super::super::created::{Record, replay_record};
        let mesh = test_shader("mesh", "308fb94acd6bff45");
        let mut base = Record::new(true);
        base.shader(&mesh);
        let mut material = Record::new(true);
        material.shader(&mesh);
        material.shader(&test_shader("pixel", "84115dd138edbac6"));
        let records = || vec![replay_record(&material), replay_record(&base)];
        let empty = HashSet::new();
        let mut list = records();
        select_lazy(&mut list, None, &empty, false);
        assert!(list.is_empty());
        let mut list = records();
        select_lazy(&mut list, None, &empty, true);
        assert_eq!(list.len(), 1);
        let live = Pending::new(vec![mesh.clone()], Some(Arc::new(GraphicsState::default())));
        assert_eq!(list[0].key(), live.key());
        let mut list = records();
        let drawn = HashSet::from([list[0].key()]);
        select_lazy(&mut list, Some((&drawn, &empty)), &empty, true);
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn transition_stages_require_the_exact_material_or_zero_target_mesh() {
        let mesh = ("mesh", "308fb94acd6bff45");
        let other = ("mesh", "87558b78c7580ac2");
        let vertex = ("vertex", "0260409b066ffdbe");
        let pixel = ("pixel", "cf9264a021fd83a4");
        let matches = |stages: &[(&str, &str)]| cut_limit(stages.iter().copied(), || true) > 0;
        assert!(matches(&[mesh]) && matches(&[other]));
        assert_eq!(cut_limit([mesh].into_iter(), || false), 0);
        assert!(!matches(&[("vertex", mesh.1)]));
        assert!(!matches(&[mesh, pixel]));
        assert!(matches(&[vertex, pixel]) && matches(&[pixel, vertex]));
        assert!(!matches(&[("mesh", vertex.1), pixel]));
        assert!(!matches(&[vertex, ("pixel", "84115dd138edbac6")]));
        assert!(!matches(&[vertex, pixel, mesh]));
    }

    #[test]
    fn lazy_transition_uses_one_base_slot_and_preserves_draw_history() {
        let mesh = || Arc::new(Pending::new(
            vec![test_shader("mesh", "308fb94acd6bff45")],
            Some(Arc::new(GraphicsState::default())),
        ));
        let count = AtomicUsize::new(CUT_LIMIT - 1);
        let p = mesh();
        assert_eq!(p.preload_tier(), TIER_NO_DEPTH_SHADOW);
        assert!(!preload_on_creation(true, false, p.preload_tier()));
        mark_prediction(&p, true, false, false, &count);
        mark_prediction(&p, false, true, false, &count);
        assert_eq!(p.preload_tier(), TIER_NO_DEPTH_SHADOW);
        let other = Pending::new(vec![test_shader("mesh", "87558b78c7580ac2")], None);
        mark_prediction(&other, true, true, false, &count);
        assert_ne!(other.preload_tier(), TIER_PREDICTED);
        mark_prediction(&p, true, true, false, &count);
        mark_prediction(&p, true, true, false, &count);
        assert_eq!(count.load(Ordering::Relaxed), CUT_LIMIT);
        assert_eq!(p.preload_tier(), TIER_PREDICTED);
        assert!(preload_on_creation(true, false, p.preload_tier()));
        let excess = mesh();
        mark_prediction(&excess, true, true, false, &count);
        assert_ne!(excess.preload_tier(), TIER_PREDICTED);
        let quad = Pending::quad_of(&p);
        mark_prediction(&quad, true, true, true, &AtomicUsize::new(0));
        assert_eq!(quad.preload_tier(), TIER_NONE);
        p.mark_preload_drawn();
        mark_prediction(&p, true, true, true, &AtomicUsize::new(0));
        assert_eq!(p.preload_tier(), TIER_DRAWN);
    }

    #[test]
    fn a_few_guesses_are_made_on_a_pc_that_is_short_of_ram() {
        let card = crate::cardmem::Figures { budget: 12 * GIB, system: 12 * GIB, used: 0 };
        let room = |commit, ram, low| guess_room(Some((commit, ram)), Some(card), low);
        assert_eq!(room(8 * GIB, PRELOAD_UNSEEN_FLOOR_BYTES, LOW_RAM_GUESSES), Some(TIER_PREDICTED), "room for all");
        // As in the middle of a run on a PC with 16 GB.
        assert_eq!(room(8 * GIB, GIB, 0), Some(TIER_LOW_GUESS));
        assert_eq!(room(8 * GIB, GIB, LOW_RAM_GUESSES - 1), Some(TIER_LOW_GUESS));
        assert_eq!(room(8 * GIB, GIB, LOW_RAM_GUESSES), None, "only so many");
        // Never where the next megabytes would go to the page file, nor without room on the card.
        assert_eq!(room(8 * GIB, LOW_GUESS_RAM - 1, 0), None);
        assert_eq!(room(LOW_GUESS_COMMIT - 1, GIB, 0), None);
        assert_eq!(guess_room(None, Some(card), 0), None);
        assert_eq!(guess_room(Some((8 * GIB, GIB)), None, 0), None);
        let full = crate::cardmem::Figures { used: card.target(), ..card };
        assert_eq!(guess_room(Some((8 * GIB, GIB)), Some(full), 0), None);
        // What a run on an RTX 3060 with 16 GB had free (2027-01-01): commit, RAM, and the card's use and budget, in MB.
        for (commit, ram, used, budget) in [(1423, 962, 7565, 11350), (1269, 1110, 7655, 11350), (1212, 1175, 8268, 11350), (1671, 1557, 8358, 11350), (1054, 2148, 9568, 11078)] {
            let card = crate::cardmem::Figures { budget: budget << 20, system: 12 * GIB, used: used << 20 };
            assert_eq!(guess_room(Some((commit << 20, ram << 20)), Some(card), 0), Some(TIER_LOW_GUESS), "{commit} {ram} {used}");
        }
        // Nothing else is let in by it.
        assert!(!prediction_room(Some((8 * GIB, GIB)), Some(card)));
        assert_eq!(preload_floor_for(PreloadNoDepthMode::Auto, TIER_LOW_GUESS), None);
    }

    #[test]
    fn predictions_need_both_ram_limits_and_the_cards_streaming_reserve() {
        let floor = PRELOAD_UNSEEN_FLOOR_BYTES;
        let ram = Some((floor, floor));
        let mut card = crate::cardmem::Figures { budget: 8 * GIB, system: 8 * GIB, used: 0 };
        card.used = card.target() - card.reserve();
        assert!(prediction_room(ram, Some(card)));
        assert!(!prediction_room(None, Some(card)));
        assert!(!prediction_room(ram, None));
        assert!(!prediction_room(Some((floor - 1, floor)), Some(card)));
        assert!(!prediction_room(Some((floor, floor - 1)), Some(card)));
        card.used += 1;
        assert!(!prediction_room(ram, Some(card)));
        use PreloadNoDepthMode::*;
        assert_eq!(preload_floor_for(Auto, TIER_PREDICTED), Some(floor));
        for mode in [Off, Drawn, All, Force] {
            assert_eq!(preload_floor_for(mode, TIER_PREDICTED), None);
        }
    }

    #[test]
    fn refused_sibling_remains_requestable_without_claiming_a_warm_blob() {
        let p = Arc::new(Pending::new(vec![test_shader("pixel", "0123456789abcdef")], None));
        mark_prediction(&p, true, false, true, &AtomicUsize::new(0));
        let mut queue = Queue::new();
        assert_eq!(queue.push(&p, QUEUED), Some(true));
        assert_eq!(queue.preload_other.len(), 1);
        assert!(queue.preload_drawn.is_empty());
        assert!(Arc::ptr_eq(&queue.pop(0).unwrap(), &p));
        assert!(p.release_unasked(false));
        assert!(!p.warmed.load(Ordering::Relaxed));
        p.asked.store(1951, Ordering::Relaxed);
        assert_eq!(queue.push(&p, REQUESTED), Some(true));
        assert!(Arc::ptr_eq(&queue.pop(0).unwrap(), &p));
        assert!(!p.release_unasked(false));
        assert_eq!(p.queue_state.load(Ordering::Relaxed), MAKING);
    }

    #[test]
    fn listed_quad_key_reuses_only_the_exact_recorded_names() {
        let vertex = "0123456789abcdef";
        let pixel = "fedcba9876543210";
        let graphics = Arc::new(GraphicsState::default());
        let p = Pending::new(
            vec![test_shader("vertex", vertex), test_shader("pixel", pixel)],
            Some(graphics.clone()),
        );
        let recorded = [("vertex", vertex.to_owned()), ("pixel", pixel.to_owned())];
        let key = listed_quad_key(&recorded, &p);
        assert!(matches!(key, Cow::Borrowed(_)));
        let bytes = format!("vertex{vertex}pixel{pixel}{}", graphics.describe());
        assert_eq!(key.as_ref(), &blake3::hash(bytes.as_bytes()).to_hex()[..32]);

        for changed in [
            vec![("mesh", vertex.to_owned()), recorded[1].clone()],
            vec![("vertex", pixel.to_owned()), recorded[1].clone()],
            vec![recorded[1].clone(), recorded[0].clone()],
            vec![recorded[0].clone()],
        ] {
            let key = listed_quad_key(&changed, &p);
            let names = changed.iter().map(|(stage, hash)| (*stage, hash.as_str()));
            assert_eq!(key, key_of(names, Some(&graphics)));
            assert_ne!(key, p.key());
        }
        assert_eq!(listed_quad_key(&recorded, &p), p.key());
    }

    #[test]
    fn phase_wait_includes_listing_and_its_final_submission() {
        let active = AtomicBool::new(false);
        let waiting = AtomicU64::new(0);
        assert!(!phases_pending(&active, &waiting));
        let reader = Listing::begin(&active);
        assert!(phases_pending(&active, &waiting));
        waiting.store(1, Ordering::Relaxed);
        drop(reader);
        assert!(phases_pending(&active, &waiting));
        waiting.store(0, Ordering::Relaxed);
        assert!(!phases_pending(&active, &waiting));
        let reader = Listing::begin(&active);
        let unstarted = move || drop(reader);
        drop(unstarted);
        assert!(!phases_pending(&active, &waiting));
    }

    #[test]
    fn refused_bind_records_first_request_without_caching_a_host() {
        let p = Arc::new(Pending::new(vec![test_shader("compute", "aa019efc022798de")], None));
        assert!(p.made.set(None).is_ok());
        let binding = Binding::new(p.clone());
        assert!(binding.peek().is_none());
        assert_eq!(p.asked.load(Ordering::Relaxed), u64::MAX);
        assert!(binding.ready().is_none());
        let first = p.asked.load(Ordering::Relaxed);
        assert_ne!(first, u64::MAX);
        assert!(binding.ready().is_none());
        assert_eq!(p.asked.load(Ordering::Relaxed), first);
        assert!(binding.cached.load(Ordering::Relaxed).is_null());
        assert_eq!(p.cold.load(Ordering::Relaxed), COLD_UNTRACKED);
    }

    #[test]
    fn first_quad_bind_reuses_the_linked_preload() {
        let base = shared(Pending::new(
            vec![test_shader("vertex", "39091efc022798df")],
            Some(Arc::new(GraphicsState::default())),
        ));
        let prior = shared_quad(&base);
        prior.mark_preload_drawn();
        let binding = Binding::new(base);
        let linked = binding.pending().quad.get().unwrap().upgrade().unwrap();
        assert!(Arc::ptr_eq(&prior, &linked));
        let live = binding.quad();
        assert!(Arc::ptr_eq(&prior, live.pending()));
        assert_eq!(live.pending().preload_tier(), TIER_DRAWN);
    }

    #[test]
    fn independently_reconstructed_graphics_share_base_and_quad() {
        let build = || shared(Pending::new(
            vec![test_shader("vertex", "39091efc022798de")],
            Some(Arc::new(GraphicsState::default())),
        ));
        let prior = build();
        prior.mark_preload_drawn();
        let live = build();
        assert!(Arc::ptr_eq(&prior, &live));
        assert_eq!(live.preload_tier(), TIER_DRAWN);
        let variant = shared(Pending::quad_of(&prior));
        assert!(Arc::ptr_eq(&variant, &shared(Pending::quad_of(&live))));
    }

    #[test]
    fn selective_history_replays_only_exact_prior_bases_and_masks() {
        let drawn = HashSet::from(["base".to_owned(), quad_key("masked")]);
        let quads = HashSet::from(["legacy".to_owned()]);
        assert_eq!(drawn_history("base", &drawn, &quads), (true, false));
        assert_eq!(drawn_history("masked", &drawn, &quads), (true, true));
        assert_eq!(drawn_history("legacy", &drawn, &quads), (true, true));
        assert_eq!(drawn_history("other", &drawn, &quads), (false, false));
    }

    #[test]
    fn listed_quad_key_follows_graphics_state_changes() {
        let recorded = [("vertex", "0123456789abcdef".to_owned())];
        let shaders = vec![test_shader("vertex", &recorded[0].1)];
        let mut state = Arc::new(GraphicsState::default());
        let original = Pending::new(shaders.clone(), Some(state.clone()));
        let before = listed_quad_key(&recorded, &original).into_owned();
        drop(original);

        let mask = [9u32, 0x0f0f_00ff];
        // SAFETY: a complete sample-mask subobject (type and u32 payload).
        assert!(unsafe { Arc::get_mut(&mut state).unwrap().read(9, mask.as_ptr().cast()) });
        let updated = Pending::new(shaders, Some(state.clone()));
        let after = listed_quad_key(&recorded, &updated);
        assert_ne!(after, before);
        let bytes = format!("vertex0123456789abcdef{}", state.describe());
        assert_eq!(after.as_ref(), &blake3::hash(bytes.as_bytes()).to_hex()[..32]);
    }

    #[test]
    fn queue_tracks_each_shared_shader_once_and_quad_pixels_separately() {
        let shader = |stage| test_shader(stage, stage);
        let vertex = shader("vertex");
        let pixel = shader("pixel");
        let base = Arc::new(Pending::new(vec![vertex, pixel.clone()], None));
        let shared = Arc::new(Pending::new(base.shaders.clone(), None));
        let other = Arc::new(Pending::new(vec![shader("vertex")], None));
        let quad = Arc::new(Pending::quad_of(&base));
        let mut queue = Queue::new();
        for p in [&base, &shared, &other] {
            queue.push(p, QUEUED);
        }
        queue.push(&base, REQUESTED);
        assert!(Arc::ptr_eq(&queue.pop_requested(0).unwrap(), &base));
        assert_eq!(queue.compiling.len(), 2);
        // Skip the shared stages while worker 0 compiles them.
        assert!(Arc::ptr_eq(&queue.pop(1).unwrap(), &other));
        queue.done(1);
        assert!(Arc::ptr_eq(&queue.pop(0).unwrap(), &shared));
        assert!(queue.compiling.is_empty());

        queue.push(&quad, QUEUED);
        assert!(Arc::ptr_eq(&queue.pop(1).unwrap(), &quad));
        assert_eq!(queue.compiling, [(1, Arc::as_ptr(&pixel) as usize | 1)]);
        let again = Arc::new(Pending::quad_of(&base));
        queue.push(&again, REQUESTED);
        assert!(Arc::ptr_eq(&queue.pop(1).unwrap(), &again));
        assert!(queue.compiling.is_empty());
        let normal = Arc::new(Pending::new(base.shaders.clone(), None));
        queue.push(&normal, QUEUED);
        assert!(Arc::ptr_eq(&queue.pop(0).unwrap(), &normal));
        assert!(queue.compiling.is_empty());
    }


    #[test]
    fn worker_counts_fit_the_free_ram_at_the_start() {
        // Plenty free (or not known): as by CPU and installed RAM.
        assert_eq!(fit_to_free_ram((8, 8), None), (8, 8));
        assert_eq!(fit_to_free_ram((8, 8), Some(20 * GIB)), (8, 8));
        assert_eq!(fit_to_free_ram((12, 16), Some(48 * GIB)), (12, 16));
        assert_eq!(fit_to_free_ram((8, 8), Some(12 * GIB)), (8, 8));
        // Less: one worker per 1.5 GiB free.
        assert_eq!(fit_to_free_ram((8, 8), Some(9 * GIB)), (6, 6));
        assert_eq!(fit_to_free_ram((12, 16), Some(16 * GIB)), (10, 10));
        assert_eq!(fit_to_free_ram((8, 8), Some(6 * GIB - 1)), (3, 3));
        // Never under two, nor over what was given.
        assert_eq!(fit_to_free_ram((8, 8), Some(GIB)), (2, 2));
        assert_eq!(fit_to_free_ram((8, 8), Some(0)), (2, 2));
        assert_eq!(fit_to_free_ram((2, 4), Some(0)), (2, 2));
        assert_eq!(fit_to_free_ram((1, 1), Some(0)), (1, 1));
        // The burst count is never under the steady one.
        for avail in [0, GIB, 4 * GIB, 9 * GIB, 64 * GIB] {
            let (steady, held) = fit_to_free_ram((12, 16), Some(avail));
            assert!(held >= steady, "{avail}");
        }
    }

    #[test]
    fn startup_recovery_respects_overrides_and_fitted_retirement() {
        let plan = |asked, in_world, recover| {
            worker_plan(12, Some(31), asked, false, Some(5 * GIB), in_world, recover)
        };
        assert_eq!(plan(None, None, false), WorkerPlan { steady: 3, initial: 3, spawn: 3 });
        assert_eq!(plan(None, None, true), WorkerPlan { steady: 3, initial: 3, spawn: 8 });
        for n in [1, 4, 12] {
            assert_eq!(plan(Some(n), None, true), WorkerPlan { steady: n, initial: n, spawn: n });
        }
        assert_eq!(plan(None, Some(12), true).steady, 3);
        let limited = plan(None, Some(2), true);
        for i in 0..limited.spawn {
            assert!(!leaves(i, limited.steady, true));
            assert_eq!(leaves(i, limited.steady, false), i >= 2);
        }
        let amd = worker_plan(32, Some(128), None, true, Some(6 * GIB), None, true);
        assert_eq!(amd, WorkerPlan { steady: 4, initial: 4, spawn: 8 });
    }

    #[test]
    fn startup_recovery_requires_a_full_interval_for_each_slot() {
        let mut recovery = StartupRecovery::new(3, 5);
        let start = Instant::now();
        let tick = Duration::from_millis(250);
        for i in 0..=8 {
            recovery.observe(Some(4 * PHYS_PER_WORKER), start + tick * i);
            assert_eq!(recovery.slots, if i < 8 { 3 } else { 4 });
        }
        // Concurrent admissions at the same instant cannot spend that
        // interval twice. A partial pool must stop at its actual size.
        for i in 8..=24 {
            recovery.observe(Some(14 * GIB), start + tick * i);
            assert_eq!(recovery.slots, if i < 16 { 4 } else { 5 });
        }
        recovery.observe(Some(RESUME_BYTES - 1), start + tick * 25);
        assert_eq!(recovery.slots, 3);
    }

    #[test]
    fn startup_recovery_restarts_after_shortfall_missing_sample_or_gap() {
        let start = Instant::now();
        let tick = Duration::from_millis(250);
        let needed = 5 * PHYS_PER_WORKER;
        for interruption in [Some(needed - 1), None, Some(CRITICAL_BYTES - 1)] {
            let mut recovery = StartupRecovery::new(4, 8);
            for i in 0..8 {
                recovery.observe(Some(needed), start + tick * i);
            }
            recovery.observe(interruption, start + tick * 8);
            for i in 9..17 {
                recovery.observe(Some(needed), start + tick * i);
                assert_eq!(recovery.slots, 4);
            }
            recovery.observe(Some(needed), start + tick * 20);
            assert_eq!(recovery.slots, 4);
        }
    }

    #[test]
    fn startup_recovery_fence_retires_only_reserves_while_hold_continues() {
        let plan = WorkerPlan { steady: 2, initial: 3, spawn: 8 };
        let mut queue = Queue::new();
        queue.finish_spawning(plan.initial, 5);
        let recovery = queue.recovery.as_mut().unwrap();
        assert_eq!(recovery.ceiling, 5);
        recovery.slots = 4; // One recovered worker and one parked reserve.
        assert!(!queue.retire_worker(3, &plan, true));
        queue.compiling.extend([(2, 10), (3, 11)]);
        queue.bulk_limit = BulkLimit::Critical;

        // AT_PHASES clears before the three-second HOLD idle interval.
        queue.end_phase(true);
        assert!(queue.recovery.is_none());
        assert_eq!(queue.bulk_limit, BulkLimit::Critical);
        let requested = Arc::new(Pending::new(Vec::new(), None));
        assert_eq!(queue.push(&requested, REQUESTED), Some(true));
        // Even full headroom can now admit only the fitted burst.
        assert!(!queue.pause_for_memory(2, || Some((16 * GIB, 16 * GIB))));
        assert_eq!(queue.bulk_limit, BulkLimit::Full);
        assert!(queue.recovery.is_none());
        for worker in 0..5 {
            assert_eq!(queue.retire_worker(worker, &plan, true), worker >= plan.initial);
        }
        assert_eq!(queue.compiling, [(2, 10)]);
        assert!(Arc::ptr_eq(&queue.pop(0).unwrap(), &requested));

        // HOLD ends later. Its normal burst worker now leaves as well.
        queue.end_phase(false);
        assert_eq!(queue.bulk_limit, BulkLimit::Full);
        assert!(queue.retire_worker(2, &plan, false));
        assert!(!queue.retire_worker(1, &plan, false));
        assert!(queue.compiling.is_empty());
    }

    #[test]
    fn startup_recovery_partial_spawn_cannot_reopen_a_finished_fence() {
        let plan = WorkerPlan { steady: 2, initial: 3, spawn: 8 };
        for started in 0..=plan.initial {
            let mut queue = Queue::new();
            queue.finish_spawning(plan.initial, started);
            assert!(queue.recovery.is_none());
            for worker in 0..started {
                assert!(!queue.retire_worker(worker, &plan, true));
            }
        }

        // The fence can run between planning the pool and publishing the
        // successful spawn count. A late worker must exit on its first poll.
        let mut queue = Queue::new();
        queue.end_phase(true);
        queue.finish_spawning(plan.initial, 5);
        assert!(queue.recovery.is_none());
        assert!(queue.retire_worker(3, &plan, true));
        assert!(!queue.retire_worker(2, &plan, true));
    }

    #[test]
    fn startup_recovery_shares_bulk_checks_and_ends_even_during_phase_wait() {
        let mut queue = Queue::new();
        let queued = Arc::new(Pending::new(Vec::new(), None));
        let requested = Arc::new(Pending::new(Vec::new(), None));
        assert_eq!(queue.push(&queued, QUEUED), Some(true));
        assert_eq!(queue.push(&requested, REQUESTED), Some(true));
        queue.finish_spawning(3, 8);
        let needed = 4 * PHYS_PER_WORKER;
        for sample in [(needed - 1, needed), (needed, needed - 1)] {
            assert!(queue.pause_for_memory(3, || Some(sample)));
            assert!(queue.recovery.as_ref().unwrap().healthy.is_none());
        }
        assert!(!queue.pause_for_memory(2, || Some((needed, needed))));
        assert!(queue.recovery.as_ref().unwrap().healthy.is_some());
        assert_eq!(queue.pressure(8), None);
        assert!(queue.pause_for_memory(2, || Some((GIB, needed))));
        assert_eq!(queue.pressure(8).unwrap().slots, 2);
        assert!(queue.pause_for_memory(1, || Some((needed, GIB - 1))));
        assert_eq!(queue.pressure(8).unwrap().slots, 1);
        assert!(!queue.pause_for_memory(0, || panic!("worker zero must drain requests")));
        assert!(Arc::ptr_eq(&queue.pop(0).unwrap(), &requested));
        queue.end_phase(true); // HOLD ends first, still at the render-phase fence.
        assert!(queue.recovery.is_none());
        assert_eq!(queue.bulk_limit, BulkLimit::Critical);
        queue.end_phase(false);
        assert_eq!(queue.bulk_limit, BulkLimit::Full);
    }

    #[test]
    fn bulk_limits_recover_in_stages_without_parking_the_last_worker() {
        let mut limit = BulkLimit::Full;
        for (bytes, count) in [
            (COMMIT_LOW_BYTES, 8),
            (COMMIT_LOW_BYTES - 1, 2),
            (CRITICAL_BYTES - 1, 1),
            (COMMIT_LOW_BYTES - 1, 1),
            (COMMIT_LOW_BYTES, 2),
            (RESUME_BYTES - 1, 2),
            (RESUME_BYTES, 8),
        ] {
            limit = limit.update(Some(bytes));
            assert_eq!(limit.slots(8), count);
        }
        assert_eq!(BulkLimit::Critical.update(None), BulkLimit::Full);
    }

    #[test]
    fn progress_tracks_memory_pressure_even_when_counts_are_unchanged() {
        let mut queue = Queue::new();
        let p = Arc::new(Pending::new(Vec::new(), None));
        assert_eq!(queue.push(&p, QUEUED), Some(true));
        for (commit, phys, message) in [
            (1917, 6527, "Low virtual memory - up to 2 workers"),
            (6527, 1917, "Low free RAM - up to 2 workers"),
            (6527, 900, "Low free RAM - up to 1 worker"),
            (6527, 2500, "Low free RAM - up to 2 workers"),
        ] {
            assert!(queue.pause_for_memory(2, || Some((commit << 20, phys << 20))));
            let panel = progress_panel(17, 42, queue.pressure(8));
            assert_eq!(panel.rows[2].spans[0].text, message);
            assert!(message.len() <= usize::from(panel.columns));
            assert_eq!(queue.pressure(1), None);
        }
        assert_eq!(queue.pressure(2), None);
        assert!(!queue.pause_for_memory(2, || Some((3 * GIB, 3 * GIB))));
        assert_eq!(progress_panel(17, 42, queue.pressure(8)).rows.len(), 2);
        assert!(queue.pause_for_memory(2, || Some((GIB, GIB))));
        assert!(queue.pop(0).is_some());
        assert_eq!(queue.pressure(8), None);
    }

    #[test]
    fn bulk_workers_recheck_headroom_before_claiming_the_only_job() {
        for (commit, phys) in [(8 * GIB, 842 << 20), (296 << 20, 8 * GIB)] {
            let mut queue = Queue::new();
            let p = Arc::new(Pending::new(Vec::new(), None));
            assert!(!queue.pause_for_memory(2, || panic!("empty queue")));
            assert_eq!(queue.push(&p, QUEUED), Some(true));
            assert!(queue.pause_for_memory(1, || Some((commit, phys))));
            assert_eq!(p.queue_state.load(Ordering::Relaxed), QUEUED);
            assert!(queue.pause_for_memory(2, || Some((8 * GIB, COMMIT_LOW_BYTES))));
            assert!(!queue.pause_for_memory(0, || panic!("last worker cannot pause")));
            assert!(Arc::ptr_eq(&queue.pop(0).unwrap(), &p));
        }
    }

    fn warm_pool(logical: usize, ram_gib: u64, asked: Option<usize>, amd: bool, recover: bool, avail: u64) -> Pool {
        let plan = worker_plan(logical, Some(ram_gib), asked, amd, Some(avail), None, recover);
        Pool { plan, ceiling: warm_ceiling(logical, asked, amd, recover), started: plan.spawn, prebind: false }
    }

    #[test]
    fn a_warm_start_fills_the_cpu_when_memory_is_free() {
        // (logical, installed GiB, free GiB) -> (pool, warm start).
        for (logical, ram, free, pool, warm) in [
            (16, 31, 20, 8, 16),
            (12, 31, 20, 8, 12),
            (12, 23, 16, 6, 12),
            // Already one per logical processor.
            (8, 31, 20, 8, 8),
            (16, 63, 50, 16, 16),
            // At most 24, whatever the CPU has.
            (32, 63, 50, 16, 24),
            (64, 127, 100, 24, 24),
        ] {
            let p = warm_pool(logical, ram, None, false, false, free * GIB);
            assert_eq!(p.started, pool, "{logical} {ram} {free}");
            assert_eq!(p.warm_target(true, 0, Some(free * GIB)), warm, "{logical} {ram} {free}");
        }
    }

    #[test]
    fn a_warm_start_keeps_memory_for_the_running_pool_and_the_throttle_margin() {
        // 16 GB PCs: four workers hold 6 GiB and 3 GiB stay clear.
        for logical in [8, 16] {
            for (free, warm) in [(6, 4), (9, 4), (10, 6), (11, 8)] {
                let p = warm_pool(logical, 15, None, false, false, free * GIB);
                assert_eq!(p.started, 4);
                assert_eq!(p.warm_target(true, 0, Some(free * GIB)), warm, "{logical} {free}");
            }
        }
        // A 4C/8T CPU is never given more than its eight threads.
        assert_eq!(warm_pool(8, 15, None, false, false, 15 * GIB).warm_target(true, 0, Some(15 * GIB)), 8);
        // Little free, or not known: nothing added.
        let p = warm_pool(16, 31, None, false, false, 20 * GIB);
        assert_eq!(p.warm_target(true, 0, Some(15 * GIB)), 8);
        assert_eq!(p.warm_target(true, 0, Some(15 * GIB + WARM_BYTES_PER_WORKER)), 9);
        assert_eq!(p.warm_target(true, 0, Some(0)), 8);
        assert_eq!(p.warm_target(true, 0, None), 8);
        // Every budget stays inside what is free.
        for logical in [2, 8, 12, 16, 32] {
            for ram in [15, 23, 31, 63, 127] {
                for free in 0..ram {
                    let p = warm_pool(logical, ram, None, false, false, free * GIB);
                    let target = p.warm_target(true, 0, Some(free * GIB));
                    assert!(target >= p.started && target <= p.started.max(logical.min(24)));
                    if target > p.started {
                        let extra = (target - p.started) as u64 * WARM_BYTES_PER_WORKER;
                        assert!(p.started as u64 * PHYS_PER_WORKER + extra + RESUME_BYTES <= free * GIB);
                    }
                }
            }
        }
    }

    #[test]
    fn a_warm_start_leaves_asked_capped_recovering_and_ended_pools_alone() {
        let free = 100 * GIB;
        let target = |p: Pool| p.warm_target(true, 0, Some(free));
        for n in [1, 4, 32] {
            assert_eq!(target(warm_pool(32, 127, Some(n), false, false, free)), n);
            assert_eq!(target(warm_pool(32, 127, Some(n), true, false, free)), n);
        }
        // AMD stays at its cap, and under it where RAM set a lower count.
        assert_eq!(target(warm_pool(32, 127, None, true, false, free)), 8);
        assert_eq!(target(warm_pool(32, 15, None, true, false, free)), 4);
        assert_eq!(target(warm_pool(16, 31, None, false, true, free)), 8);

        let p = warm_pool(16, 31, None, false, false, free);
        assert_eq!(p.warm_target(true, 0, Some(free)), 16);
        assert_eq!(p.warm_target(false, 0, Some(free)), 8, "the startup phase is over");
        assert_eq!(p.warm_target(true, WARM_UNCACHED_LIMIT + 1, Some(free)), 8, "already compiling");
        for started in [0, 7] {
            let partial = Pool { started, ..p };
            assert_eq!(partial.warm_target(true, 0, Some(free)), started, "a spawn failed");
        }
    }

    #[test]
    fn warm_start_workers_are_added_once_in_either_order() {
        let pool = warm_pool(16, 31, None, false, false, 20 * GIB);
        let mut warm = WarmStart::new();
        assert_eq!(warm.pool_started(pool), None, "no manifest with entries");
        assert_eq!(warm.manifest_loaded(), Some(pool));
        assert_eq!(warm.manifest_loaded(), None);
        let mut warm = WarmStart::new();
        assert_eq!(warm.manifest_loaded(), None);
        assert_eq!(warm.pool_started(pool), Some(pool));
        assert_eq!(warm.manifest_loaded(), None);

        for _ in 0..200 {
            let warm = Mutex::new(WarmStart::new());
            let together = std::sync::Barrier::new(2);
            let added = std::thread::scope(|s| {
                let workers = s.spawn(|| {
                    together.wait();
                    warm.lock().unwrap().pool_started(pool).is_some()
                });
                together.wait();
                let manifest = warm.lock().unwrap().manifest_loaded().is_some();
                usize::from(manifest) + usize::from(workers.join().unwrap())
            });
            assert_eq!(added, 1);
        }
    }

    #[test]
    fn warm_start_workers_leave_a_cold_cache_and_the_finished_startup() {
        let pool = warm_pool(16, 31, None, false, false, 20 * GIB);
        let extras = pool.started..pool.warm_target(true, 0, Some(20 * GIB));
        assert_eq!(extras, 8..16);

        // A few new pipelines are normal. One refused round is not.
        let mut queue = Queue::new();
        queue.compiling.extend([(0, 10), (8, 11)]);
        assert!(!queue.retire_warm_worker(8, 0));
        assert!(!queue.retire_warm_worker(8, WARM_UNCACHED_LIMIT));
        assert_eq!(queue.compiling.len(), 2);
        assert!((WARM_UNCACHED_LIMIT as usize) < extras.end, "the first refused round is enough");
        for worker in extras.clone() {
            assert!(queue.retire_warm_worker(worker, WARM_UNCACHED_LIMIT + 1));
        }
        assert_eq!(queue.compiling, [(0, 10)], "shaders of a worker that left are free again");

        // Low memory pauses them with the rest, and the hold ending or the
        // render-phase fence retires them but not the planned pool.
        let job = Arc::new(Pending::new(Vec::new(), None));
        queue.push(&job, QUEUED);
        assert!(queue.pause_for_memory(8, || Some((20 * GIB, COMMIT_LOW_BYTES - 1))));
        for worker in extras.clone() {
            assert!(!queue.retire_worker(worker, &pool.plan, true));
            assert!(queue.retire_worker(worker, &pool.plan, false));
        }
        queue.end_phase(true);
        for worker in 0..extras.end {
            assert_eq!(queue.retire_worker(worker, &pool.plan, true), extras.contains(&worker));
        }
    }

    #[test]
    fn a_warm_start_worker_thread_ends_when_the_startup_is_over() {
        // No startup is active in the tests: the case of a hold that ends
        // between the check and the spawn.
        assert!(!startup_active());
        let slots = PIPELINE_WORKER_SLOTS.get_or_init(|| (0..24).map(|_| WorkerSlot::new()).collect());
        let plan = WorkerPlan { steady: 1, initial: 1, spawn: 1 };
        for i in 1..slots.len() {
            spawn_worker(i, plan, false).expect("a thread").join().unwrap();
        }
    }

    #[test]
    fn worker_counts_scale_with_cpu_and_ram() {
        // 16 GB PCs cap at 4 workers even on high-core CPUs.
        assert_eq!(default_workers_for(16, Some(15)), 4);
        assert_eq!(hold_workers_for(16, Some(15)), 4);
        // 32 GB, 12-thread PC: capped at 8 workers (both steady and hold) to avoid RAM exhaustion (#239).
        assert_eq!(default_workers_for(12, Some(31)), 8);
        assert_eq!(hold_workers_for(12, Some(31)), 8);
        // 64 GB, 16-thread PC: 12 steady, 16 during startup menu hold.
        assert_eq!(default_workers_for(16, Some(63)), 12);
        assert_eq!(hold_workers_for(16, Some(63)), 16);
        // 128 GB, 32-thread PC: 24 steady and 24 hold.
        assert_eq!(default_workers_for(32, Some(127)), 24);
        assert_eq!(hold_workers_for(32, Some(127)), 24);
        // Burst workers only exit once menu hold ends.
        assert!(!leaves(15, 12, true));
        assert!(leaves(15, 12, false));
        assert!(!leaves(11, 12, false));
    }

    #[test]
    fn drawn_samples_do_not_allow_unseen_preloads_below_their_floor() {
        for headroom in [(3 * GIB, 8 * GIB), (8 * GIB, 3 * GIB)] {
            let checks = PreloadChecks::new();
            let allow = |tier| {
                let floor = preload_floor_for(PreloadNoDepthMode::Auto, tier).unwrap();
                checks.allows(tier, floor, || Some(headroom))
            };
            // With one shared counter only the drawn requests would sample.
            for _ in 0..2 {
                assert!(allow(TIER_DRAWN));
                for _ in 0..31 {
                    assert!(!allow(TIER_NO_DEPTH_SHADOW));
                }
            }
        }
    }

    #[test]
    fn preload_samples_are_shared_by_unseen_tiers_and_expire_after_32_admissions() {
        let checks = PreloadChecks::new();
        let floor = PRELOAD_UNSEEN_FLOOR_BYTES;
        assert!(checks.allows(TIER_NO_DEPTH_SHADOW, floor, || Some((floor, floor))));
        for _ in 1..32 {
            assert!(checks.allows(TIER_NO_DEPTH_OTHER, floor, || panic!("sampled too early")));
        }
        assert!(!checks.allows(TIER_NO_DEPTH_OTHER, floor, || Some((floor, floor - 1))));
        assert!(!checks.allows(TIER_NO_DEPTH_SHADOW, floor, || panic!("group already stopped")));
        assert!(checks.allows(TIER_DRAWN, PRELOAD_DRAWN_FLOOR_BYTES, || None));
    }

    #[test]
    fn pressure_trim_resamples_drawn_without_reopening_an_unsafe_interval() {
        let checks = PreloadChecks::new();
        let floor = PRELOAD_DRAWN_FLOOR_BYTES;
        assert!(checks.allows(TIER_NO_DEPTH_OTHER, PRELOAD_UNSEEN_FLOOR_BYTES, || None));
        assert!(!checks.allows(TIER_DRAWN, floor, || Some((8 * GIB, 1646 << 20))));
        checks.resample_drawn();
        assert!(!checks.allows(TIER_DRAWN, floor, || Some((8 * GIB, floor))));
        checks.resample_drawn();
        assert!(!checks.allows(TIER_DRAWN, floor, || Some((floor - 1, 8 * GIB))));
        checks.resample_drawn();
        assert!(checks.allows(TIER_DRAWN, floor, || Some((8 * GIB, floor + PRELOAD_RECOVERY_MARGIN))));
        assert!(checks.allows(TIER_NO_DEPTH_OTHER, PRELOAD_UNSEEN_FLOOR_BYTES, || panic!("unrelated tier")));
    }

    #[test]
    fn pressure_trim_invalidates_a_sample_taken_before_it_started() {
        let checks = PreloadChecks::new();
        let floor = PRELOAD_DRAWN_FLOOR_BYTES;
        let sampled = std::cell::Cell::new(false);
        assert!(checks.allows(TIER_DRAWN, floor, || {
            if !sampled.replace(true) {
                checks.resample_drawn();
                Some((8 * GIB, GIB))
            } else {
                Some((8 * GIB, 8 * GIB))
            }
        }));
        assert!(sampled.get());
    }

    #[test]
    fn late_preload_sample_cannot_restart_a_paused_group() {
        let checks = PreloadChecks::new();
        let floor = PRELOAD_DRAWN_FLOOR_BYTES;
        // A second worker finishes its check while the first is still sampling.
        assert!(!checks.allows(TIER_DRAWN, floor, || {
            assert!(!checks.allows(TIER_DRAWN, floor, || Some((0, 0))));
            Some((8 * GIB, 8 * GIB))
        }));
        assert!(!checks.allows(TIER_DRAWN, floor, || panic!("group already stopped")));
    }

    #[test]
    fn render_phase_batch_can_use_unspent_trim_grace_after_the_menu_drains() {
        let scope = PhasePreloads::default();
        let mut queue = Queue::new();
        let drawn = Arc::new(Pending::new(Vec::new(), None));
        drawn.mark_preload_drawn();
        let floor = PRELOAD_DRAWN_FLOOR_BYTES;
        let start = Instant::now();
        assert!(scope.enabled(true));
        assert_eq!(queue.preload_delay(floor, start, || panic!("empty menu queue")), None);
        assert!(!scope.enabled(false));
        scope.during(|| {
            // The title is constructing the batch. Both HOLD and AT_PHASES
            // are clear as the worker tries to claim its first drawn job.
            assert_eq!(queue.push(&drawn, QUEUED), Some(true));
            assert!(scope.enabled(false));
            let later = start + Duration::from_secs(17);
            let low = || Some((37565 << 20, 1670 << 20));
            assert_eq!(queue.preload_delay(floor, later, low), Some(Duration::from_millis(100)));
            assert_eq!(drawn.queue_state.load(Ordering::Relaxed), QUEUED);
            // The host wait starts after construction. No new deadline.
            assert!(scope.enabled(true));
            assert_eq!(queue.preload_delay(floor, later + Duration::from_secs(2), || Some((8 * GIB, 3 * GIB))), None);
            assert!(Arc::ptr_eq(&queue.pop(0).unwrap(), &drawn));
        });
        assert!(!scope.enabled(false));
    }

    #[test]
    fn phase_preloads_do_not_leak_out_of_nested_construction() {
        let scope = PhasePreloads::default();
        let result = scope.during(|| {
            scope.during(|| assert!(scope.enabled(false)));
            assert!(scope.enabled(false));
            42
        });
        assert_eq!(result, 42);
        assert!(!scope.enabled(false));
    }

    #[test]
    fn drawn_preloads_wait_once_and_promote_on_request() {
        let mut queue = Queue::new();
        let p = Arc::new(Pending::new(Vec::new(), None));
        p.mark_preload_drawn();
        assert_eq!(queue.push(&p, QUEUED), Some(true));
        let start = Instant::now();
        let floor = PRELOAD_DRAWN_FLOOR_BYTES;
        let low = || Some((8 * GIB, 854 << 20));
        assert_eq!(queue.preload_delay(floor, start, || Some((GIB, 8 * GIB))), None);
        assert_eq!(queue.preload_delay(floor, start, || None), None);
        assert_eq!(queue.preload_deadline, None);
        assert_eq!(queue.preload_delay(floor, start, low), Some(Duration::from_millis(100)));
        assert_eq!(p.queue_state.load(Ordering::Relaxed), QUEUED);
        let later = start + Duration::from_millis(2450);
        assert_eq!(queue.preload_delay(floor, later, low), Some(Duration::from_millis(50)));
        assert_eq!(queue.push(&p, REQUESTED), Some(false));
        assert_eq!(queue.preload_delay(floor, later, || panic!("requested")), None);
        assert!(Arc::ptr_eq(&queue.pop(0).unwrap(), &p));
        assert_eq!(queue.preload_delay(floor, start + Duration::from_secs(3), low), None);
    }

    #[test]
    fn preload_grace_does_not_hold_compute_or_renew_on_another_dip() {
        let mut queue = Queue::new();
        let start = Instant::now();
        let floor = PRELOAD_DRAWN_FLOOR_BYTES;
        let p = Arc::new(Pending::new(Vec::new(), None));
        p.queue_state.store(QUEUED, Ordering::Relaxed);
        queue.preload_drawn.push_back(p.clone());
        queue.compute_queued.push_back(p);
        assert_eq!(queue.preload_delay(floor, start, || panic!("compute first")), None);
        queue.compute_queued.clear();
        let low = || Some((8 * GIB, GIB));
        assert!(queue.preload_delay(floor, start, low).is_some());
        let after = start + Duration::from_secs(1);
        assert!(queue.preload_delay(floor, after, || Some((8 * GIB, 2294 << 20))).is_some());
        assert_eq!(queue.preload_delay(floor, after, || Some((8 * GIB, 3 * GIB))), None);
        assert_eq!(queue.preload_delay(floor, start + Duration::from_secs(3), low), None);
    }

    #[test]
    fn stale_priority_entries_do_not_force_a_drawn_preload_through_the_floor() {
        let mut queue = Queue::new();
        let old = Arc::new(Pending::new(Vec::new(), None));
        old.queue_state.store(MAKING, Ordering::Relaxed);
        queue.requested.push_back(old.clone());
        queue.compute_queued.push_back(old.clone());
        queue.preload_drawn.push_back(old);
        let drawn = Arc::new(Pending::new(Vec::new(), None));
        drawn.mark_preload_drawn();
        assert_eq!(queue.push(&drawn, QUEUED), Some(true));
        let now = Instant::now();
        let delay = queue.preload_delay(PRELOAD_DRAWN_FLOOR_BYTES, now, || Some((8 * GIB, GIB)));
        assert!(delay.is_some());
        assert!(queue.requested.is_empty() && queue.compute_queued.is_empty());
        assert_eq!(queue.preload_drawn.len(), 1);
        assert_eq!(drawn.queue_state.load(Ordering::Relaxed), QUEUED);
    }

    #[test]
    fn paused_preloads_require_fresh_physical_and_commit_margin_to_resume() {
        let checks = PreloadChecks::new();
        let floor = PRELOAD_DRAWN_FLOOR_BYTES;
        let resume = floor + PRELOAD_RECOVERY_MARGIN;
        for headroom in [Some((8 * GIB, GIB)), None, Some((resume - 1, 8 * GIB)), Some((8 * GIB, resume - 1))] {
            assert!(!checks.allows(TIER_DRAWN, floor, || headroom));
            for _ in 1..32 {
                assert!(!checks.allows(TIER_DRAWN, floor, || panic!("early resample")));
            }
        }
        assert!(checks.allows(TIER_DRAWN, floor, || Some((resume, resume))));
        assert!(checks.allows(TIER_DRAWN, floor, || panic!("recovered")));
    }

    #[test]
    fn delayed_sample_is_retried_after_another_full_interval() {
        let checks = PreloadChecks::new();
        let floor = PRELOAD_DRAWN_FLOOR_BYTES;
        let first = std::cell::Cell::new(true);
        assert!(!checks.allows(TIER_DRAWN, floor, || {
            if first.replace(false) {
                // Other workers fill one interval before this sample returns.
                for _ in 0..32 {
                    assert!(checks.allows(TIER_DRAWN, floor, || Some((floor, floor))));
                }
                Some((floor, floor))
            } else {
                Some((floor - 1, floor))
            }
        }));
    }

    #[test]
    fn auto_screen_preloads_are_bounded_and_distinct_from_draw_history() {
        let mut state = GraphicsState::default();
        state.targets.NumRenderTargets = 1;
        let state = Arc::new(state);
        let pass = |stage| Arc::new(Pending::new(
            vec![test_shader(stage, "0123456789abcdef"), test_shader("pixel", "fedcba9876543210")],
            Some(state.clone()),
        ));
        let screen = pass("vertex");
        let mesh = pass("mesh");
        assert_eq!(screen.preload_tier(), TIER_NO_DEPTH_OTHER);
        assert_eq!(mesh.preload_tier(), TIER_NO_DEPTH_OTHER);
        assert!(screen.screen_pass());
        assert!(!mesh.screen_pass());
        assert!(!Pending::quad_of(&screen).screen_pass());
        let mut queue = Queue::new();
        queue.push(&mesh, QUEUED);
        queue.push(&screen, QUEUED);
        assert!(Arc::ptr_eq(&queue.pop(0).unwrap(), &screen));
        let count = AtomicUsize::new(SCREEN_LIMIT - 1);
        assert!(reserve_screen_pass(&count));
        assert!(!reserve_screen_pass(&count));
        assert_eq!(count.load(Ordering::Relaxed), SCREEN_LIMIT);
        mesh.mark_preload_drawn();
        assert_eq!(mesh.preload_tier(), TIER_DRAWN);
    }

    #[test]
    fn preload_no_depth_mode_parsing_and_ram_floors() {
        assert_eq!(parse_preload_no_depth_mode(None, false), PreloadNoDepthMode::Auto);
        assert_eq!(parse_preload_no_depth_mode(None, true), PreloadNoDepthMode::Drawn);
        assert_eq!(parse_preload_no_depth_mode(Some("all"), true), PreloadNoDepthMode::All);
        assert_eq!(parse_preload_no_depth_mode(Some("force"), false), PreloadNoDepthMode::Force);
        assert_eq!(parse_preload_no_depth_mode(Some("shadows"), false), PreloadNoDepthMode::Auto);
        assert_eq!(parse_preload_no_depth_mode(Some("drawn"), false), PreloadNoDepthMode::Drawn);
        assert_eq!(parse_preload_no_depth_mode(Some("0"), false), PreloadNoDepthMode::Off);
        assert_eq!(parse_preload_no_depth_mode(Some("off"), false), PreloadNoDepthMode::Off);

        // Auto preloads drawn, shadows and selected screen passes.
        assert_eq!(preload_floor_for(PreloadNoDepthMode::Auto, TIER_NONE), None);
        assert_eq!(
            preload_floor_for(PreloadNoDepthMode::Auto, TIER_DRAWN),
            Some(PRELOAD_DRAWN_FLOOR_BYTES)
        );
        assert_eq!(
            preload_floor_for(PreloadNoDepthMode::Auto, TIER_NO_DEPTH_SHADOW),
            Some(PRELOAD_UNSEEN_FLOOR_BYTES)
        );
        assert_eq!(preload_floor_for(PreloadNoDepthMode::Auto, TIER_NO_DEPTH_OTHER), Some(6 * GIB));
        assert!(headroom_allows_preload(Some((6 * GIB, 6 * GIB)), SCREEN_FLOOR_BYTES));
        assert!(!headroom_allows_preload(Some((6 * GIB - 1, 8 * GIB)), SCREEN_FLOOR_BYTES));
        assert!(!headroom_allows_preload(Some((8 * GIB, 6 * GIB - 1)), SCREEN_FLOOR_BYTES));

        // All includes TIER_NO_DEPTH_OTHER at 4 GiB floor; Force lowers floor to 1.5 GiB.
        assert_eq!(
            preload_floor_for(PreloadNoDepthMode::All, TIER_NO_DEPTH_OTHER),
            Some(PRELOAD_UNSEEN_FLOOR_BYTES)
        );
        assert_eq!(
            preload_floor_for(PreloadNoDepthMode::Force, TIER_NO_DEPTH_OTHER),
            Some(PRELOAD_ALL_FLOOR_BYTES)
        );

        // Drawn skips both unseen tiers; Off skips all.
        assert_eq!(preload_floor_for(PreloadNoDepthMode::Drawn, TIER_NO_DEPTH_SHADOW), None);
        assert!(preload_floor_for(PreloadNoDepthMode::Drawn, TIER_DRAWN).is_some());
        assert_eq!(preload_floor_for(PreloadNoDepthMode::Off, TIER_DRAWN), None);

        // RAM headroom check enforces both commit and physical free RAM floors.
        assert!(headroom_allows_preload(Some((8 * GIB, 8 * GIB)), PRELOAD_UNSEEN_FLOOR_BYTES));
        assert!(!headroom_allows_preload(Some((3 * GIB, 8 * GIB)), PRELOAD_UNSEEN_FLOOR_BYTES));
        assert!(!headroom_allows_preload(Some((8 * GIB, 3 * GIB)), PRELOAD_UNSEEN_FLOOR_BYTES));
        assert!(headroom_allows_preload(None, PRELOAD_UNSEEN_FLOOR_BYTES));
    }
}

/// Wave 6H: the budgeted wait (`crate::viking_drop`), the in-play worker
/// cap, `boost_maker` and the cold book's slot and sweep.
#[cfg(test)]
mod wave6h_tests {
    use super::tests::test_shader;
    use super::*;

    fn named(stage: &'static str, hash: &str, container: &[u8]) -> Arc<Shader> {
        let mut shader = test_shader(stage, hash);
        Arc::get_mut(&mut shader).unwrap().container = container.to_vec();
        shader
    }

    #[test]
    fn hold_orders_existing_and_new_jobs_by_largest_stage_with_stable_ties() {
        let pending = |size| Arc::new(Pending::new(vec![named("compute", "test", &vec![0; size])], None));
        let [a, b, c, d] = [2, 5, 5, 9].map(pending);
        let mut q = Queue::new();
        q.push(&a, QUEUED);
        q.push(&b, QUEUED);
        q.order_for_hold();
        q.holding = true;
        q.push(&c, QUEUED);
        q.push(&d, QUEUED);
        for expected in [&d, &b, &c, &a] {
            assert!(Arc::ptr_eq(&q.pop(0).unwrap(), expected));
        }
    }

    #[test]
    fn the_budgeted_wait_is_for_non_blocking_graphics_in_play_only() {
        assert!(viking_applies(false, false, false, true, || false));
        // A quad mask variant has its base drawn meanwhile.
        assert!(!viking_applies(true, false, false, true, || false));
        // Past its grace a pipeline is waited for in full.
        assert!(!viking_applies(false, true, false, true, || false));
        // LARP_WAIT_PIPELINES=1 waits for every pipeline.
        assert!(!viking_applies(false, false, true, true, || false));
        // Before gameplay (a load's one-time setup draws) nothing is left out.
        assert!(!viking_applies(false, false, false, false, || false));
        // Compute, bakes, the culling chain, shadows and depth-only passes.
        assert!(!viking_applies(false, false, false, true, || true));
        // The shaders' names are read last, and only if all else allows.
        let asked = std::cell::Cell::new(false);
        assert!(!viking_applies(false, true, false, true, || {
            asked.set(true);
            false
        }));
        assert!(!asked.get());
    }

    #[test]
    fn the_wait_budget_is_whole_milliseconds_above_zero() {
        assert_eq!(parse_wait_budget(None), None);
        assert_eq!(parse_wait_budget(Some("0")), None);
        assert_eq!(parse_wait_budget(Some("x")), None);
        assert_eq!(parse_wait_budget(Some(" 1 ")), Some(Duration::from_millis(1)));
        assert_eq!(parse_wait_budget(Some("16")), Some(Duration::from_millis(16)));
    }

    #[test]
    fn lasting_culling_and_shadow_pipelines_block_their_draws() {
        let compute = Pending::new(vec![test_shader("compute", "0123456789abcdef")], None);
        assert!(compute.blocks_draw());
        let mut cull = test_shader("pixel", "0123456789abcdef");
        Arc::get_mut(&mut cull).unwrap().cull = true;
        assert!(Pending::new(vec![cull], None).blocks_draw());
        let effect = Pending::new(
            vec![
                named("vertex", "00000000000000a1", b"g:VS_MuzzleFlash_0123abcd_Wrapped"),
                named("pixel", "00000000000000a2", b"g:PS_MuzzleFlash_0123abcd_Wrapped"),
            ],
            None,
        );
        assert!(!effect.blocks_draw());
        assert_eq!(effect.shadow.load(Ordering::Relaxed), NO);
        let shadow = Pending::new(
            vec![
                named("vertex", "00000000000000b1", b"g:VS_CascadeShadow_0123abcd_Wrapped"),
                named("pixel", "00000000000000b2", b"g:PS_Opaque_0123abcd_Wrapped"),
            ],
            None,
        );
        assert_eq!(shadow.blocks_draw(), crate::cullfirst::shadow_wait());
        if crate::cullfirst::shadow_wait() {
            assert_eq!(shadow.shadow.load(Ordering::Relaxed), YES);
        }
    }

    #[test]
    fn lasting_work_waits_long_and_an_effect_does_not() {
        assert_eq!(parse_lasting_wait(None), Duration::from_secs(LASTING_WAIT_S));
        assert_eq!(parse_lasting_wait(Some("x")), Duration::from_secs(LASTING_WAIT_S));
        assert_eq!(parse_lasting_wait(Some(" 30 ")), Duration::from_secs(30));
        assert_eq!(parse_lasting_wait(Some("0")), Duration::ZERO);
        let limit = |stage, name: &[u8]| {
            let p = Pending::new(vec![named(stage, "00000000000000d1", name)], None);
            worker_wait_limit(&p, false)
        };
        let short = Duration::from_secs(4);
        assert_eq!(limit("pixel", b"g:PS_MuzzleFlash_0123abcd_Wrapped"), Some(short));
        // (The variable is not set in a test run: the default.)
        if std::env::var_os("LARP_LASTING_WAIT_S").is_none() {
            assert_eq!(lasting_wait(), Duration::from_secs(LASTING_WAIT_S));
        }
        assert_eq!(limit("compute", b"g:CS_HairSetup_0123abcd_Wrapped"), Some(lasting_wait().max(Duration::from_secs(10))));
        let shadow = if crate::cullfirst::shadow_wait() { lasting_wait().max(short) } else { short };
        assert_eq!(limit("vertex", b"g:VS_CascadeShadow_0123abcd_Wrapped"), Some(shadow));
    }

    #[test]
    fn a_waited_for_pipeline_is_made_before_those_asked_for_earlier() {
        // [`bump`] on a queue of its own: the front, and only once.
        let mut queue = Queue::new();
        let asked: Vec<_> = (0..3).map(|_| Arc::new(Pending::new(Vec::new(), None))).collect();
        for p in &asked {
            assert_eq!(queue.push(p, REQUESTED), Some(true));
        }
        queue.bump(&asked[2]);
        for want in [2, 0, 1] {
            assert!(Arc::ptr_eq(&queue.pop_requested(0).unwrap(), &asked[want]));
        }
        assert!(queue.pop_requested(0).is_none());
        // One a worker has taken already is not queued again.
        queue.bump(&asked[2]);
        assert!(queue.pop_requested(0).is_none());
    }

    #[test]
    fn a_missing_effect_waits_its_frame_budget_then_is_left_to_the_workers() {
        let p = Arc::new(Pending::new(vec![test_shader("pixel", "00000000000000c1")], None));
        p.queue_state.store(REQUESTED, Ordering::Relaxed);
        let frame = (1 << 40) + 1;
        let budget = Duration::from_millis(20);
        let started = Instant::now();
        wait_budgeted(&p, frame, budget);
        assert!(started.elapsed() >= budget);
        // Never made on the title's thread: the worker keeps its claim.
        assert_eq!(p.queue_state.load(Ordering::Relaxed), REQUESTED);
        assert!(p.made.get().is_none());
        // The frame's budget is one for all draws: spent, the next returns at once.
        let again = Instant::now();
        wait_budgeted(&p, frame, budget);
        assert!(again.elapsed() < budget);
        // A worker publishing within the next frame's budget ends the wait early.
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(5));
                assert!(p.made.set(None).is_ok());
                std::sync::atomic::fence(Ordering::SeqCst);
                notify_done();
            });
            let started = Instant::now();
            wait_budgeted(&p, frame + 1, Duration::from_secs(5));
            assert!(started.elapsed() < Duration::from_secs(4));
        });
        assert!(p.made.get().is_some());
    }

    #[test]
    fn in_play_two_workers_make_pipelines_after_120_presents() {
        assert_eq!(in_play_worker_cap(None), Some(2));
        assert_eq!(in_play_worker_cap(Some("x")), Some(2));
        assert_eq!(in_play_worker_cap(Some(" 0 ")), None);
        assert_eq!(in_play_worker_cap(Some(" 3 ")), Some(3));
        assert!(!in_play(false, IN_PLAY_AFTER_PRESENTS - 1));
        assert!(in_play(false, IN_PLAY_AFTER_PRESENTS));
        // The menu hold and render-phase waits keep every worker.
        assert!(!in_play(true, 10_000));

        let world = (4, 5);
        assert_eq!(capped_for_play(world, Some(2), true), (2, 2));
        assert_eq!(capped_for_play(world, Some(2), false), world);
        assert_eq!(capped_for_play(world, None, true), world);
        assert_eq!(capped_for_play((1, 2), Some(2), true), (1, 2));
        // The menu and loading screens keep every worker; the drawn world is capped.
        assert!(!play_capped(false, 50_000));
        assert!(!play_capped(true, 14));
        assert!(!play_capped(true, WORLD_DRAWS_PER_FRAME - 1));
        assert!(play_capped(true, WORLD_DRAWS_PER_FRAME));
        // Workers past the cap sleep in play, for queued and asked-for work alike.
        let (cap, req) = capped_for_play(world, Some(2), true);
        let lanes: Vec<_> = (0..5).map(|w| Work::for_worker(w, cap, req, false)).collect();
        assert!(lanes[..2].iter().all(|&w| w == Work::Any));
        assert!(lanes[2..].iter().all(|&w| w == Work::Parked));
        // A bulk build (startup, render phases) uses them all.
        assert!((0..5).all(|w| Work::for_worker(w, cap, req, true) == Work::Any));
    }

    #[test]
    fn boost_maker_lends_normal_priority_to_the_maker_in_play_only() {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority};
        std::thread::spawn(|| {
            // SAFETY: querying this test thread synchronously.
            let priority = || unsafe { GetThreadPriority(GetCurrentThread()) };
            let slots = [WorkerSlot::new(), WorkerSlot::new()];
            let _registered = slots[1].register_current_thread();
            let mut current = Some(false);
            assert!(set_compile_priority(-1));
            let p = Arc::new(Pending::new(Vec::new(), None));
            let mut queue = Queue::new();
            queue.push(&p, QUEUED);
            let p = queue.pop(1).unwrap();
            let mut guard = PipelineOwnerGuard::begin(p.clone(), &slots[1], 1, false, &mut current);
            guard.prepare();
            assert_eq!(priority(), -1);
            // During a bulk build nothing is lent (the workers run normal there).
            std::thread::scope(|s| {
                s.spawn(|| boost_maker_with(&p, Some(&slots), true)).join().unwrap();
            });
            assert_eq!(priority(), -1);
            // No workers: nothing to lend to.
            boost_maker_with(&p, None, false);
            assert_eq!(priority(), -1);
            // In play, a title thread asking lends the maker normal priority.
            std::thread::scope(|s| {
                s.spawn(|| boost_maker_with(&p, Some(&slots), false)).join().unwrap();
            });
            assert_eq!(priority(), BOOST_MAKER_LEVEL);
            // Once per job: a second ask changes nothing.
            std::thread::scope(|s| {
                s.spawn(|| boost_maker_with(&p, Some(&slots), false)).join().unwrap();
            });
            assert_eq!(priority(), BOOST_MAKER_LEVEL);
            // The job's end gives the worker its gameplay priority back.
            drop(guard);
            assert_eq!(priority(), -1);
            assert_eq!(p.owner.load(Ordering::Acquire), 0);
            // A later ask finds no owner and lends nothing.
            boost_maker_with(&p, Some(&slots), false);
            assert_eq!(priority(), -1);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn the_slot_is_set_once_until_taken_and_lends_what_it_holds() {
        let slot = Slot::<Option<String>>::new();
        assert!(slot.get().is_none());
        assert!(slot.take_if(|_| true).is_none());
        assert!(slot.set(Some("first".into())).is_ok());
        assert_eq!(slot.set(Some("second".into())), Err(Some("second".into())));
        let lent = slot.get().unwrap().as_deref().unwrap();
        assert!(slot.take_if(|_| false).is_none());
        let taken = slot.take_if(Option::is_some).unwrap();
        // What was lent stays valid while the taker keeps the box.
        assert_eq!(lent, "first");
        assert!(slot.get().is_none());
        assert!(slot.set(Some("again".into())).is_ok());
        assert_eq!(slot.get().unwrap().as_deref(), Some("again"));
        drop(taken);
        // A refusal is the answer and is never taken as cold.
        let refused = Slot::<Option<String>>::new();
        assert!(refused.set(None).is_ok());
        assert!(refused.take_if(Option::is_some).is_none());
        assert!(matches!(refused.get(), Some(None)));
    }

    #[test]
    fn a_cold_pipeline_is_let_go_and_made_again_at_its_next_draw() {
        use super::super::created::cold::{Cold, SWEEP_MOST};
        const MINUTE_US: u64 = 60_000_000;
        let after = 5 * MINUTE_US;
        let keys = ["0123456789abcdef0123456789abcdef", "fedcba9876543210fedcba9876543210", "00112233445566778899aabbccddeeff"];
        let slots: Vec<Slot<Option<String>>> = (0..3).map(|_| Slot::new()).collect();
        let states: Vec<AtomicU8> = (0..3).map(|_| AtomicU8::new(MAKING)).collect();
        let mut last = [0u64; 3];
        let mut cold = Cold::default();
        for (i, slot) in slots.iter().enumerate() {
            assert!(slot.set(Some(format!("pso {i}"))).is_ok());
            cold.made(keys[i], i, 0);
        }
        // 0: a cutscene's, never drawn again; 1: a street's, drawn just now;
        // 2: an interior's, drawn 6 minutes ago.
        let now = 20 * MINUTE_US;
        last[1] = now - MINUTE_US;
        last[2] = now - 6 * MINUTE_US;
        for (i, &at) in last.iter().enumerate() {
            cold.drawn(keys[i], at);
        }
        // Level 0 (a 16 GB card, no pressure): nothing is looked at.
        assert_eq!(cold.sweep(now, after, SWEEP_MOST, false, |_| unreachable!()), 0);
        let mut chosen = Vec::new();
        assert_eq!(cold.sweep(now, after, SWEEP_MOST, true, |i| chosen.push(i)), 2);
        chosen.sort_unstable();
        assert_eq!(chosen, [0, 2]);
        assert!(chosen.len() <= SWEEP_MOST);
        // Pipeline 2 was drawn again between the sweep's choice and the let-go.
        last[2] = now;
        // A recording still holds what the slot lent it before the let-go.
        let lent = slots[0].get().unwrap().as_deref().unwrap();
        let mut held = Vec::new();
        for &i in &chosen {
            if let Some(taken) = evict_slot(&slots[i], &states[i], last[i], now, after) {
                held.push(taken);
            }
        }
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].as_deref(), Some("pso 0"));
        // Kept (LIMBO): the borrow is still good.
        assert_eq!(lent, "pso 0");
        assert!(slots[0].get().is_none());
        assert_eq!(states[0].load(Ordering::Relaxed), NOT_QUEUED);
        // The hot one is untouched.
        assert_eq!(slots[1].get().unwrap().as_deref(), Some("pso 1"));
        assert_eq!(slots[2].get().unwrap().as_deref(), Some("pso 2"));
        assert_eq!(states[2].load(Ordering::Relaxed), MAKING);
        // Its next draw finds it not queued: a first ask's start queues it
        // and a worker makes it again from its blob into the same slot.
        assert!(ask_again(false, true, states[0].load(Ordering::Relaxed)));
        states[0].store(MAKING, Ordering::Relaxed);
        assert!(slots[0].set(Some("pso 0 again".into())).is_ok());
        assert!(cold.made(keys[0], 0, now).is_none());
        assert_eq!(slots[0].get().unwrap().as_deref(), Some("pso 0 again"));
        // Not again for the cold age.
        assert!(evict_slot(&slots[0], &states[0], now, now + after, after).is_none());
        assert!(evict_slot(&slots[0], &states[0], now, now + after + 1, after).is_some());
        drop(held);
    }

    #[test]
    fn only_a_retained_made_pipeline_is_let_go() {
        let after = super::super::created::cold::COLD_AFTER_S * 1_000_000;
        for state in [NOT_QUEUED, QUEUED, REQUESTED] {
            let slot = Slot::new();
            assert!(slot.set(Some(1u8)).is_ok());
            let state = AtomicU8::new(state);
            assert!(evict_slot(&slot, &state, 0, after + 1, after).is_none());
            assert!(slot.get().is_some());
        }
        let refused = Slot::<Option<u8>>::new();
        assert!(refused.set(None).is_ok());
        assert!(evict_slot(&refused, &AtomicU8::new(MAKING), 0, after + 1, after).is_none());
        let empty = Slot::<Option<u8>>::new();
        assert!(evict_slot(&empty, &AtomicU8::new(MAKING), 0, after + 1, after).is_none());
    }

    fn tracked_in_the_book(p: &Arc<Pending>) -> usize {
        let held = COLD.lock().unwrap_or_else(|e| e.into_inner());
        held.as_ref().map_or(0, |b| b.tracked.iter().filter(|q| Arc::ptr_eq(p, q)).count())
    }

    #[test]
    fn compute_and_the_culling_chain_never_enter_the_cold_book() {
        let compute = Arc::new(Pending::new(vec![test_shader("compute", "0123456789abcdef")], None));
        let mut cull = test_shader("pixel", "0123456789abcdef");
        Arc::get_mut(&mut cull).unwrap().cull = true;
        let culls = Arc::new(Pending::new(vec![cull], None));
        for p in [&compute, &culls] {
            assert!(cold_pinned(p));
            // Every bind is told, the first too: it may keep the address.
            assert!(cold_touch(p));
            assert_eq!(p.cold.load(Ordering::Relaxed), COLD_PINNED);
            assert!(cold_touch(p));
            assert_eq!(p.last_us.load(Ordering::Relaxed), 0);
            assert_eq!(tracked_in_the_book(p), 0);
        }
    }

    #[test]
    fn a_preload_enters_the_cold_book_at_its_first_bind_whatever_its_tier() {
        // Drawn in an earlier run or not: never bound, it has nothing on the
        // card, and a sweep does not know it.
        let drawn_tier = Arc::new(Pending::new(vec![test_shader("pixel", "fedcba9876543210")], None));
        drawn_tier.mark_preload_drawn();
        let effect = Arc::new(Pending::new(vec![test_shader("pixel", "0123456789abcdef")], None));
        for p in [&drawn_tier, &effect] {
            assert!(!cold_pinned(p));
            // A worker made it, and did not bind it.
            cold_prebound(p);
            assert_eq!(p.cold.load(Ordering::Relaxed), COLD_UNTRACKED);
            assert_eq!(tracked_in_the_book(p), 0);
            // Its first draw. (Another test's sweep may hold the book.)
            let before = crate::host::now_us();
            while p.cold.load(Ordering::Relaxed) == COLD_UNTRACKED {
                assert!(!cold_touch(p));
            }
            assert_eq!(p.cold.load(Ordering::Relaxed), COLD_TRACKED);
            assert!(p.last_us.load(Ordering::Relaxed) >= before);
            assert!(!cold_touch(p));
            assert_eq!(tracked_in_the_book(p), 1);
        }
        // Bound by the worker that made it (`LARP_PSO_PREBIND`): in it then.
        let prebound = Arc::new(Pending::new(vec![test_shader("pixel", "00112233aabbccdd")], None));
        prebound.last_us.store(7, Ordering::Relaxed);
        cold_prebound(&prebound);
        assert_eq!(prebound.cold.load(Ordering::Relaxed), COLD_TRACKED);
        cold_prebound(&prebound);
        assert_eq!(tracked_in_the_book(&prebound), 1);
    }

    #[test]
    fn only_a_pipeline_never_let_go_keeps_its_address_for_the_next_bind() {
        let compute = Arc::new(Pending::new(vec![test_shader("compute", "aa019efc022798df")], None));
        let graphics = Arc::new(Pending::new(vec![test_shader("pixel", "aa019efc022798d0")], None));
        for (p, kept) in [(&compute, true), (&graphics, false)] {
            assert_eq!(cold_touch(p), kept);
            assert_eq!(cold_touch(p), kept);
        }
    }

    #[test]
    fn a_repeat_ask_takes_the_queue_lock_only_when_it_changes_something() {
        // The first ask always locks: it may race a worker's release.
        for state in [NOT_QUEUED, QUEUED, REQUESTED, MAKING] {
            assert!(ask_again(true, true, state));
            // With no workers the asking thread claims it (`start`).
            assert!(ask_again(false, false, state));
        }
        // Queued in the background, or let go as cold: put ahead.
        assert!(ask_again(false, true, NOT_QUEUED));
        assert!(ask_again(false, true, QUEUED));
        // Already asked for: nothing would change under the lock.
        assert!(!ask_again(false, true, REQUESTED));
        // Being made: no queue or owner lock on repeat draws.
        assert!(!ask_again(false, true, MAKING));
    }

    #[test]
    fn an_empty_cold_book_reads_no_memory_figures() {
        // A book with nothing tracked: the (costly) pressure gate is never
        // asked.
        let tracked = COLD.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|b| !b.tracked.is_empty());
        if !tracked {
            assert_eq!(cold_sweep(u64::MAX, 0, usize::MAX, || unreachable!()), 0);
        }
    }

    #[test]
    fn the_live_count_falls_with_each_pipeline_let_go() {
        let live = live_count();
        let evicted = EVICTED.load(Ordering::Relaxed);
        // A let-go with nothing kept never wraps.
        assert!(live >= KEPT_FOR_DRAWS.load(Ordering::Relaxed).saturating_sub(evicted));
        assert_eq!(evict(&[], 0, 0), 0);
        assert_eq!(EVICTED.load(Ordering::Relaxed), evicted);
    }

    #[test]
    fn let_go_pipelines_wait_in_limbo_past_every_recording() {
        let base = 1 << 50;
        let [a, b] = ["00000000000000c1", "00000000000000c2"]
            .map(|hash| Arc::new(Pending::new(vec![test_shader("pixel", hash)], None)));
        {
            let mut limbo = LIMBO.lock().unwrap_or_else(|e| e.into_inner());
            let let_go = |at_us, p: &Arc<Pending>| Limbo {
                at_us, at_frame: 100, sent: None, held: Box::new(None), p: p.clone(),
            };
            limbo.extend([let_go(base, &a), let_go(base + 1_000_000, &b)]);
        }
        let left = again::left();
        assert_eq!(release_limbo(base + LIMBO_US - 1, 200, 50, 50), 0);
        // Long enough, but the title has not drawn enough frames since.
        assert_eq!(release_limbo(base + LIMBO_US, 100 + LIMBO_FRAMES - 1, 50, 50), 0);
        // And then for the submissions in flight: 50 was the last sent.
        assert_eq!(release_limbo(base + LIMBO_US, 100 + LIMBO_FRAMES, 50, 48), 0);
        assert_eq!(release_limbo(base + LIMBO_US, 100 + LIMBO_FRAMES, 51, 49), 0);
        assert_eq!(again::left(), left, "not made again while the old one lives");
        assert_eq!(release_limbo(base + LIMBO_US, 100 + LIMBO_FRAMES, 53, 50), 1);
        assert_eq!(again::left(), left + 1);
        // The other, with none in flight.
        assert_eq!(release_limbo(base + LIMBO_US + 1_000_000, 200, 53, 53), 1);
        assert_eq!(again::left(), left + 2);
        assert!(LIMBO.lock().unwrap_or_else(|e| e.into_inner()).is_empty());
    }

    #[test]
    fn the_coarse_clock_never_goes_back() {
        let a = coarse_us();
        let b = coarse_us();
        assert!(b >= a);
    }
}
