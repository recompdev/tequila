//! The card's memory as one budget for the whole layer: what the system
//! allows, what the layer aims to stay under, and what each pool may be
//! asked to give up for it.
//!
//! The system accounts a budget of the card's own memory to the process and
//! does not refuse what goes past it: it moves the excess to the PC's
//! memory, the card then reads it from there, and frames take seconds until
//! the device is removed (two release runs on a card with a budget of
//! 7.1 GB, as a Series S: 11.8 and 13.6 GB in use at the removal). Nothing
//! of the title's sizes itself by the host's card (its budgets are constants
//! by console), so the bound is the layer's to keep. `crate::hostmem` is
//! the account of what each pool holds; this module is what is done with it.
//!
//! **The figures.** The system's budget and use ([`figures`]) are asked once
//! a frame and held: every reader in a frame goes by the same figures, and
//! a copy made on a title thread costs no call into the system. The launch
//! may name a lower budget (`larp run --card-budget`, [`ask`]): for a
//! card other programs share, and for a run on a large card that is to
//! behave as a small one.
//!
//! **The target** is the budget less a margin ([`Figures::target`]): the
//! system's budget moves by hundreds of MB while a title runs, and what no
//! pool names (the runtime's and the driver's own) grows with it. The layer
//! aims to keep the use at or under the target.
//!
//! **The classes.** A pool is of one class ([`Class`]), which says what is
//! done with it when the use nears the target, in this order:
//! - a cache is dropped (the kept mip textures, `crate::mips` `Store::trim`;
//!   free space of the layer's heaps);
//! - what can be placed in the PC's memory instead is placed there
//!   ([`may_place`], asked when a copy is made);
//! - the title's own demand is left to the title, which bounds it by its
//!   stream budget: that budget stepped down while the world ran had the
//!   title retry refused loads tens of thousands of times a frame and shed
//!   slowly, so nothing here moves it; the player can ask for coarser
//!   streamed textures (the texture detail, [`ask_texture_drop`]), and the
//!   streaming pressure ([`Pressure`]) thins far textures first while the
//!   pool refuses or the card is past its target, which the title then
//!   streams by its own level choice;
//! - the rest is required and is never refused.
//!
//! What was given up is counted in every build and said with the account's
//! line ([`line`]).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::hostmem::Pool;

pub(crate) mod commit;
pub(crate) mod placeline;
pub(crate) mod trim;

/// Extra space for frame generation allocations outside the current DXGI usage.
pub(crate) static FG_RESERVE: AtomicU64 = AtomicU64::new(0);

/// What may be done with a pool's memory when the use nears the target
/// (module comment), in the order it is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Class {
    /// Held to save work, made again from what the title or the layer still
    /// has: dropped first.
    Cache = 0,
    /// On the card for speed, with a variant in the PC's memory.
    Placeable,
    /// What the title streams, bounded by its own stream budget.
    TitleDemand,
    /// What the title's frame cannot do without.
    Required,
}

/// Every class, in [`Class`]'s order, with its name in the line.
pub(crate) const CLASSES: [(Class, &str); 4] = [
    (Class::Cache, "cache"),
    (Class::Placeable, "placeable"),
    (Class::TitleDemand, "the title's streaming"),
    (Class::Required, "required"),
];

/// The class of `pool`'s memory on the card. The streamed textures are two
/// classes in one pool: the kept ones are a cache, counted apart by the
/// caller (`crate::mips::kept_bytes`).
pub(crate) fn class(pool: Pool) -> Class {
    match pool {
        Pool::Streamed | Pool::Geometry => Class::TitleDemand,
        Pool::Copies | Pool::Bind => Class::Placeable,
        Pool::Textures
        | Pool::FedHeap
        | Pool::RayTracing
        | Pool::FrameGen
        | Pool::Sharpen
        | Pool::RayReconstruction
        | Pool::Upload
        | Pool::ReadBack
        | Pool::Diagnostics
        | Pool::AliasPool => Class::Required,
    }
}

/// The budget the launch asked for, in bytes; 0: the system's.
static ASKED: AtomicU64 = AtomicU64::new(0);

/// The launch names a budget of the card's memory (`larp run
/// --card-budget`), in bytes: it takes the place of the system's where it
/// is lower. Call before the title runs.
pub fn ask(budget: Option<u64>) {
    ASKED.store(budget.unwrap_or(0), Relaxed);
    if let Some(b) = budget {
        tracing::info!("card memory: budget {} MB (--card-budget); the lower of it and the system's holds", b >> 20);
    }
}

/// The card's memory as the layer goes by it, in bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Figures {
    /// The budget: the system's, or the launch's where that is lower.
    pub(crate) budget: u64,
    /// The system's own budget.
    pub(crate) system: u64,
    /// The card's own memory in use, by the system's count, without the
    /// textures' heaps made ahead (`crate::texheap::ready`).
    pub(crate) used: u64,
}

// Leave room for a map load and the first generated frames on resume.
// The copy admission reserve separately accounts for resident SDK resources.
fn fg_headroom(generated: u32) -> u64 {
    match generated {
        0 => 0,
        n => (384 + 64 * u64::from(n - 1)) << 20,
    }
}

/// Keep the larger of a thirty-second of the budget and [`MARGIN_LEAST`]
/// (LarpCity PR #5691), plus any frame generation headroom.
fn target_for(budget: u64, headroom: u64) -> u64 {
    budget.saturating_sub((budget / 32).max(MARGIN_LEAST)).saturating_sub(headroom)
}

#[cfg(test)]
thread_local! {
    /// A test's own rate and switch: the real ones belong to the whole process.
    static TEST_FG: std::cell::Cell<Option<(u32, bool)>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` as if `generated` frames were made to each of the title's, with
/// `LARP_NEAR_BASE_TARGET` on or off.
#[cfg(test)]
pub(crate) fn with_fg(generated: u32, near_base: bool, f: impl FnOnce()) {
    TEST_FG.set(Some((generated, near_base)));
    f();
    TEST_FG.set(None);
}

/// Burst room at the configured rate, even when a menu temporarily stops
/// generation. XeSS reports its SDK-clamped count.
fn configured_fg_headroom() -> u64 {
    #[cfg(test)]
    if let Some((generated, _)) = TEST_FG.get() {
        return fg_headroom(generated);
    }
    fg_headroom(crate::dlssfg::generated_each().max(xefg_generated_each()))
}

fn near_base_target() -> bool {
    #[cfg(test)]
    if let Some((_, near_base)) = TEST_FG.get() {
        return near_base;
    }
    // Not while the card recovers from a spill ([`Recovery`]): what the
    // system moved, and neural rendering after a pause, need that room.
    crate::perf_flags::near_base_target() && !recovering()
}

impl Figures {
    /// The usual margin plus burst room for frame generation.
    pub(crate) fn target(&self) -> u64 {
        target_for(self.budget, configured_fg_headroom())
    }

    /// The target with the usual margin alone. The room for frame generation
    /// is there to be used by it: a use inside that room thins far textures,
    /// but costs neither the near ones their detail nor the kept mips their
    /// place. Adapted from VODKA v0.9.0 (f994df725, efeaa2a53),
    /// GPL-3.0-or-later. Without `LARP_NEAR_BASE_TARGET=1`, and while the card
    /// recovers from a spill ([`recovering`]), it is the target.
    pub(crate) fn base_target(&self) -> u64 {
        if near_base_target() { target_for(self.budget, 0) } else { self.target() }
    }

    /// Start returning cold caches on cards above the tight <= 10 GiB tier
    /// (12 GB and larger) before the placement cap. Keep constrained-card
    /// policies and the zero-budget fallback intact. What the streamed
    /// textures' heaps may hold free ([`Figures::spare`]) is no reason to.
    pub(crate) fn trim_cold(&self) -> bool {
        self.budget != 0
            && !crate::texheap::tight_texture_budget(self.budget)
            && self.used >= self.target() / 5 * 4 + self.spare()
    }

    /// The free space the streamed textures' heaps may hold on a card with
    /// more than 12 GiB, whatever part of them it is: as much as the card has
    /// left under the target, up to [`SPARE_MOST`]; nothing on a smaller one,
    /// which goes by the floors made for it. What one scene gives back the
    /// next one takes: on a 16 GB card with 3 GB unused a ride through the town
    /// gave a heap back and made one again every 14 seconds, and while the
    /// driver makes one it can hold every other thread that asks it for memory,
    /// for tens of milliseconds.
    pub(crate) fn spare(&self) -> u64 {
        if self.budget <= 12 << 30 { 0 } else { self.target().saturating_sub(self.used).min(SPARE_MOST) }
    }

    /// Respect a lower launch budget. A zero DXGI budget gives no usable limit.
    pub(crate) fn over_budget(&self) -> bool {
        self.budget != 0 && self.used > self.budget
    }

    /// The free space the streamed textures' heaps are held at while the
    /// use is near the target (`crate::mips` `Store::trim`): what the
    /// textures of the next frames take with no heap made. A sixteenth of
    /// the budget, between [`RESERVE_LEAST`] and [`RESERVE_MOST`].
    pub(crate) fn reserve(&self) -> u64 {
        (self.budget / 16).clamp(RESERVE_LEAST, RESERVE_MOST)
    }
}

/// The least margin between the budget and the target. (A sixteenth of the
/// budget, at least 256 MB, held a 6 GB card at 4.7-4.8 GB of a budget of
/// 5226 MB that never moved, with streamed textures thinned for want of
/// room.)
/// (LarpCity PR #5691.)
const MARGIN_LEAST: u64 = 160 << 20;
/// The most of [`Figures::spare`].
const SPARE_MOST: u64 = 1 << 30;
/// What the copies leave under the target on a card with more than 12 GiB
/// ([`placement_room_since`]).
const COPIES_LEAVE: u64 = 512 << 20;
/// The bounds of [`Figures::reserve`].
const RESERVE_LEAST: u64 = 256 << 20;
const RESERVE_MOST: u64 = 1 << 30;

/// How long figures are held when no frame begins (a load).
const HELD: Duration = Duration::from_millis(50);

/// The last look at the system: the frame and the time of it, what it
/// gave, and the bytes of the streamed textures' heaps and of the copies'
/// card heaps (`crate::ownedslab`) then.
#[derive(Clone, Copy, Default)]
struct Look {
    id: u64,
    frame: u64,
    at: Option<Instant>,
    figures: Option<Figures>,
    heaps: u64,
    /// The copies' card heaps published at the look ([`crate::ownedslab::stats`]).
    slabs: u64,
    placed: u64,
    /// The first of the consecutive frames whose sample was over the target.
    over_since: Option<u64>,
    /// The same for [`Figures::base_target`]: only time inside the usual
    /// margin thins the near textures.
    margin_since: Option<u64>,
    /// The first-load window ([`FirstLoad`]).
    first_load: FirstLoad,
}

// Separate from LOOKS, which the diagnostics reset. Readers only use this
// counter to detect a change. The id and figures themselves travel together.
static SAMPLE_ID: AtomicU64 = AtomicU64::new(0);

pub(crate) fn sample_id() -> u64 {
    SAMPLE_ID.load(Relaxed)
}

static LOOK: Mutex<Look> = Mutex::new(Look {
    id: 0,
    frame: 0,
    at: None,
    figures: None,
    heaps: 0,
    slabs: 0,
    placed: 0,
    over_since: None,
    margin_since: None,
    first_load: FirstLoad::NEW,
});

/// The look of this frame: the figures, the streamed textures' and copies'
/// heaps' bytes at it, plus copies admitted since. Ask the system on the
/// first call of a frame and after [`HELD`] where none begins.
fn look() -> Look {
    let mut l = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    refresh_look(&mut l);
    *l
}

fn refresh_look(l: &mut Look) {
    let frame = crate::frame::current();
    if sample_current(l.frame, l.at, frame, Instant::now()) {
        return;
    }
    l.heaps = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps);
    // Only published slabs may be absorbed by this sample. Reservations
    // still in CreateHeap remain charged across a frame boundary (VODKA
    // v0.8.0 `cardmem.rs`, GPL-3.0-or-later).
    l.slabs = crate::ownedslab::stats().1;
    l.record(frame, fresh_figures());
    l.placed = 0;
    l.at = Some(Instant::now());
    l.id = SAMPLE_ID.fetch_add(1, Relaxed).wrapping_add(1);
    add(LOOKS, 1);
    if pressure_figures(l.figures).is_some_and(|f| f.used > f.target()) {
        add(LOOKS_OVER, 1);
    }
    if l.demote_due() {
        // Promoting spilled copies back now would only be undone: hold the
        // placement line off ([`placeline::hold_off`]).
        placeline::hold_off(frame);
    }
}

/// A zero budget gives no pressure signal. Keep the raw sample for accounting.
pub(crate) fn pressure_figures(card: Option<Figures>) -> Option<Figures> {
    card.filter(|f| f.budget != 0)
}

/// Caps optimistic Windows DXGI budgets at 85% of physical dedicated VRAM on tight `< 10 GiB` cards
/// (Prosecco v6.5 `CITY_BUDGET47`), leaving headroom for driver/WDDM/swapchain allocations outside DXGI pools.
fn adaptive_tight_budget(system: u64, dedicated: u64, guard_on: bool) -> u64 {
    if guard_on && dedicated != 0 && dedicated < SHARE_UNDER {
        system.min(dedicated.saturating_mul(85) / 100)
    } else {
        system
    }
}

fn tight_budget_cap_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !std::env::var("LARP_VRAM_GUARD")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
    })
}

/// Sample after a large allocation without resetting this frame's placement accounting.
pub(crate) fn fresh_figures() -> Option<Figures> {
    let asked = ASKED.load(Relaxed);
    // Before the system's count: with a heap given back in between the use is
    // too low for a moment. Too high, it would thin far textures.
    let ready = crate::texheap::ready();
    let dedicated = dedicated_bytes();
    crate::host::host().and_then(|h| h.video_memory()).map(|[system, used, _, shared]| {
        // One relaxed store per look: the PC memory the system moved the
        // process's allocations to (and its system-memory heaps), for the
        // summary's spill figures. Never read on a hot path.
        SHARED_USED.store(shared, Relaxed);
        let budget = if asked == 0 {
            adaptive_tight_budget(system, dedicated, tight_budget_cap_on())
        } else {
            system.min(asked)
        };
        LAST_BUDGET.store(budget, Relaxed);
        Figures { budget, system, used: used.saturating_sub(ready) }
    })
}

/// The budget at the last look, in bytes (0: no look yet, or the system
/// reports none).
static LAST_BUDGET: AtomicU64 = AtomicU64::new(0);

/// [`Figures::budget`] at the last look, read without taking the look's
/// lock: callers that may run under it (`crate::rr::ready` via
/// [`may_place`]) use this one. 0 when nothing was looked at yet.
pub(crate) fn last_budget() -> u64 {
    LAST_BUDGET.load(Relaxed)
}

/// DXGI's non-local (shared PC memory) use at the last look, in bytes.
static SHARED_USED: AtomicU64 = AtomicU64::new(0);

// Submission, streaming and the mip worker repeatedly ask for the same
// immutable figures. Keep the original expiry, including during loads.
// Never cache placement accounting: it changes between calls.
#[derive(Clone, Copy)]
struct CachedFigures {
    id: u64,
    frame: u64,
    at: Option<Instant>,
    figures: Option<Figures>,
}

thread_local! {
    static SAMPLE: std::cell::Cell<CachedFigures> = const {
        std::cell::Cell::new(CachedFigures { id: 0, frame: 0, at: None, figures: None })
    };
}

fn sample_current(sample_frame: u64, at: Option<Instant>, frame: u64, now: Instant) -> bool {
    sample_frame == frame && at.is_some_and(|at| now.duration_since(at) < HELD)
}

/// Reuse the mip worker's pressure check without initiating another
/// driver query if a frame boundary passed before the allocator scan.
pub(crate) fn sampled_figures(frame: u64) -> Option<Figures> {
    let sample = SAMPLE.get();
    sample.figures.filter(|_| sample.id == sample_id() && sample_current(sample.frame, sample.at, frame, Instant::now()))
}

/// The card's memory as the layer goes by it this frame; `None`: the
/// system reports no figures.
pub(crate) fn figures() -> Option<Figures> {
    shared_sample().1
}

/// Pair the serial with the figures copied under LOOK, including when
/// reading them refreshed the shared sample during a long frame.
pub(crate) fn shared_sample() -> (u64, Option<Figures>) {
    let sample = SAMPLE.get();
    if sample.id == sample_id() && sample_current(sample.frame, sample.at, crate::frame::current(), Instant::now()) {
        return (sample.id, sample.figures);
    }
    let l = look();
    SAMPLE.set(CachedFigures { id: l.id, frame: l.frame, at: l.at, figures: l.figures });
    (l.id, l.figures)
}

/// A slab sweep must not hold the placement lock across a driver query.
/// Reuse a current sample, leaving admission accounting to the title.
pub(crate) fn sweep_figures() -> Option<Figures> {
    let frame = crate::frame::current();
    if let Some(f) = sampled_figures(frame) {
        return Some(f);
    }
    if let Ok(l) = LOOK.try_lock() && sample_current(l.frame, l.at, frame, Instant::now()) {
        return l.figures;
    }
    fresh_figures()
}

/// The texture detail the player asked for (`larp_game` `settings.rs`
/// `Target::TextureDetail`): how many levels below the title's choice every
/// streamed texture is asked for, 0 to 2. The title's own band choice is
/// replaced whole by one that takes this many bands off its answer
/// (`apps/larp` `hooks.rs` `stream_band`); the title then drops the
/// levels through its own jobs and sets its own views. Textures loaded
/// whole with their resource have no bands and keep every level.
static TEXTURE_DROP: AtomicU64 = AtomicU64::new(0);

/// Whether the title's band choice is the layer's (`stream_band` placed).
static TEXTURE_DROP_PLACED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The player's texture detail: `levels` below the title's choice.
pub fn ask_texture_drop(levels: u32) {
    let levels = levels.min(MOST_TEXTURE_DROP);
    if TEXTURE_DROP.swap(u64::from(levels), Relaxed) != u64::from(levels) {
        tracing::info!("card memory: streamed textures {levels} levels below the title's choice");
    }
}

/// The most levels [`ask_texture_drop`] takes: the bands are four, and the
/// coarsest stays.
const MOST_TEXTURE_DROP: u32 = 2;

/// The levels below the title's choice; read at every band the title
/// chooses.
pub fn texture_drop() -> u32 {
    TEXTURE_DROP.load(Relaxed) as u32
}

/// The levels below the title's choice for a texture the title put in
/// `band` (0 the coarsest, 3 the finest and nearest): the player's texture
/// detail, or the streaming pressure's where that asks for more
/// ([`Pressure`]). Called at every band the title chooses; the pressure is
/// stepped by the frame ([`pressure_tick`]), not here: the title chooses
/// bands only when it looks at a texture again, which may be seldom.
/// (LarpCity PR #5691.)
pub fn band_drop(band: u32) -> u32 {
    BAND_CALLS.fetch_add(1, Relaxed);
    texture_drop().max(adaptive_drop(PRESSURE_LEVEL.load(Relaxed) as u32, band))
}

/// Bands chosen since the start, for the pressure's periodic line.
static BAND_CALLS: AtomicU64 = AtomicU64::new(0);

/// The levels the streaming pressure `level` takes off a texture in `band`:
/// the farthest bands first, the nearest last, so what is in front of the
/// camera keeps its detail longest.
///
/// | level | bands 0-1 (far) | band 2 | band 3 (near) |
/// |-------|-----------------|--------|---------------|
/// | 0     | 0               | 0      | 0             |
/// | 1     | 1               | 0      | 0             |
/// | 2     | 1               | 1      | 0             |
/// | 3     | 2               | 1      | 1             |
/// | 4     | 2               | 2      | 2             |
/// (LarpCity PR #5691.)
pub(crate) fn adaptive_drop(level: u32, band: u32) -> u32 {
    let far = band <= 1;
    match level {
        0 => 0,
        1 => u32::from(far),
        2 => u32::from(band <= 2),
        3 => 1 + u32::from(far),
        _ => MOST_TEXTURE_DROP,
    }
}

/// The streaming pressure: how far the streamed textures are thinned below
/// the title's choice, by distance ([`adaptive_drop`]), so the title's
/// streamed pool and the card hold what is near and needed now.
///
/// The title's streaming is sized for a console's memory. On a small card
/// its pool fills, and the title then retries the loads refused at the
/// pool's budget without end: tens of millions of refusals a minute, each
/// under its pager's lock, the CPU spent on them and the refused models
/// (roads, faces) and their lighting left out (#3080). Thinning far textures
/// gives that room back to what is near, which the title then streams by its
/// own jobs; its own priorities and prefetch by motion stay its own.
///
/// Stepped once a frame: up one level after [`RAISE_FRAMES`] frames in a row
/// with refusals the elastic budget cannot absorb or below the card's
/// [pressure floor](Look::pressure_floor). Real overruns still raise faster
/// ([`OVER_RAISE_FRAMES`], [`OVER_FIRST_LEVEL`]). Inside the margin, keep the
/// nearest band whole until the streak past [`Figures::base_target`] lasts 300
/// frames.
/// Emergency levels and pools at least 90% full need confirmed room to
/// recover. Each undone lowering doubles the calm interval, up to three
/// times. Each full window the lowering holds halves it again.
/// (LarpCity PR #5691.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pressure {
    pub(crate) level: u32,
    /// Frames in a row under pressure, and calm.
    hot: u32,
    calm: u32,
    /// Lowerings undone soon after, which lengthen the calm asked for.
    bounces: u32,
    /// MAX before the first lowering and once a raise undoes it.
    since_lower: u32,
    lowered_emergency: bool,
}

/// One frame's figures for [`Pressure::step`].
/// (LarpCity PR #5691.)
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sample {
    /// Refusals remaining after accounting for an increase in the pool budget.
    pub(crate) refused: u64,
    /// The pool's use in thousandths of its budget.
    pub(crate) pool_milli: u64,
    /// The level the card alone asks for; `None` without a usable budget.
    /// Only `Some(0)` or `only_fg_room` confirms room to recover.
    pub(crate) card_floor: Option<u32>,
    /// Of what is kept free, only frame generation's room is in use
    /// ([`Look::only_fg_room`]).
    pub(crate) only_fg_room: bool,
}

pub(crate) const MOST_PRESSURE: u32 = 4;
/// The floor while briefly above target but still within budget.
const CARD_OVER: u32 = 2;
const EMERGENCY: u32 = 3;
const SUSTAINED_FRAMES: u64 = 300;
const RAISE_FRAMES: u32 = 8;
/// Frames in a row past the card's budget per raise (Tequila v0.4.4 Wave C):
/// two, so a single sample past it (a moving DXGI budget) raises nothing.
const OVER_RAISE_FRAMES: u32 = 2;
/// The least level a raise past the card's budget gives: the nearest band
/// thinned by one, which stops it streaming finest levels into the overrun.
const OVER_FIRST_LEVEL: u32 = EMERGENCY;
const LOWER_FRAMES: u32 = 150;
const BOUNCE_FRAMES: u32 = 300;
// Returning on sustained pressure takes 300 + 8 - 1 frames.
const EMERGENCY_BOUNCE_FRAMES: u32 = 600;
const MOST_BOUNCES: u32 = 3;

impl Default for Pressure {
    fn default() -> Self {
        Self::NEW
    }
}

impl Pressure {
    /// At level 0, with no lowering behind it.
    const NEW: Pressure = Pressure {
        level: 0, hot: 0, calm: 0, bounces: 0, since_lower: u32::MAX, lowered_emergency: false,
    };

    /// Steps by one frame's figures; the new level if it changed.
    pub(crate) fn step(&mut self, s: Sample) -> Option<u32> {
        self.since_lower = self.since_lower.saturating_add(1);
        // The first raise undoes the last lowering. Use the same window for
        // both decisions so an expired lowering cannot count on a later raise.
        let bounce_frames = if self.lowered_emergency { EMERGENCY_BOUNCE_FRAMES } else { BOUNCE_FRAMES };
        // The lowering held: ask for less calm again, at any level. A small
        // card rarely reaches level 0.
        if self.since_lower != u32::MAX && self.since_lower.is_multiple_of(bounce_frames) {
            self.bounces = self.bounces.saturating_sub(1);
        }
        let floor = if s.refused > 0 { MOST_PRESSURE } else { s.card_floor.unwrap_or(0) };
        // The card past its own budget (not the pool's refusals alone).
        let over = s.card_floor == Some(MOST_PRESSURE);
        if self.level < floor {
            self.calm = 0;
            self.hot += 1;
            if self.hot >= if over { OVER_RAISE_FRAMES } else { RAISE_FRAMES } {
                self.hot = 0;
                if self.since_lower < bounce_frames {
                    self.bounces = (self.bounces + 1).min(MOST_BOUNCES);
                    // One lowering is undone once, and earns no decay.
                    self.since_lower = u32::MAX;
                }
                self.level = if over { (self.level + 1).max(OVER_FIRST_LEVEL) } else { self.level + 1 };
                return Some(self.level);
            }
            return None;
        }
        self.hot = 0;
        // Avoid repeatedly restoring near mips while still inside the margin.
        let needs_room = self.level >= EMERGENCY || s.pool_milli >= 900;
        let has_room = s.card_floor == Some(0) || s.only_fg_room;
        if self.level == floor || (needs_room && !has_room) {
            self.calm = 0;
            return None;
        }
        self.calm += 1;
        if self.level > 0 && self.calm >= LOWER_FRAMES << self.bounces {
            self.calm = 0;
            self.lowered_emergency = self.level >= EMERGENCY;
            self.level -= 1;
            self.since_lower = 0;
            return Some(self.level);
        }
        None
    }
}

/// [`Pressure::level`], read at every band.
static PRESSURE_LEVEL: AtomicU64 = AtomicU64::new(0);
/// The frame the pressure was last stepped in.
static PRESSURE_FRAME: AtomicU64 = AtomicU64::new(u64::MAX);
/// The pressure, cumulative refusal counts, observations since the last
/// summary and the post-spill recovery.
static PRESSURE: Mutex<(Pressure, Refusals, BudgetWindow, Recovery)> =
    Mutex::new((Pressure::NEW, Refusals { budget: 0, space: 0 }, BudgetWindow::EMPTY, Recovery::NEW));

/// Wave 5L: post-spill recovery hysteresis, for the 8 GB car-elevator trap.
///
/// An RTX 4060 with 3x frame generation (budget about 7.0 GB) drove down the
/// car elevator, went past the budget, and the system moved allocations to
/// the PC's memory. Back outside every pool stopped trimming as soon as the
/// use fell under the target, so the card stayed at the target with what had
/// been moved still in the PC's memory: single-digit frame rates until a
/// restart. What the system moved comes back only once there is room for it
/// under the budget, so after a spill the layer keeps giving memory back
/// until the use is under [`Recovery::floor`] (the target less
/// [`Figures::reserve`]) for [`RECOVER_CALM`] frames, or [`RECOVER_MOST`]
/// frames pass with no sample over the budget.
///
/// While it lasts ([`recovering`]): idle sparse chunks unmap after 0.5 s
/// (`crate::sparse`), empty card heaps go after one sweep (`crate::heaps`),
/// texture heap compaction accepts two blocks of slack (`crate::texheap`),
/// the alias pool prunes freed layouts four times as often
/// (`crate::poolheap`), the elastic pool budget aims at the floor
/// (`crate::pager`) and near textures and kept mips go by the whole target
/// ([`Figures::base_target`]). Entered only by a sample over the budget, so a card
/// that never crosses it (a 16 GB card at level 0) never pays for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Recovery {
    /// Frames left before recovery ends without reaching the floor (0: not
    /// recovering).
    left: u32,
    /// Consecutive frames at or under the floor.
    calm: u32,
}

/// Frames at or under the floor that end a recovery (2 to 4 s at the title's
/// 30 to 60 frames under frame generation).
const RECOVER_CALM: u32 = 120;
/// Frames after the last sample over the budget that end a recovery whose
/// floor is not reached: the working set may simply live between the floor
/// and the target, and holding the trims tight forever costs streaming.
const RECOVER_MOST: u32 = 2400;

impl Recovery {
    pub(crate) const NEW: Recovery = Recovery { left: 0, calm: 0 };

    /// Where a recovery aims the use: the target less the streamed textures'
    /// reserve, the room the system needs to bring back what it moved.
    pub(crate) fn floor(f: Figures) -> u64 {
        f.target().saturating_sub(f.reserve())
    }

    pub(crate) fn active(&self) -> bool {
        self.left != 0
    }

    /// Steps by one frame's figures: `Some(true)` on entering, `Some(false)`
    /// on leaving. A sample with no usable budget holds the state.
    pub(crate) fn step(&mut self, card: Option<Figures>) -> Option<bool> {
        let f = pressure_figures(card)?;
        if f.over_budget() {
            let entered = !self.active();
            *self = Recovery { left: RECOVER_MOST, calm: 0 };
            return entered.then_some(true);
        }
        if !self.active() {
            return None;
        }
        self.calm = if f.used <= Self::floor(f) { self.calm + 1 } else { 0 };
        self.left -= 1;
        if self.calm >= RECOVER_CALM || self.left == 0 {
            *self = Recovery::NEW;
            return Some(false);
        }
        None
    }
}

/// [`Recovery::active`], read without a lock by the pools.
static RECOVERING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Recoveries since the start, for the summary.
static RECOVERIES: AtomicU64 = AtomicU64::new(0);

/// Whether the card is recovering from a spill past its budget ([`Recovery`]).
/// One relaxed load: cheap enough for every submission.
pub(crate) fn recovering() -> bool {
    RECOVERING.load(Relaxed) || SPILL_SPARES.load(Relaxed)
}

/// Set while the WDDM spill guard sees a sustained spill
/// ([`WddmSpillAction::spares`]): the pools then give back their idle spares
/// as in a [`Recovery`]. In particular `texheap::compaction_wanted` compacts
/// the texture heaps with two blocks of slack, so `crate::mips` empties and
/// frees the texheap's idle heaps on its own pass, under its own lock. The
/// spill trim thread never takes the `MIPS` lock (LMB v0.6.3 `cardmem.rs`
/// `trim_spill_caches`, adapted; GPL-3.0-or-later). The allocator itself drops
/// an empty heap once past its budget, so no empty texheap heap is kept.
static SPILL_SPARES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn step_recovery(r: &mut Recovery, card: Option<Figures>) -> bool {
    match r.step(card) {
        Some(true) => {
            RECOVERIES.fetch_add(1, Relaxed);
            RECOVERING.store(true, Relaxed);
            if let Some(f) = card {
                tracing::info!(
                    card_mb = f.used >> 20,
                    budget_mb = f.budget >> 20,
                    floor_mb = Recovery::floor(f) >> 20,
                    pc_shared_mb = SHARED_USED.load(Relaxed) >> 20,
                    "card memory: past the budget, the system moves allocations to the PC's memory; recovering until \
                     the use stays under the floor"
                );
            }
        }
        Some(false) => {
            RECOVERING.store(false, Relaxed);
            tracing::info!(
                card_mb = card.map_or(0, |f| f.used >> 20),
                pc_shared_mb = SHARED_USED.load(Relaxed) >> 20,
                "card memory: recovery from the spill ended"
            );
        }
        None => {}
    }
    r.active()
}

// ---------------------------------------------------------------------------
// The WDDM spill guard (after larp-more-better v0.6.3, GPL-3.0-or-later).
//
// Past the system's own budget WDDM moves the process's allocations to the
// PC's memory. Where that lasts ([`SPILL_SUSTAINED_LOOKS`] frames in a row)
// the layer gives back what it holds only as caches, once, on a thread of its
// own (`larp-spill-trim`, [`trim_spill_now`]) so no frame or submission waits
// for the heap releases, and then waits [`SPILL_TRIM_COOLDOWN_LOOKS`] frames
// before another. It works beside the Wave 5L recovery above, which keeps
// every pool's trims tight until the use is back under the floor: the guard
// is the prompt one-shot, the recovery the hysteresis. Never touches memory
// the title asked for (streamed textures, its own heaps).

/// The guard applies from 7 through 17 GiB of dedicated memory (smaller
/// cards are handled by their tight budgets; larger never get there).
const SPILL_GUARD_MIN_DEDICATED: u64 = 7 << 30;
const SPILL_GUARD_MAX_DEDICATED: u64 = 17 << 30;
/// Consecutive looks past the system's budget before the guard acts.
const SPILL_SUSTAINED_LOOKS: u32 = 12;
/// Consecutive looks before the guard acts on a burst ([`spill_burst`]).
const SPILL_BURST_LOOKS: u32 = 2;
/// The least overrun that counts as a burst.
const SPILL_BURST_LEAST: u64 = 96 << 20;

/// Whether `used` is far enough past the system's budget `system` to act
/// within [`SPILL_BURST_LOOKS`] instead of [`SPILL_SUSTAINED_LOOKS`]: a
/// sixty-fourth of the budget, at least [`SPILL_BURST_LEAST`] (100 MB on an
/// 8 GB card, whose photo mode went 200 MB past it in a few frames). A
/// smaller overrun waits as before (Tequila v0.4.4 Wave C).
const fn spill_burst(system: u64, used: u64) -> bool {
    let least = if system / 64 > SPILL_BURST_LEAST { system / 64 } else { SPILL_BURST_LEAST };
    used.saturating_sub(system) >= least
}
/// Looks between trims while the spill lasts.
const SPILL_TRIM_COOLDOWN_LOOKS: u32 = 30;
/// Empty small-buffer heaps the trim leaves (as the shadow sweep does).
const SPILL_CARD_POOL_KEEP_EMPTY: usize = 2;

const fn spill_guard_eligible(dedicated: u64) -> bool {
    dedicated >= SPILL_GUARD_MIN_DEDICATED && dedicated <= SPILL_GUARD_MAX_DEDICATED
}

/// What one look tells the guard to do.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct WddmSpillAction {
    /// Say it (once a run).
    warn: bool,
    /// Trim now.
    trim: bool,
    /// Consecutive looks past the budget.
    sustained: u32,
}

impl WddmSpillAction {
    /// Whether the pools should give back their idle spares (texheap ones
    /// included) as in a recovery: for as long as the spill is sustained.
    const fn spares(self) -> bool {
        self.sustained >= SPILL_SUSTAINED_LOOKS
    }
}

#[derive(Debug, Default)]
struct WddmSpillGuard {
    over_streak: u32,
    cooldown: u32,
    warned: bool,
}

impl WddmSpillGuard {
    const fn new() -> Self {
        Self { over_streak: 0, cooldown: 0, warned: false }
    }

    fn observe(&mut self, dedicated: u64, figures: Figures) -> WddmSpillAction {
        if !spill_guard_eligible(dedicated) {
            self.over_streak = 0;
            return WddmSpillAction::default();
        }
        if figures.system > 0 && figures.used > figures.system {
            self.over_streak = self.over_streak.saturating_add(1);
            let burst = self.over_streak >= SPILL_BURST_LOOKS && spill_burst(figures.system, figures.used);
            if burst || self.over_streak >= SPILL_SUSTAINED_LOOKS {
                let warn = !self.warned;
                self.warned = true;
                let trim = self.cooldown == 0;
                if trim {
                    self.cooldown = SPILL_TRIM_COOLDOWN_LOOKS;
                } else {
                    self.cooldown -= 1;
                }
                return WddmSpillAction { warn, trim, sustained: self.over_streak };
            }
        } else {
            self.over_streak = 0;
            self.cooldown = self.cooldown.saturating_sub(1);
        }
        WddmSpillAction { warn: false, trim: false, sustained: self.over_streak }
    }
}

static WDDM_SPILL_GUARD: Mutex<WddmSpillGuard> = Mutex::new(WddmSpillGuard::new());
static SPILL_TRIM_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Trims the guard started since the start, for the summary.
static SPILL_TRIMS: AtomicU64 = AtomicU64::new(0);

/// The device is fixed for the run. Avoid GetDesc1 on every pressure
/// sample and inside the mip store's write lock. Retry unknown sizes.
pub fn dedicated_bytes() -> u64 {
    static SIZE: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    if let Some(&bytes) = SIZE.get() {
        return bytes;
    }
    let bytes = imitated_bytes().unwrap_or_else(|| crate::host::host().map_or(0, |h| h.adapter_memory()));
    if bytes != 0 {
        let _ = SIZE.set(bytes);
    }
    bytes
}

/// The card `LARP_TEST_DEDICATED_MB` has the rules by card size take ours for, to try on a large
/// card what a small one gets (beside `--card-budget`: the system's own budget stays what it is).
/// After larp-more-better v0.8.1 (GPL-3.0-or-later).
fn imitated_bytes() -> Option<u64> {
    let mb: u64 = std::env::var("LARP_TEST_DEDICATED_MB").ok()?.trim().parse().ok().filter(|&mb| mb > 0)?;
    tracing::warn!(mb, "card memory: this card is taken for one of this size (LARP_TEST_DEDICATED_MB)");
    Some(mb << 20)
}

/// One frame's look for the guard (from [`pressure_tick`]).
fn check_wddm_spill_guard(card: Option<Figures>) {
    let Some(figures) = card else { return };
    let dedicated = dedicated_bytes();
    if !spill_guard_eligible(dedicated) {
        SPILL_SPARES.store(false, Relaxed);
        return;
    }
    let action = WDDM_SPILL_GUARD.lock().unwrap_or_else(std::sync::PoisonError::into_inner).observe(dedicated, figures);
    SPILL_SPARES.store(action.spares(), Relaxed);
    if action.warn {
        tracing::warn!(
            used_mb = figures.used >> 20,
            budget_mb = figures.system >> 20,
            dedicated_mb = dedicated >> 20,
            sustained_looks = action.sustained,
            pc_shared_mb = SHARED_USED.load(Relaxed) >> 20,
            "card memory: past the system's budget for {} frames, WDDM moves allocations to the PC's memory; \
             trimming the layer's caches off-thread (consider lowering RT/GI/streaming settings)",
            action.sustained
        );
    }
    if action.trim && trim_spill_now() == SpillTrim::Started {
        SPILL_TRIMS.fetch_add(1, Relaxed);
    }
}

/// Gives back what the layer holds only as caches: empty small-buffer heaps
/// past a couple, cold empty card heaps (the pressure sweep's, aimed by the
/// recovery), the copies' empty card heaps (`crate::ownedslab::sweep`, at
/// once past the budget), host pipelines cold for minutes
/// (`crate::pipeline::sweep_cold_now`, at most once a second and only while
/// [`cold_pipelines_wanted`]), idle read buffers and idle detile scratch
/// arenas. Never the
/// title's memory (required or asked-for classes). The texheap's idle heaps
/// are left to `crate::mips`' compaction, which [`SPILL_SPARES`] tightens:
/// nothing here takes the `MIPS` lock, so the trim never waits on a frame's
/// texture work.
fn trim_spill_caches() {
    crate::card_pool::trim(SPILL_CARD_POOL_KEEP_EMPTY);
    crate::heaps::trim_idle_card_spare();
    crate::ownedslab::sweep(None);
    let _ = crate::pipeline::sweep_cold_now();
    crate::mips::trim_idle_read_pool();
    crate::detile_gpu::trim_idle();
    let _ = crate::rt::trim_spare_slabs();
}

struct SpillTrimRunning;

impl Drop for SpillTrimRunning {
    fn drop(&mut self) {
        SPILL_TRIM_RUNNING.store(false, std::sync::atomic::Ordering::Release);
    }
}

/// What [`trim_spill_now`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpillTrim {
    Started,
    StillRunning,
    NoThread,
}

/// Starts the spill trim on its own thread (`larp-spill-trim`), unless one
/// is still running. Never waits for it.
pub(crate) fn trim_spill_now() -> SpillTrim {
    trim_spill_with(trim_spill_caches)
}

fn trim_spill_with(trim: fn()) -> SpillTrim {
    if SPILL_TRIM_RUNNING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return SpillTrim::StillRunning;
    }
    let running = SpillTrimRunning;
    let spawned = std::thread::Builder::new().name("larp-spill-trim".into()).spawn(move || {
        let _running = running;
        let started = Instant::now();
        trim();
        tracing::info!("card memory: the spill trim took {} ms", started.elapsed().as_millis());
    });
    match spawned {
        Ok(_) => SpillTrim::Started,
        Err(e) => {
            // The closure (and its guard) was dropped with the error.
            tracing::warn!(error = %e, "card memory: no thread for the spill trim");
            SpillTrim::NoThread
        }
    }
}

/// Time between two steps of the spilled-VRAM recovery ([`reclaim_tick`]).
const RECLAIM_EVERY: Duration = Duration::from_secs(1);
/// When [`reclaim_tick`] last stepped it.
static RECLAIM_AT: Mutex<Option<Instant>> = Mutex::new(None);

/// About once a second (from [`pressure_tick`]): steps the spilled-VRAM
/// recovery (`crate::residency::reclaim_spilled`, `LARP_RESIDENCY_RECLAIM`,
/// default on). Once `pc_shared_mb` stays above its calm baseline while the
/// card has its headroom back, it re-asserts the residency priority of the
/// registered card heaps (the alias pool's, `crate::poolheap`), so WDDM
/// brings them back to the card ahead of others instead of the shared
/// memory ratcheting up for the session. No idle fence is given: the host's
/// queues are sent to from several threads (some sends ungated), so
/// nothing here proves every submission touching a registered heap has
/// finished, and `Evict` stays off.
fn reclaim_tick() {
    if !crate::residency::reclaim_on() {
        return;
    }
    {
        let mut at = RECLAIM_AT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if at.is_some_and(|t| t.elapsed() < RECLAIM_EVERY) {
            return;
        }
        *at = Some(Instant::now());
    }
    let Some(host) = crate::host::host() else { return };
    let Some(groups) = host.video_memory_groups() else { return };
    crate::residency::reclaim_spilled(&host.device, groups, None);
}

/// The target the elastic pool budget steps against (`crate::pager`
/// `elastic_tick`): the card's, or the recovery floor while recovering, so
/// the pool's budget shrinks back to its use instead of holding what the
/// spill left it.
fn elastic_target(f: Figures, recovering: bool) -> u64 {
    if recovering { Recovery::floor(f) } else { f.target() }
}

/// A brief spike or budget cut can be gone by the next summary (#1236, #1239).
/// Adapted from hodenbaer's VODKA #1201 (1d8e69f1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BudgetWindow {
    samples: u64,
    over_target: u64,
    at_budget: u64,
    min_headroom_mb: Option<i64>,
    refused: u64,
    /// The most the card used in a sample of the window (`peak_card_mb`).
    peak_used: u64,
}

impl BudgetWindow {
    const EMPTY: Self = Self { samples: 0, over_target: 0, at_budget: 0, min_headroom_mb: None, refused: 0, peak_used: 0 };

    fn observe(&mut self, frame: u64, card: Option<Figures>, refused: u64) -> Option<(Figures, Self)> {
        // Count all pool refusals, including ones the elastic budget can absorb.
        // Keep the interval if DXGI has no usable budget on the summary frame.
        self.refused = self.refused.saturating_add(refused);
        let f = card.filter(|f| f.budget != 0)?;
        self.samples += 1;
        self.over_target += u64::from(f.used > f.target());
        self.at_budget += u64::from(f.used >= f.budget);
        // Pair usage with this sample's effective budget. Subtract before
        // rounding down to MiB so even a one-byte overrun stays negative.
        let room = ((i128::from(f.budget) - i128::from(f.used)) >> 20) as i64;
        self.min_headroom_mb = Some(self.min_headroom_mb.map_or(room, |min| min.min(room)));
        self.peak_used = self.peak_used.max(f.used);
        frame.is_multiple_of(SUMMARY_FRAMES).then(|| (f, std::mem::replace(self, Self::EMPTY)))
    }
}

#[derive(Default)]
struct Refusals {
    budget: u64,
    space: u64,
}

impl Refusals {
    // The same budget delta drives the elastic step and its pressure decision.
    fn sample(&mut self, budget: u64, space: u64) -> Self {
        let delta = Self { budget: budget.saturating_sub(self.budget), space: space.saturating_sub(self.space) };
        *self = Self { budget, space };
        delta
    }
}

/// A budget refusal while the pool is growing can be retried with more room.
/// An allocation that did not fit the arena still needs relief. Use the actual
/// increase, including the last step to the ceiling (adapted from Ki4o112's
/// VODKA #1174 and #1199 for #962).
fn shortage(refused: u64, space: u64, budget: u64, next_budget: Option<u64>) -> u64 {
    if next_budget.is_some_and(|next| next > budget) { space } else { refused }
}

/// Steps the pressure once for the title's frame `frame`; called as the
/// frame begins (`crate::frame`). A second call for the same frame does
/// nothing.
/// (LarpCity PR #5691: compaction cadence hook.)
pub(crate) fn pressure_tick(frame: u64) {
    let last = PRESSURE_FRAME.load(Relaxed);
    if last == frame || PRESSURE_FRAME.compare_exchange(last, frame, Relaxed, Relaxed).is_err() {
        return;
    }
    // The background VRAM trimmer, started with the first frame (one
    // atomic load after that).
    trim::start();
    let sample = look();
    let card = sample.figures;
    crate::stream6::observe(card, 0);
    // Only this function accesses PRESSURE, always by try_lock. Serialize
    // the sample and elastic step so two ticks cannot consume the same event.
    let Ok(mut g) = PRESSURE.try_lock() else { return };
    let (p, seen, window, recovery) = &mut *g;
    // Post-spill recovery (Wave 5L): stepped even without the title's pool,
    // and before the elastic tick so the frame that first crosses the
    // budget already aims the pool lower.
    let recovering = step_recovery(recovery, card);
    check_wddm_spill_guard(card);
    reclaim_tick();
    let texture_heaps = crate::texheap::bytes().unwrap_or_default();
    rollback_tick(card, texture_heaps);
    let Some((budget_total, space_total, used, budget)) = crate::pager::pressure_sample() else { return };
    let delta = seen.sample(budget_total, space_total);
    let refused = delta.budget.saturating_add(delta.space);
    // Without a usable budget, keep the pool size and count real refusals.
    let next_budget = pressure_figures(card).and_then(|f| {
        crate::pager::elastic_tick(f.used, texture_heap_room(texture_heaps), elastic_target(f, recovering), delta.budget)
    });
    let card_floor = sample.pressure_floor();
    let only_fg_room = sample.only_fg_room();
    let pool_milli = if budget == 0 { 0 } else { (u128::from(used) * 1000 / u128::from(budget)) as u64 };
    let shortage = shortage(refused, delta.space, budget, next_budget);
    if let Some(level) = p.step(Sample { refused: shortage, pool_milli, card_floor, only_fg_room }) {
        PRESSURE_LEVEL.store(u64::from(level), Relaxed);
        tracing::info!(
            level,
            pool_mb = used >> 20,
            budget_mb = budget >> 20,
            refused,
            shortage,
            card_over = card_floor.is_some_and(|floor| floor != 0),
            card_over_budget = card_floor == Some(MOST_PRESSURE),
            only_fg_room,
            "streaming pressure: far streamed textures thinned to level {level} of {MOST_PRESSURE} (0: as the title \
             chooses); the nearest keep their detail longest"
        );
    }
    if let Some((f, interval)) = window.observe(frame, card, refused) {
        let level = p.level;
        drop(g);
        summary(level, used, budget, refused, f, interval);
    }
}

/// Free space in the texture heaps the pool's next textures are placed in,
/// less one heap (the allocator keeps one empty): room under the card's
/// target for the elastic budget (`crate::pager`).
/// (LarpCity PR #5691.)
fn texture_heap_room([heaps, taken]: [u64; 2]) -> u64 {
    heaps.saturating_sub(taken).saturating_sub(crate::texheap::block())
}

/// What the account `a` names on the card, as [`Figures::used`] counts it:
/// without the textures' heaps made ahead.
fn named(a: &crate::hostmem::Account) -> u64 {
    a.total(crate::hostmem::Place::Card).saturating_sub(crate::texheap::ready())
}

/// Frames between two [`summary`] lines (about half a minute at 30).
const SUMMARY_FRAMES: u64 = 900;

// Adapted from readmet3xt-lab/Beer-by-Foxhound 8605958 (GPL-3.0-or-later).
// Sample only for the periodic summary. Missing counters must not look like
// zero headroom when a query is unsupported.
#[cfg(windows)]
fn host_memory_mb() -> [Option<u64>; 4] {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let mut process = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    let mut system = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: our current process and two writable structures of the declared sizes.
    let process_ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut process, process.cb) } != 0;
    // SAFETY: dwLength names the size of the provided output structure.
    let system_ok = unsafe { GlobalMemoryStatusEx(&mut system) } != 0;
    [
        process_ok.then_some(process.WorkingSetSize as u64 >> 20),
        process_ok.then_some(process.PagefileUsage as u64 >> 20),
        system_ok.then_some(system.ullAvailPhys >> 20),
        system_ok.then_some(system.ullAvailPageFile >> 20),
    ]
}

/// The card's memory in one line, in every build: the use against the
/// budget and target, the streamed textures' heaps and what they hold, the
/// compaction (`crate::mips` `compact`), the pool and the pressure. The
/// figures a run on a small card is judged by.
/// (LarpCity PR #5691.)
fn summary(level: u32, pool: u64, pool_budget: u64, refused: u64, f: Figures, interval: BudgetWindow) {
    let mb = |b: u64| b >> 20;
    let [_, heaps, _, taken] = crate::texheap::blocks().unwrap_or_default();
    let [moved, moved_bytes, dropped, no_room] = crate::mips::compacted();
    let a = crate::hostmem::now();
    let pools = a
        .largest(crate::hostmem::Place::Card)
        .iter()
        .map(|(pool, bytes)| format!("{pool:?} {}", mb(*bytes)))
        .collect::<Vec<_>>()
        .join(", ");
    let free = mb(a.free[crate::hostmem::Place::Card as usize]);
    // The HUD's "named by no pool": the driver's own (host pipelines'
    // code among it), the runtime's, and what no account names.
    let named = named(&a);
    let no_pool = f.used.saturating_sub(named);
    let pipelines = crate::pipeline::live_host_count();
    let rt = crate::rt::memory();
    let (slab_live, slab_kept) = crate::ownedslab::stats();
    let [_, direct_kept, _, direct_live] = crate::directslab::stats();
    let copies = a.pools[Pool::Copies as usize][crate::hostmem::Place::Card as usize];
    // The logical owned/uploaded counts overlap the slabs. Only subtract
    // physical card heaps when reporting what lies outside both allocators.
    let outside_slabs = copies.saturating_sub(slab_kept).saturating_sub(direct_kept);
    // `[cycles, objects, bytes, fallbacks, failures]` of the spilled-VRAM
    // recovery ([`reclaim_tick`]).
    let reclaim = crate::residency::reclaim_counts();
    // The idle heap rollback ([`idle_rollback`]): begun, heap bytes given back.
    let [rollbacks, rolled_back] = rollback_counts();
    #[cfg(windows)]
    let [ram_mb, committed_mb, pc_ram_free_mb, pc_commit_free_mb] = host_memory_mb();
    #[cfg(not(windows))]
    let [ram_mb, committed_mb, pc_ram_free_mb, pc_commit_free_mb] = [None::<u64>; 4];
    tracing::info!(
        pools = %pools,
        ram_mb,
        committed_mb,
        pc_ram_free_mb,
        pc_commit_free_mb,
        free_in_layer_heaps_mb = free,
        streamed_heap_free_mb = mb(a.streamed_free),
        other_heap_free_mb = mb(a.free[crate::hostmem::Place::Card as usize].saturating_sub(a.streamed_free)),
        card_mb = mb(f.used),
        peak_card_mb = mb(interval.peak_used),
        budget_mb = mb(f.budget),
        target_mb = mb(f.target()),
        base_target_mb = mb(f.base_target()),
        budget_samples = interval.samples,
        over_target_samples = interval.over_target,
        at_budget_samples = interval.at_budget,
        min_headroom_mb = interval.min_headroom_mb,
        window_refused = interval.refused,
        heaps_mb = mb(heaps),
        taken_mb = mb(taken),
        kept_mb = mb(crate::mips::kept_bytes()),
        cold_kept_dropped_mb = mb(crate::mips::cold_dropped_bytes()),
        moved,
        moved_mb = mb(moved_bytes),
        dropped,
        no_room,
        pool_mb = mb(pool),
        pool_budget_mb = mb(pool_budget),
        refused,
        level,
        spill_recovering = recovering(),
        spill_recoveries = RECOVERIES.load(Relaxed),
        spill_trims = SPILL_TRIMS.load(Relaxed),
        spill_reclaims = reclaim[0],
        spill_reclaimed_mb = mb(reclaim[2]),
        idle_rollback = idle_rollback(),
        idle_rollbacks = rollbacks,
        idle_rolled_back_mb = mb(rolled_back),
        pc_shared_mb = mb(SHARED_USED.load(Relaxed)),
        no_pool_mb = mb(no_pool),
        // The copies' card heaps (`crate::ownedslab`): copies alive in them
        // and the heaps' bytes. Never add these to the class gauges.
        copies_slab_live_mb = mb(slab_live),
        copies_slab_kept_mb = mb(slab_kept),
        copies_direct_live_mb = mb(direct_live),
        copies_direct_kept_mb = mb(direct_kept),
        copies_outside_slabs_mb = mb(outside_slabs),
        copies_owned_mb = mb(crate::shadow::owned_copies()[1]),
        copies_uploaded_mb = mb(crate::shadow::uploaded_copies()[1]),
        copies_uploaded = crate::shadow::uploaded_copies()[0],
        // Made so far: in a slab, on their own, the latter's bytes, and how
        // many of those a slab could have held.
        small_textures = ?crate::texslab::summary(),
        alias_copies = ?crate::coldtargets::summary(),
        object_copies_made = ?crate::shadow::object_copies(),
        scratch_chunks = ?crate::host::scratch_figures(),
        // Made before a texture needed them, and while one waited; and those
        // nothing was placed in yet, which `card_mb` leaves out.
        texture_heaps_made = ?crate::texheap::heaps_made(),
        texture_heaps_ready_mb = mb(crate::texheap::ready()),
        copies_mapped_windows_mb = mb(crate::shadow::MAPPED[0].load(Relaxed)),
        cold_pipelines_wanted = cold_pipelines_wanted_for(level, recovering(), f, named),
        // (Each host pipeline's code lies in the card's memory in no pool:
        // what the driver holds grows with them.)
        pipelines,
        rt_slabs = mb(rt.slabs),
        rt_leased = mb(rt.leased),
        rt_slab_count = rt.slab_count,
        rt_own_slabs = rt.own_slabs,
        rt_title_in_slabs = mb(rt.title_in_slabs),
        rt_positions_held = mb(rt.positions_held),
        rt_positions_used = mb(rt.positions_used),
        rt_blocks_held = mb(rt.blocks_held),
        rt_transient = mb(rt.transient),
        rt_live_tables = mb(rt.live_tables),
        compact_unread = rt.compact_unread,
        compacted = rt.compacted,
        compacted_from_mb = mb(rt.compacted_from),
        compacted_to_mb = mb(rt.compacted_to),
        compactions_abandoned = rt.compactions_abandoned,
        "card memory summary"
    );
    let (hair_mapped, hair_reserved, hair_chunks, hair_total, hair_maps, hair_unmaps) =
        crate::hairtiled::stats();
    if hair_reserved > 0 {
        tracing::info!(
            mapped_mb = hair_mapped / (1 << 20),
            reserved_mb = hair_reserved / (1 << 20),
            chunks = hair_chunks,
            total_chunks = hair_total,
            maps = hair_maps,
            unmaps = hair_unmaps,
            "hair tiled (LARP_HAIR_TILED)"
        );
    }
    // Most of `other_heap_free_mb`: the heaps of the frame's buffers, of ray
    // tracing's tiles, of geometry's, and those that the CPU maps, for lists'
    // scratch and for buffer objects (left out: in use just now). The rest is
    // `crate::card_pool`'s blocks, which count whole, live buffers included.
    let [buffers_mb, fixed_tiles_mb, geometry_tiles_mb, scratch_mb, objects_mb] = crate::heaps::card_free_mb();
    // Of the fixed tiles' heaps, those that are chunks of geometry's.
    let lent_mb = mb(crate::heaps::lent_bytes());
    tracing::info!(
        buffers_mb, fixed_tiles_mb, geometry_tiles_mb, scratch_mb, objects_mb, lent_mb, "card heaps: free space by kind"
    );
    crate::shadow::pc_copies_report();
    if no_pool >= NO_POOL_HINT {
        // What owns `NoPool!`, for support logs: the tagged kinds
        // (`crate::hostmem` `tag_nopool`), the live pipelines and what no
        // tag names.
        let hint = crate::hostmem::nopool_hint(&a, f.used + crate::texheap::ready(), f.system, pipelines);
        tracing::info!(no_pool_mb = mb(no_pool), "card memory: in no pool{}", hint.format_summary());
    }
    if cold_pipelines_wanted_for(level, recovering(), f, named) {
        let _ = crate::pipeline::sweep_cold_now();
    }
    #[cfg(feature = "diagnostics")]
    placeline::pressure_log::summary();
}

/// What no pool names past which [`summary`] says what owns it.
const NO_POOL_HINT: u64 = 512 << 20;

/// The streaming pressure's level now, for the menu and the panel.
/// (LarpCity PR #5691.)
pub fn pressure_level() -> u32 {
    PRESSURE_LEVEL.load(Relaxed) as u32
}

/// The card's room now, for a setting that grows with it (`larp_hle::settings`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardRoom {
    /// What the process holds on the card ([`Figures::used`]).
    pub used: u64,
    /// What it may hold there ([`Figures::target`]).
    pub target: u64,
    /// The card is short now: the streaming pressure is up
    /// ([`pressure_level`]), or it is recovering from a spill ([`recovering`]).
    pub short: bool,
}

/// [`CardRoom`] now. `None` while the system reports no budget.
pub fn card_room() -> Option<CardRoom> {
    card_room_of(figures(), pressure_level(), recovering())
}

fn card_room_of(card: Option<Figures>, level: u32, recovering: bool) -> Option<CardRoom> {
    pressure_figures(card).map(|f| CardRoom { used: f.used, target: f.target(), short: level != 0 || recovering })
}

/// Cards whose budget is at most this may let cold host pipelines go for
/// what no pool names alone ([`cold_pipelines_wanted_for`]).
const COLD_PIPELINES_CARD: u64 = 12 << 30;
/// What no pool names, in thousandths of the budget, past which such a card
/// lets cold host pipelines go at pressure level 0.
const COLD_PIPELINES_NO_POOL_MILLI: u64 = 300;

/// Wave 5L: whether host pipelines no draw has used for minutes may be let
/// go (`crate::pipeline` `created::cold`). Each one drawn holds the driver's
/// shader code in the card's memory in no pool: over an hour or two of play
/// 17,000 drawn pipelines became 50,000 and what no pool names grew by 1.5
/// to 3 GB. Only under the streaming pressure (level 1 or more), a spill
/// recovery, or, on a card of at most 12 GiB, what no pool names past 30%
/// of the budget; never on a card with room at level 0. `named` is what the
/// account names on the card (`crate::hostmem` `Account::total`).
pub(crate) fn cold_pipelines_wanted_for(level: u32, recovering: bool, f: Figures, named: u64) -> bool {
    if f.budget == 0 {
        return false;
    }
    let no_pool = f.used.saturating_sub(named);
    level >= 1
        || recovering
        || (f.budget <= COLD_PIPELINES_CARD
            && u128::from(no_pool) * 1000 > u128::from(f.budget) * u128::from(COLD_PIPELINES_NO_POOL_MILLI))
}

/// [`cold_pipelines_wanted_for`] now. Reads the account (atomics and the
/// texture allocator's counts): for a sweep a second, not a draw.
pub(crate) fn cold_pipelines_wanted() -> bool {
    let level = pressure_level();
    let recovering = recovering();
    figures().is_some_and(|f| {
        // Level and recovery decide without reading the account.
        f.budget != 0 && (level >= 1 || recovering) || {
            let named = named(&crate::hostmem::now());
            cold_pipelines_wanted_for(level, recovering, f, named)
        }
    })
}

/// The title's band choice is the layer's: [`ask_texture_drop`] reaches it.
pub fn texture_drop_placed() {
    TEXTURE_DROP_PLACED.store(true, Relaxed);
}

/// The texture detail's line for the menu: empty when it takes effect.
pub fn texture_drop_status() -> String {
    if TEXTURE_DROP_PLACED.load(Relaxed) {
        String::new()
    } else {
        "not in effect: the title's band choice is not the layer's on this build".to_owned()
    }
}

/// Whether the streamed textures' heaps may grow by `bytes`: the use, with
/// heap growth, copy heap growth and copies admitted since the last look,
/// stays within the target (less the first-load headroom, [`FirstLoad`]).
/// With no figures, they may. Both texture and DEFAULT copy heap growth
/// since the DXGI sample are priced; published and in-flight slab capacity
/// are counted once in `crate::ownedslab::reserved` (VODKA v0.8.0
/// `cardmem.rs`, GPL-3.0-or-later).
pub(crate) fn may_grow(bytes: u64) -> bool {
    may_grow_after(look(), || crate::texheap::bytes().map(|[heaps, _]| heaps), crate::ownedslab::reserved(), bytes)
}

/// [`may_grow`] given the look, the texture heaps' bytes now and the copy
/// heaps reserved now.
fn may_grow_after(l: Look, heaps: impl FnOnce() -> Option<u64>, slabs: u64, bytes: u64) -> bool {
    let Some(f) = l.figures else { return true };
    let target = f
        .target()
        .saturating_sub(l.first_load.headroom(f.budget, first_load_asked()))
        .saturating_sub(crate::stream6::growth_margin(f.budget));
    // Heap growth can only add to the charge. Skip D3D12MA's budget lock
    // when the placement already fails, but always price it before admitting.
    let grown = || heaps().map_or(0, |heaps| heaps.saturating_sub(l.heaps));
    fits_growth(target, f.used, l.placed, grown, slabs.saturating_sub(l.slabs), bytes)
}

fn fits_growth(target: u64, used: u64, placed: u64, grown: impl FnOnce() -> u64, slabs: u64, bytes: u64) -> bool {
    let charge = u128::from(used) + u128::from(placed) + u128::from(slabs) + u128::from(bytes);
    charge <= u128::from(target) && charge + u128::from(grown()) <= u128::from(target)
}

/// Whether a copy of title memory of `bytes` may be made in the card's
/// memory instead of the PC's (`crate::shadow`): with it the use stays
/// under four fifths of the budget ([`placement_cap`]). Copies are made as
/// the world loads, before its textures and targets are on the card: the
/// fifth is theirs.
/// With no figures, it may. What was allowed since the frame's look is
/// counted with the use: a load makes many copies between two looks.
pub(crate) fn may_place(bytes: u64) -> bool {
    let mut look = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    refresh_look(&mut look);
    let Some(f) = look.figures else { return true };
    if bytes > look.room(f, crate::ownedslab::reserved()) {
        return false;
    }
    look.placed += bytes;
    true
}

/// On a card with more than 12 GiB the copies may go on to [`COPIES_LEAVE`]
/// under the target: four fifths of its budget are in use once the world is
/// there, and what a ride then streamed in stayed in the PC's memory, read over
/// the bus by every draw, with 3 GB of the card unused. As the world loads the
/// textures and targets still find their fifth: the copies take 1 GB of 16.
fn placement_room_since(f: Figures, placed: u64, upscaler: bool, features: u64, reserve: Option<u64>) -> u64 {
    let mut cap = copy_placement_cap(f.budget, upscaler, features, reserve);
    if f.budget > 12 << 30 && reserve.is_none() {
        cap = cap.max(f.target().saturating_sub(COPIES_LEAVE));
    }
    cap.saturating_sub(f.used.saturating_add(placed))
}

impl Look {
    /// Steps the sample of `frame` in: consecutive samples over the targets
    /// ([`Look::over_since`], [`Look::margin_since`]; a skipped frame restarts
    /// the runs) and the first-load window.
    fn record(&mut self, frame: u64, figures: Option<Figures>) {
        if frame < self.frame || frame > self.frame.saturating_add(1) {
            self.over_since = None;
            self.margin_since = None;
        }
        let valid = pressure_figures(figures);
        let run = |since: Option<u64>, over: bool| over.then(|| since.unwrap_or(frame));
        self.over_since = run(self.over_since, valid.is_some_and(|f| f.used > f.target()));
        self.margin_since = run(self.margin_since, valid.is_some_and(|f| f.used > f.base_target()));
        if let Some(f) = valid {
            self.first_load.step(frame, f, first_load_asked());
        }
        self.frame = frame;
        self.figures = figures;
    }

    /// Adapted from Testgithub-cpu's VODKA #1377 and VGLALALA's vodka-rdna
    /// 9cd83d07. Only a real budget overrun asks for level 4 without refusals.
    fn pressure_floor(&self) -> Option<u32> {
        let f = pressure_figures(self.figures)?;
        if f.over_budget() {
            return Some(MOST_PRESSURE);
        }
        Some(match self.margin_since {
            Some(first) if self.frame.saturating_sub(first) >= SUSTAINED_FRAMES - 1 => EMERGENCY,
            None if self.over_since.is_none() => 0,
            _ => CARD_OVER,
        })
    }

    /// Whether the card is past its target, but only by room that is kept
    /// for frame generation.
    fn only_fg_room(&self) -> bool {
        self.over_since.is_some() && self.margin_since.is_none()
    }

    /// Whether the card is over its budget, or over its target for two
    /// frames in a row: copies promoted to the card now would be demoted
    /// again (VODKA v0.8.0 `cardmem.rs` `demote_due`, GPL-3.0-or-later).
    fn demote_due(&self) -> bool {
        let Some(f) = pressure_figures(self.figures) else { return false };
        let sustained = self.over_since.is_some_and(|first| self.frame.saturating_sub(first) >= 2);
        f.over_budget() || sustained
    }

    /// The room copies may still take on the card: under the copy cap
    /// ([`copy_placement_cap`]) less the first-load headroom, with what was
    /// placed since the look and the copy heaps reserved since (`slabs`
    /// now, `crate::ownedslab::reserved`) counted (VODKA v0.8.0, GPL-3.0-or-later).
    fn room(&self, f: Figures, slabs: u64) -> u64 {
        // The small-card floor follows the configured features through loads.
        // Explicit overrides bypass the live stack, including on larger cards.
        let reserve = copy_admit_reserve();
        let upscaler = f.budget < SHARE_UNDER && copy_upscaler();
        let features = if reserve.is_none() { live_feature_reserve() } else { 0 };
        placement_room_since(f, self.placed, upscaler, features, reserve)
            .saturating_sub(slabs.saturating_sub(self.slabs))
            .saturating_sub(self.first_load.headroom(f.budget, first_load_asked()))
    }
}

/// The budget under which the first-load headroom applies by default.
const FIRST_LOAD_UNDER: u64 = 16 << 30;
/// The default first-load headroom.
const FIRST_LOAD_HEADROOM: u64 = 512 << 20;
/// Frames the window lasts once the use first comes within the headroom of
/// the target (half a minute to a minute of play).
const FIRST_LOAD_FRAMES: u64 = 1800;

/// `LARP_FIRST_LOAD_HEADROOM_MB`: the headroom kept under the target while
/// the world first loads ([`FirstLoad`]); `0` turns it off. Unset: 512 MiB
/// on a card whose budget is under 16 GiB, none on a larger one. Read
/// once, for the run.
fn first_load_asked() -> Option<u64> {
    static ASKED: std::sync::LazyLock<Option<u64>> = std::sync::LazyLock::new(|| {
        let asked = std::env::var("LARP_FIRST_LOAD_HEADROOM_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(|mib| mib.saturating_mul(1 << 20));
        tracing::info!(
            headroom_mb = asked.map(|b| b >> 20),
            "card memory: first-load headroom (LARP_FIRST_LOAD_HEADROOM_MB; unset: 512 MB under a 16 GB budget)"
        );
        asked
    });
    *ASKED
}

/// The first-load spike guard. As the world first loads the title makes
/// textures, copies and targets faster than the card's figures (one DXGI
/// sample a frame) and the streaming pressure (several frames to rise)
/// follow, and a 12 GB card went past its WDDM budget at startup, the
/// system moving allocations to the PC's memory for the rest of the
/// session (`pc_shared_mb` 0.18 -> 1.11 GB over an hour). While the window
/// lasts, texture heap growth ([`may_grow`]) and card copies ([`may_place`])
/// keep a headroom under their lines: a copy refused here goes to the PC's
/// memory and is moved back to the card by the placement line once the
/// card is calm (`placeline`). Nothing is dropped: the title's textures
/// keep every level. The window closes [`FIRST_LOAD_FRAMES`] frames after
/// the use first comes within the headroom of the target, so a card that
/// never gets near its target never pays for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FirstLoad {
    /// The frame the use first came within the headroom of the target.
    near_at: Option<u64>,
    done: bool,
}

impl FirstLoad {
    const NEW: FirstLoad = FirstLoad { near_at: None, done: false };

    /// The headroom for a card with `budget`: `asked` where set.
    fn headroom(&self, budget: u64, asked: Option<u64>) -> u64 {
        if self.done {
            return 0;
        }
        match asked {
            Some(bytes) => bytes,
            None if budget != 0 && budget < FIRST_LOAD_UNDER => FIRST_LOAD_HEADROOM,
            None => 0,
        }
    }

    fn step(&mut self, frame: u64, f: Figures, asked: Option<u64>) {
        let headroom = self.headroom(f.budget, asked);
        if self.done {
            return;
        }
        if headroom == 0 {
            self.done = true;
            return;
        }
        if self.near_at.is_none() && f.used.saturating_add(headroom) >= f.target() {
            self.near_at = Some(frame);
        }
        if self.near_at.is_some_and(|at| frame.saturating_sub(at) >= FIRST_LOAD_FRAMES) {
            self.done = true;
            tracing::info!(card_mb = f.used >> 20, "card memory: the first load settled; the first-load headroom is let go");
        }
    }
}

/// `LARP_COPY_ADMIT_RESERVE_MB`: the room copies leave under four fifths of
/// the budget ([`copy_placement_cap`]); `0` restores [`placement_cap`].
/// Read once, for the run.
fn copy_admit_reserve() -> Option<u64> {
    static RESERVE: std::sync::LazyLock<Option<u64>> = std::sync::LazyLock::new(|| {
        std::env::var("LARP_COPY_ADMIT_RESERVE_MB")
            .ok()?
            .trim()
            .parse::<u64>()
            .ok()
            .map(|mib| mib.saturating_mul(1 << 20))
    });
    *RESERVE
}

/// Copies keep room for an upscaler or frame generation that is on, and,
/// unless the legacy cap is asked for, for XeFG presenting.
/// (VODKA v0.7.7, GPL-3.0-or-later.)
fn copy_upscaler() -> bool {
    upscaler_on() || (copy_admit_reserve() != Some(0) && crate::xefg::presents())
}

// The XeSS swap chain owns the SDK-clamped multiplier even on frames
// where it presents no generated image. Keep that rate through a pause.
fn xefg_generated_each() -> u32 {
    if !crate::xefg::presents() {
        return 0;
    }
    static STARTUP: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    let startup = *STARTUP.get_or_init(|| {
        std::env::var("LARP_XESS_FG").ok()
            .and_then(|v| v.trim().trim_end_matches(['x', 'X']).trim().parse::<u32>().ok())
            .unwrap_or_else(crate::dlssfg::asked_xess_multiplier)
    });
    startup.min(crate::xefg::most()).saturating_sub(1)
}

// Use only published state under LOOK. switching(false) means the last
// successful denoiser was RR. An NR epoch excludes pending initialization.
// The running generator retains its count across presentation pauses.
fn live_feature_reserve() -> u64 {
    use crate::framewarp::WarpState;
    let rr = crate::rr::switching(false) && crate::rr::ready();
    let nr = crate::dlss::nr::epoch() != 0;
    let fg = if crate::dlssfg::running().is_some() { crate::dlssfg::generated_each() } else { 0 };
    let warp = crate::framewarp::overlay_stats().is_some_and(|s| {
        s.state == WarpState::Active || (s.state == WarpState::Ready && s.gpu_us != 0)
    });
    feature_reserve_bytes(rr, nr, fg.max(xefg_generated_each()), warp)
}

const NR_ROOM: u64 = 768 << 20;
const FG_BASE_ROOM: u64 = 512 << 20;
const FG_EXTRA_FRAME_ROOM: u64 = 128 << 20;
const FRAME_WARP_ROOM: u64 = 256 << 20;

/// Combined VRAM reserve for initialized NGX/Streamline/XeFG/Frame Warp
/// features whose internal runtime allocations are outside `hostmem` pools.
/// Stacked features add up (e.g. RR + NR + 4x MFG + Frame Warp = 2,304 MiB)
/// while idle/off runs reserve 0 bytes.
fn feature_reserve_bytes(rr: bool, nr: bool, fg_generated_each: u32, frame_warp: bool) -> u64 {
    let mut reserve = 0u64;
    if rr {
        reserve += UPSCALER_ROOM;
    }
    if nr {
        reserve += NR_ROOM;
    }
    if fg_generated_each > 0 {
        let extra = u64::from(fg_generated_each.saturating_sub(1).min(2));
        reserve += FG_BASE_ROOM + extra * FG_EXTRA_FRAME_ROOM;
    }
    if frame_warp {
        reserve += FRAME_WARP_ROOM;
    }
    reserve
}

/// Keep the placement reserve separate from texture pressure and compaction.
/// An explicit zero restores the original cap, including its RR/FG allowance.
fn copy_placement_cap(budget: u64, upscaler: bool, features: u64, reserve: Option<u64>) -> u64 {
    let room = match reserve {
        Some(0) => return placement_cap(budget, upscaler),
        Some(bytes) => bytes,
        None if budget >= SHARE_UNDER => features,
        None if upscaler => features.max(768 << 20),
        None => features.max(512 << 20),
    };
    (budget / 10 * 8).saturating_sub(room).max(budget / 2)
}

/// What the copies leave on a card under [`SHARE_UNDER`] for Ray
/// Reconstruction or frame generation, past the fifth: their own targets
/// and input copies, and what NGX and Streamline make for themselves, which
/// no pool names. An estimate, not a measurement: at a 1440p render the
/// guides are about 100 MB and frame generation's input copies 30 to 45 MB
/// a frame held, and the runtimes' own share is not reported.
const UPSCALER_ROOM: u64 = 512 << 20;

/// The use the copies placed on the card may bring the card's to: four
/// fifths of the budget, less [`UPSCALER_ROOM`] on a card under
/// [`SHARE_UNDER`] with Ray Reconstruction or frame generation on. A copy
/// past it is placed in the PC's memory, which costs reads over the bus;
/// past the budget the system pages and the device is removed.
fn placement_cap(budget: u64, upscaler: bool) -> u64 {
    let cap = budget / 10 * 8;
    if upscaler && budget < SHARE_UNDER { cap.saturating_sub(UPSCALER_ROOM) } else { cap }
}

/// Reserve placement headroom for reconstruction, frame generation and warp.
fn upscaler_on() -> bool {
    crate::rr::ready() || crate::dlssfg::generated_each() > 0 || crate::dlssfg::dlss_wanted()
        || (small_card_headroom() && extra_upscaler(crate::dlss::nr::epoch(), crate::framewarp::active(), crate::xefg::on()))
}

fn extra_upscaler(nr_epoch: u64, warp: bool, xefg: bool) -> bool {
    nr_epoch != 0 || warp || xefg
}

pub(crate) fn small_card_headroom() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::optimization("LARP_SMALL_CARD_HEADROOM"))
}

/// Start checking for stranded texture memory once sampled use passes the
/// copy placement cap, or sooner if the card is within 256 MiB of its target.
/// A copy can still spill earlier because [`may_place`] also counts the
/// request and placements since the sample. Adapted from Arkenoz's VODKA #1008.
///
/// While an idle rollback runs ([`idle_rollback`]) a card over
/// [`SHARE_UNDER`] checks at any use: the stranded space has stayed past its
/// floor for seconds, and the calm compaction slices drain it. A tight card
/// keeps its threshold (its GPU detile arenas go by it); it already checks
/// from 72% of its budget, where the rollback lowers the slack it waits for
/// (`crate::texheap::compaction_wanted`).
pub(crate) fn compaction_threshold(f: Figures) -> u64 {
    rollback_threshold(f, idle_rollback()).unwrap_or_else(|| compaction_threshold_for(f, f.budget < SHARE_UNDER && upscaler_on()))
}

/// [`compaction_threshold`] while an idle rollback runs (`rolling`): none
/// on a card over [`SHARE_UNDER`], the usual one on a tight card.
fn rollback_threshold(f: Figures, rolling: bool) -> Option<u64> {
    (rolling && f.budget >= SHARE_UNDER).then_some(0)
}

// ---------------------------------------------------------------------------
// Idle heap rollback (Tequila v0.4.4 Wave D).
//
// The streamed textures' heaps (`crate::texheap`) go back only when empty,
// and the compaction that empties them (`crate::mips` `compact`) checks only
// near the placement cap. Under that, the space a scene leaves behind stays
// held: daytime textures' heaps at dusk, once night's streetlamp shadows and
// emissives have streamed in, or a heavy scene's after Photo Mode, an
// elevator or a scene change ("FreeH" 867 MB in a steady run on a 16 GB
// card). When the stranded space stays past a floor by the card's size for
// [`ROLLBACK_IDLE_MS`] (less near target), the calm slices (at most 8 MiB and 12
// textures a look, never a new heap) move the textures of the sparsest heaps
// into fuller ones; each emptied heap goes back after the fence of the last
// list that names its textures. Paced: at most [`ROLLBACK_BLOCKS_PER_SECOND`]
// blocks a second; a heap made meanwhile (the title wants the room) or
// [`ROLLBACK_FUTILE_MS`] without one given back rests it for
// [`ROLLBACK_REST_MS`]. The floor stays as a warm reserve, at least three
// blocks: the allocator's own empty spare per pool among them.

/// How long the stranded space stays past its floor before a rollback.
const ROLLBACK_IDLE_MS: u64 = 8_000;
/// Give the worker a head start on larger cards nearing the target.
/// Still wait out short bursts and stop on renewed heap growth.
const ROLLBACK_WARM_MS: u64 = 3_000;
/// The most heap bytes, in blocks, a rollback gives back each second.
const ROLLBACK_BLOCKS_PER_SECOND: u64 = 2;
/// A rollback that gave nothing back for this long rests.
const ROLLBACK_FUTILE_MS: u64 = 5_000;
/// How long a rollback rests after a heap was made or after a futile run.
const ROLLBACK_REST_MS: u64 = 15_000;

/// The stranded space a card keeps as its warm reserve: 128 MiB under
/// [`SHARE_UNDER`] (8 to 10 GB cards), 192 MiB through 12 GiB (6 compact
/// 32 MiB blocks), 320 MiB through 16 GiB, 384 MiB on larger ones, and
/// never under three of the allocator's blocks.
fn rollback_floor(budget: u64, block: u64) -> u64 {
    let floor = if budget < SHARE_UNDER {
        128 << 20
    } else if budget <= 12 << 30 {
        192 << 20
    } else if budget <= 16 << 30 {
        320 << 20
    } else {
        384 << 20
    };
    floor.max(block.saturating_mul(3))
}

/// The rollback's state, stepped once a frame ([`pressure_tick`]).
#[derive(Debug, Default)]
struct Rollback {
    /// Since when the stranded space has stayed at or past the floor.
    above_since: Option<u64>,
    /// The second being paced: its start and the heaps' bytes then.
    second: Option<(u64, u64)>,
    /// The heaps' bytes at the last step of a rollback, and when the last
    /// heap went back (or the rollback began).
    last_heaps: u64,
    progress_at: u64,
    /// No rollback before this.
    rest_until: u64,
    /// The stranded space the card has room for ([`Figures::spare`]).
    spare: u64,
    /// Rollbacks begun and heap bytes given back in them, for the summary.
    starts: u64,
    released: u64,
}

impl Rollback {
    const NEW: Self =
        Rollback { above_since: None, second: None, last_heaps: 0, progress_at: 0, rest_until: 0, spare: 0, starts: 0, released: 0 };

    fn end(&mut self) {
        self.above_since = None;
        self.second = None;
    }

    fn rest(&mut self, now: u64) {
        self.end();
        self.rest_until = now.saturating_add(ROLLBACK_REST_MS);
    }

    /// Whether the compaction may give heaps back now, for the texture heaps'
    /// bytes `heaps`, `taken` of them, a card of `budget` and the allocator's
    /// `block`.
    fn step(&mut self, now: u64, budget: u64, heaps: u64, taken: u64, block: u64, idle_ms: u64) -> bool {
        if self.second.is_some() {
            if heaps > self.last_heaps {
                // A heap was made: the title wants the room. Never trade one
                // heap made for one given back.
                self.rest(now);
                return false;
            }
            if heaps < self.last_heaps {
                self.released += self.last_heaps - heaps;
                self.progress_at = now;
            }
            self.last_heaps = heaps;
        }
        let stranded = heaps.saturating_sub(taken);
        if budget == 0 || block == 0 || now < self.rest_until || stranded < rollback_floor(budget, block).max(self.spare) {
            self.end();
            return false;
        }
        let since = *self.above_since.get_or_insert(now);
        if self.second.is_none() && now.saturating_sub(since) < idle_ms {
            return false;
        }
        let Some((start, at_start)) = self.second else {
            self.starts += 1;
            self.second = Some((now, heaps));
            self.last_heaps = heaps;
            self.progress_at = now;
            return true;
        };
        if now.saturating_sub(self.progress_at) >= ROLLBACK_FUTILE_MS {
            self.rest(now);
            return false;
        }
        let (start, at_start) = if now.saturating_sub(start) >= 1_000 { (now, heaps) } else { (start, at_start) };
        self.second = Some((start, at_start));
        at_start.saturating_sub(heaps) < block.saturating_mul(ROLLBACK_BLOCKS_PER_SECOND)
    }
}

static ROLLBACK: Mutex<Rollback> = Mutex::new(Rollback::NEW);
/// [`Rollback::step`]'s answer, read without a lock by the compaction.
static ROLLING_BACK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether an idle rollback runs now (module section above): the texture
/// heaps' compaction then works under the placement cap.
pub(crate) fn idle_rollback() -> bool {
    ROLLING_BACK.load(Relaxed)
}

fn rollback_tick(card: Option<Figures>, [heaps, taken]: [u64; 2]) {
    let Ok(mut r) = ROLLBACK.try_lock() else { return };
    let (budget, spare) = pressure_figures(card).map_or((0, 0), |f| (f.budget, f.spare()));
    r.spare = spare;
    let delay = if card.is_some_and(|f| f.trim_cold()) { ROLLBACK_WARM_MS } else { ROLLBACK_IDLE_MS };
    let on = r.step(crate::host::now_ms(), budget, heaps, taken, crate::texheap::block(), delay);
    // This mutex serializes the only writers. Leave the cache line shared
    // with the mip worker on steady frames.
    if on != idle_rollback() {
        ROLLING_BACK.store(on, Relaxed);
        tracing::debug!(
            on,
            stranded_mb = heaps.saturating_sub(taken) >> 20,
            released_mb = r.released >> 20,
            "card memory: idle texture heap rollback"
        );
    }
}

/// Rollbacks begun and the heap bytes they gave back, for the summary.
fn rollback_counts() -> [u64; 2] {
    let r = ROLLBACK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    [r.starts, r.released]
}

pub(crate) fn compaction_threshold_for(f: Figures, upscaler: bool) -> u64 {
    f.target().saturating_sub(256 << 20).min(placement_cap(f.budget, upscaler))
}

pub(crate) fn placement_room() -> u64 {
    let look = look();
    look.figures.map_or(0, |f| look.room(f, crate::ownedslab::reserved()))
}

/// Whether the host copies of the title's alias pool share memory as the
/// title's resources share pages (`crate::poolheap`): by default only on a
/// card whose budget is under [`SHARE_UNDER`]. Sharing saves memory and
/// nothing else (about 2.5 GiB on a 12 to 16 GB card), and the shared copies
/// alias one another, so a card with room keeps a host copy of its own for
/// each resource. `LARP_ALIAS_SHARE=1` (or `on`, `true`, `yes`) or `0` (or
/// `off`, `false`, `no`) chooses it only on eligible cards. Where Beer RR
/// is asked for the pool is not shared unless that asks for it: Beer RR
/// cannot run beside it ([`alias_allowed`]). Restored
/// from VODKA v0.7.7 (`cardmem.rs`, `share_pool`), GPL-3.0-or-later.
///
/// Until the first figures there are this says no without settling; after
/// them it holds for the run: the budget moves while the title runs, and a
/// pool laid out is not taken apart.
pub(crate) fn share_pool() -> bool {
    static ASKED: std::sync::LazyLock<Option<bool>> =
        std::sync::LazyLock::new(|| share_asked(std::env::var("LARP_ALIAS_SHARE").ok().as_deref()));
    match SHARE_POOL.get() {
        Some(&share) => share,
        None => pressure_figures(figures()).is_some_and(|f| {
            *SHARE_POOL.get_or_init(|| {
                let beer = crate::rrraw::state::requested();
                let share = alias_allowed(f, dedicated_bytes(), *ASKED, beer);
                if beer && !share && alias_allowed(f, dedicated_bytes(), *ASKED, false) {
                    tracing::info!("alias pool: not shared on this small card, Beer RR is asked for");
                }
                share
            })
        }),
    }
}

/// Whether the alias pool shares placed resources this run (Beer RR refuses then).
pub fn share_pool_active() -> bool {
    share_pool()
}

static SHARE_POOL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Only a settled decision may bypass registration. Until the device
/// reports a budget, early members may still be needed on a small card.
pub(crate) fn alias_disabled() -> bool {
    SHARE_POOL.get() == Some(&false)
}

// A launch cap or another process's allocations can put a large card
// below the threshold. Never use those to opt it into overlapping heaps.
// Beer RR keeps rays in memory of its own between the title's passes and does
// not start beside a shared pool: asked for, it goes before the saving.
fn alias_allowed(f: Figures, dedicated: u64, asked: Option<bool>, beer: bool) -> bool {
    asked.unwrap_or(!beer) && f.budget != 0 && share_by_budget(f.budget.max(f.system).max(dedicated))
}

/// [`share_pool`]'s reading of `LARP_ALIAS_SHARE`: `Some` only when it says
/// on or off explicitly.
fn share_asked(v: Option<&str>) -> Option<bool> {
    match v.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "yes") => Some(true),
        Some("0" | "off" | "false" | "no") => Some(false),
        _ => None,
    }
}

/// [`share_pool`]'s default for a card with `budget`.
fn share_by_budget(budget: u64) -> bool {
    budget < SHARE_UNDER
}

/// Whether the card's budget is under [`SHARE_UNDER`] (e.g. 8 GB GPUs),
/// independent of `LARP_ALIAS_SHARE`: used to pick smaller streamed-texture
/// pool blocks to curb heap slack and WDDM paging near the VRAM budget.
pub(crate) fn tight_budget() -> bool {
    tight_budget_with(figures)
}

pub(crate) fn tight_budget_with(sample: impl FnOnce() -> Option<Figures>) -> bool {
    static TIGHT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    match TIGHT.get() {
        Some(&tight) => tight,
        None => sample().is_some_and(|f| *TIGHT.get_or_init(|| f.budget < SHARE_UNDER)),
    }
}

/// The budget under which a card counts as tight ([`tight_budget`]) and
/// under which the alias pool's host copies share memory by default
/// ([`share_pool`]): as a Series S, with a host copy each, the layer held
/// 9.4 to 9.7 GB on the card. (The system's budget is under the card's
/// size: a card of 10 GB has about 9.)
const SHARE_UNDER: u64 = 10 << 30;

// What was given up and what went past the target, since the last line.
const LOOKS: usize = 0;
const LOOKS_OVER: usize = 1;
/// Kept textures dropped for the target, and their bytes.
pub(crate) const KEPT_DROPPED: usize = 2;
pub(crate) const KEPT_DROPPED_BYTES: usize = 3;
/// Textures placed in a heap made past the target (no room in the heaps
/// there were), and textures larger than a heap, given one of their own.
pub(crate) const PAST_TARGET: usize = 4;
pub(crate) const OWN_HEAP: usize = 5;
/// Streamed textures placed; those of them placed on 4 KiB, and the bytes
/// that took less than the default alignment would have
/// (`crate::texheap`).
pub(crate) const PLACED: usize = 6;
pub(crate) const PLACED_SMALL: usize = 7;
pub(crate) const PLACED_SMALL_SAVED: usize = 8;
const COUNTS: usize = 9;

static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

/// Counts `n` of `what` (one of the constants above).
pub(crate) fn add(what: usize, n: u64) {
    COUNT[what].fetch_add(n, Relaxed);
}

/// The budget's part of the account's line (`crate::hostmem` `line`), with
/// `kept` bytes of kept textures and the account `a`; the counts are since
/// the last call.
pub(crate) fn line(a: &crate::hostmem::Account, kept: u64) -> String {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].swap(0, Relaxed));
    let mb = |b: u64| b >> 20;
    let Some(f) = figures() else {
        return "; the card's budget: the system reports no figures, so nothing is bounded".to_owned();
    };
    let mut by = [0u64; CLASSES.len()];
    for (pool, bytes) in a.largest(crate::hostmem::Place::Card) {
        by[class(pool) as usize] += bytes;
    }
    // The kept textures are the streamed pool's cache; the heaps' free
    // space is nobody's.
    let kept = kept.min(by[Class::TitleDemand as usize]);
    by[Class::TitleDemand as usize] -= kept;
    by[Class::Cache as usize] += kept + a.free[crate::hostmem::Place::Card as usize];
    let named: u64 = by.iter().sum();
    by[Class::Required as usize] += (f.used + crate::texheap::ready()).saturating_sub(named);
    let classes = CLASSES.iter().map(|&(class, name)| format!("{name} {}", mb(by[class as usize]))).collect::<Vec<_>>().join(", ");
    let heaps = crate::texheap::blocks().map_or(String::new(), |[blocks, pooled, all, taken]| {
        let [moved, moved_bytes, dropped, no_room] = crate::mips::compacted();
        format!(
            "; the streamed textures' heaps: {blocks} blocks ({} MB pooled, {} MB of them taken), {} MB in heaps of one \
             texture; compacted since the start: {moved} textures moved ({} MB), {dropped} kept ones dropped from \
             sparse heaps, {no_room} moves with no room",
            mb(pooled),
            mb(taken),
            mb(all.saturating_sub(pooled)),
            mb(moved_bytes)
        )
    });
    format!(
        "; the card's budget: target {} of a budget of {}{}, the use {} it by {}; by class: {classes} (what no pool names \
         is with the required){heaps}; since the last line: {} of {} looks over the target, {} kept textures dropped for \
         it ({} MB), {} textures placed in a heap made past it, {} given a heap of their own; of {} streamed textures \
         placed {} on 4 KiB, {} MB less than at 64 KiB",
        mb(f.target()),
        mb(f.budget),
        if f.budget < f.system { " (--card-budget)" } else { "" },
        if f.used > f.target() { "over" } else { "under" },
        mb(f.used.abs_diff(f.target())),
        c[LOOKS_OVER],
        c[LOOKS],
        c[KEPT_DROPPED],
        mb(c[KEPT_DROPPED_BYTES]),
        c[PAST_TARGET],
        c[OWN_HEAP],
        c[PLACED],
        c[PLACED_SMALL],
        mb(c[PLACED_SMALL_SAVED]),
    ) + &commit::summary_line()
        + &trim::summary_line()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_figure_reads_cannot_extend_a_frame_or_load_sample() {
        let at = Instant::now();
        assert!(!sample_current(7, None, 7, at));
        assert!(sample_current(7, Some(at), 7, at + HELD / 2));
        assert!(!sample_current(7, Some(at), 8, at));
        assert!(!sample_current(7, Some(at), 7, at + HELD));
    }

    #[test]
    fn skipping_large_card_upscaler_checks_preserves_placement_and_compaction() {
        for budget in [SHARE_UNDER, 12 * GIB, 16 * GIB, 24 * GIB] {
            let f = Figures { budget, system: budget, used: budget / 2 };
            for reserve in [None, Some(0), Some(512 << 20)] {
                assert_eq!(placement_room_since(f, 123, true, 0, reserve), placement_room_since(f, 123, false, 0, reserve));
            }
            assert_eq!(compaction_threshold_for(f, true), compaction_threshold_for(f, false));
        }
    }

    const GIB: u64 = 1 << 30;
    /// A Series S-like budget: what the system gives an 8 GB card.
    const EIGHT_GB_BUDGET: u64 = 71 * GIB / 10;

    #[test]
    fn zero_budget_skips_pressure_sampling_but_keeps_refusals() {
        let invalid = Figures { budget: 0, system: 0, used: 4 * GIB };
        let sample = pressure_figures(Some(invalid));
        assert!(sample.is_none());
        assert_eq!(shortage(7, 2, GIB, sample.map(|f| f.target())), 7);
        let valid = Figures { budget: 3 * GIB, system: 3 * GIB, ..invalid };
        assert!(pressure_figures(Some(valid)).is_some_and(|f| f.used > f.target()));
        assert_eq!(adaptive_tight_budget(5300 << 20, 6 * GIB, true), (6 * GIB) * 85 / 100);
        assert_eq!(adaptive_tight_budget(5300 << 20, 6 * GIB, false), 5300 << 20);
        assert_eq!(adaptive_tight_budget(11 * GIB, 12 * GIB, true), 11 * GIB);
    }

    #[test]
    fn growth_counts_copies_since_sample() {
        assert!(fits_growth(100, 70, 10, || 15, 0, 5));
        assert!(!fits_growth(100, 70, 10, || 15, 0, 6));
        assert!(fits_growth(100, 70, 0, || 15, 0, 6));
        assert!(!fits_growth(100, 70, 0, || 15, 1, 15));
        assert!(!fits_growth(u64::MAX, u64::MAX, 1, || 0, 0, 1));
    }

    /// A look past the first load (no first-load headroom).
    fn settled(figures: Option<Figures>) -> Look {
        Look { figures, first_load: FirstLoad { near_at: None, done: true }, ..Look::default() }
    }

    #[test]
    fn impossible_growth_and_missing_figures_skip_allocator_queries() {
        let f = Figures { budget: 15 * GIB, system: 15 * GIB, used: 14 * GIB };
        let room = f.target() - f.used;
        assert!(!may_grow_after(settled(Some(f)), || unreachable!(), 1, room));
        assert!(may_grow_after(settled(None), || unreachable!(), 0, GIB));
        assert!(!may_grow_after(settled(Some(f)), || Some(1), 0, room));
        assert!(may_grow_after(settled(Some(f)), || Some(0), 0, room));
    }

    #[test]
    fn heap_growth_check_counts_copies_admitted_since_the_look() {
        let f = Figures { budget: 8 * GIB, system: 8 * GIB, used: 6 * GIB };
        let room = f.target() - f.used;
        // 64 MiB of heap growth since the look, and copies admitted since.
        let grown = 64 << 20;
        let at_look = GIB;
        let heaps = Some(at_look + grown);
        let mut l = Look { heaps: at_look, ..settled(Some(f)) };
        assert!(may_grow_after(l, || heaps, 0, room - grown));
        l.placed = 1;
        assert!(!may_grow_after(l, || heaps, 0, room - grown));
        assert!(may_grow_after(l, || heaps, 0, room - grown - 1));
        // No figures: the system reports none, so growth is allowed.
        assert!(may_grow_after(settled(None), || heaps, u64::MAX, u64::MAX));
    }

    #[test]
    fn slab_growth_and_in_flight_capacity_are_priced_once() {
        let slab = 16 << 20;
        let mut f = Figures { budget: 8 * GIB, system: 8 * GIB, used: 0 };
        f.used = f.target() - slab - 3;
        let l = Look { slabs: GIB, heaps: GIB, placed: 1, ..settled(Some(f)) };
        assert!(may_grow_after(l, || Some(GIB + 2), GIB, slab));
        assert!(!may_grow_after(l, || Some(GIB + 2), GIB + slab, slab));
        assert!(may_grow_after(l, || Some(GIB + 2), GIB + slab, 0));
        assert!(!may_grow_after(l, || Some(GIB + 2), GIB + slab, 1));
        // Slabs let go since the look are no room of their own.
        assert!(may_grow_after(l, || Some(GIB + 2), 0, slab));
    }

    #[test]
    fn copies_count_copy_heaps_reserved_since_the_look() {
        let f = Figures { budget: 16 * GIB, system: 16 * GIB, used: 4 * GIB };
        let l = Look { slabs: GIB, ..settled(Some(f)) };
        let room = l.room(f, GIB);
        assert_eq!(l.room(f, GIB + (64 << 20)), room - (64 << 20));
        assert_eq!(l.room(f, 0), room);
        assert_eq!(l.room(f, u64::MAX), 0);
    }

    #[test]
    fn demotion_needs_consecutive_samples_or_the_budget() {
        let mut l = Look::default();
        let mut f = Figures { budget: 6 * GIB, system: 6 * GIB, used: 0 };
        f.used = f.target() + 1;
        for frame in [1, 1, 2, 4, 5] {
            l.record(frame, Some(f));
            assert!(!l.demote_due());
        }
        l.record(6, Some(f));
        assert!(l.demote_due());
        l.record(7, None);
        assert!(!l.demote_due());
        l.record(8, Some(Figures { used: f.budget + 1, ..f }));
        assert!(l.demote_due(), "over the budget at once");
        l.record(9, Some(Figures { budget: 0, ..f }));
        assert!(!l.demote_due(), "no usable budget");
        // Any card: a 12 GB card over its target for two frames too.
        let twelve = Figures { budget: 11 * GIB, system: 11 * GIB, used: 11 * GIB - 1 };
        for frame in 10..13 {
            l.record(frame, Some(twelve));
        }
        assert!(l.demote_due());
    }

    #[test]
    fn the_first_load_keeps_a_headroom_until_it_settles() {
        let twelve = Figures { budget: 11 * GIB, system: 11 * GIB, used: 3 * GIB };
        let mut w = FirstLoad::NEW;
        assert_eq!(w.headroom(twelve.budget, None), FIRST_LOAD_HEADROOM);
        assert_eq!(w.headroom(16 * GIB, None), 0, "a 16 GB card never pays for it");
        assert_eq!(w.headroom(0, None), 0);
        assert_eq!(w.headroom(24 * GIB, Some(256 << 20)), 256 << 20, "an explicit headroom applies to any card");
        // Far from the target: the window stays open however long it takes.
        for frame in 0..10_000 {
            w.step(frame, twelve, None);
        }
        assert_eq!(w, FirstLoad::NEW);
        // The world loads: the use comes within the headroom of the target.
        let near = Figures { used: twelve.target() - FIRST_LOAD_HEADROOM, ..twelve };
        w.step(10_000, near, None);
        assert_eq!(w.near_at, Some(10_000));
        for frame in 10_001..10_000 + FIRST_LOAD_FRAMES {
            w.step(frame, twelve, None);
            assert_eq!(w.headroom(twelve.budget, None), FIRST_LOAD_HEADROOM);
        }
        w.step(10_000 + FIRST_LOAD_FRAMES, twelve, None);
        assert!(w.done);
        assert_eq!(w.headroom(twelve.budget, None), 0);
        // Turned off, or a card past it: done at the first sample.
        let mut off = FirstLoad::NEW;
        off.step(0, twelve, Some(0));
        assert!(off.done);
        let mut roomy = FirstLoad::NEW;
        roomy.step(0, Figures { budget: 16 * GIB, system: 16 * GIB, used: 15 * GIB }, None);
        assert!(roomy.done);
    }

    #[test]
    fn eight_to_twelve_gb_cards_keep_the_first_load_headroom() {
        let w = FirstLoad::NEW;
        for budget in [7064 << 20, 8 * GIB, SHARE_UNDER, 12 * GIB, 15 * GIB] {
            assert_eq!(w.headroom(budget, None), FIRST_LOAD_HEADROOM, "budget {}", budget >> 20);
        }
        for budget in [0, FIRST_LOAD_UNDER, 24 * GIB] {
            assert_eq!(w.headroom(budget, None), 0, "budget {}", budget >> 20);
        }
    }

    #[test]
    fn the_first_load_headroom_lowers_growth_and_copy_room() {
        let mut f = Figures { budget: 11 * GIB, system: 11 * GIB, used: 0 };
        f.used = f.target() - FIRST_LOAD_HEADROOM;
        let loading = Look { figures: Some(f), ..Look::default() };
        let after = settled(Some(f));
        assert!(!may_grow_after(loading, || None, 0, 1));
        assert!(may_grow_after(after, || None, 0, FIRST_LOAD_HEADROOM));
        let f = Figures { used: 4 * GIB, ..f };
        let (loading, after) = (Look { figures: Some(f), ..loading }, settled(Some(f)));
        assert_eq!(loading.room(f, 0), after.room(f, 0) - FIRST_LOAD_HEADROOM);
    }

    #[cfg(windows)]
    #[test]
    fn summary_samples_process_and_system_memory() {
        let [ram, committed, ram_free, commit_free] = host_memory_mb();
        assert!(ram.is_some_and(|mb| mb > 0));
        assert!(committed.is_some());
        assert!(ram_free.is_some());
        assert!(commit_free.is_some());
    }

    #[test]
    fn budget_window_pairs_each_use_with_its_effective_budget_and_resets_after_reporting() {
        let mut window = BudgetWindow::EMPTY;
        let f = Figures { budget: 7 * GIB, system: 8 * GIB, used: 7 * GIB - (16 << 20) };
        assert!(window.observe(1, Some(f), 2).is_none());
        assert_eq!(window.min_headroom_mb, Some(16));
        let capped = Figures { budget: 5 * GIB, used: 5 * GIB, ..f };
        assert!(window.observe(2, Some(capped), 0).is_none());
        assert_eq!(window.min_headroom_mb, Some(0));
        assert!(window.observe(3, Some(Figures { used: capped.used + 1, ..capped }), 4).is_none());
        let recovered = Figures { used: f.target(), ..f };
        let (last, report) = window.observe(SUMMARY_FRAMES, Some(recovered), 1).unwrap();
        assert_eq!(last.used, f.target());
        assert_eq!(report.min_headroom_mb, Some(-1));
        assert_eq!((report.samples, report.over_target, report.at_budget, report.refused), (4, 3, 2, 7));
        assert_eq!(report.peak_used, 7 * GIB - (16 << 20));
        assert_eq!(window, BudgetWindow::EMPTY);
        let (_, next) = window.observe(2 * SUMMARY_FRAMES, Some(f), 0).unwrap();
        assert_eq!((next.samples, next.min_headroom_mb, next.refused, next.peak_used), (1, Some(16), 0, f.used));
    }

    #[test]
    fn budget_window_retains_refusals_and_prior_samples_until_a_valid_summary() {
        let mut window = BudgetWindow::EMPTY;
        let f = Figures { budget: 7 * GIB, system: 8 * GIB, used: 7 * GIB + 1 };
        assert!(window.observe(1, Some(f), 0).is_none());
        assert!(window.observe(SUMMARY_FRAMES, None, 12).is_none());
        assert!(window.observe(2 * SUMMARY_FRAMES, Some(Figures { budget: 0, ..f }), 3).is_none());
        let (_, report) = window.observe(3 * SUMMARY_FRAMES, Some(Figures { used: 0, ..f }), 0).unwrap();
        assert_eq!((report.samples, report.over_target, report.at_budget, report.refused), (2, 1, 1, 15));
        assert_eq!(report.peak_used, 7 * GIB + 1, "a skipped sample does not reset the peak");
        assert_eq!(report.min_headroom_mb, Some(-1));
    }

    #[test]
    fn nr_warp_and_xefg_each_reserve_small_card_headroom() {
        let budget = 7 << 30;
        assert!(!extra_upscaler(0, false, false));
        for active in [extra_upscaler(1, false, false), extra_upscaler(0, true, false), extra_upscaler(0, false, true)] {
            assert_eq!(placement_cap(budget, active) + UPSCALER_ROOM, placement_cap(budget, false));
        }
    }

    #[test]
    fn an_eight_gb_card_keeps_room_for_the_upscaler_and_frame_generation() {
        let plain = placement_cap(EIGHT_GB_BUDGET, false);
        let upscaled = placement_cap(EIGHT_GB_BUDGET, true);
        assert_eq!(plain, EIGHT_GB_BUDGET / 10 * 8, "with neither on, as before");
        assert_eq!(plain - upscaled, UPSCALER_ROOM);
        // LARP_COPY_ADMIT_RESERVE_MB=0: the legacy cap, as before.
        let legacy = Some(0);
        let f = Figures { budget: EIGHT_GB_BUDGET, system: EIGHT_GB_BUDGET, used: 4 * GIB };
        assert_eq!(placement_room_since(f, 0, true, 0, legacy), upscaled - 4 * GIB);
        assert_eq!(placement_room_since(f, 0, false, 0, legacy), plain - 4 * GIB);
        // A placement that fits under four fifths but eats the upscaler's room is refused.
        let f = Figures { used: upscaled, ..f };
        assert_eq!(placement_room_since(f, 0, true, 0, legacy), 0);
        assert!(placement_room_since(f, 0, false, 0, legacy) >= UPSCALER_ROOM);
        // The default (VODKA v0.7.7) leaves 256 MiB more with frame generation on.
        assert_eq!(placement_room_since(f, 0, true, 0, None), 0);
        let f = Figures { used: 4 * GIB, ..f };
        assert_eq!(placement_room_since(f, 0, true, 0, None), upscaled - 4 * GIB - (256 << 20));
        assert_eq!(placement_room_since(f, 0, false, 0, None), plain - 4 * GIB - (512 << 20));
    }

    // Ported from VODKA v0.7.7 (GPL-3.0-or-later), with our legacy cap's
    // upscaler room kept for the compaction threshold.
    #[test]
    fn eight_gb_copy_floor_survives_loading_before_rr_or_fg_initializes() {
        let base = EIGHT_GB_BUDGET / 10 * 8;
        let idle = feature_reserve_bytes(false, false, 0, false);
        assert_eq!(copy_placement_cap(EIGHT_GB_BUDGET, true, idle, None), base - (768 << 20));
        assert_eq!(copy_placement_cap(EIGHT_GB_BUDGET, false, idle, None), base - (512 << 20));
    }

    #[test]
    fn feature_reserve_scales_across_stacked_ngx_and_fg_features() {
        assert_eq!(feature_reserve_bytes(false, false, 0, false), 0);
        assert_eq!(feature_reserve_bytes(true, false, 0, false), 512 << 20);
        assert_eq!(feature_reserve_bytes(false, true, 0, false), 768 << 20);
        assert_eq!(feature_reserve_bytes(false, false, 1, false), 512 << 20);
        assert_eq!(feature_reserve_bytes(false, false, 2, false), 640 << 20);
        assert_eq!(feature_reserve_bytes(false, false, 3, false), 768 << 20);
        assert_eq!(feature_reserve_bytes(false, false, 0, true), 256 << 20);
        // Stacked RR + NR + 4x MFG + Frame Warp reserves 2,304 MiB.
        assert_eq!(feature_reserve_bytes(true, true, 3, true), 2304 << 20);
    }

    #[test]
    fn feature_reserve_applies_to_12gb_and_16gb_cards_and_respects_floor_and_env() {
        let stacked = feature_reserve_bytes(true, true, 3, true);
        for budget in [11 * GIB, 15 * GIB, 16 * GIB, 24 * GIB] {
            let base = budget / 10 * 8;
            assert_eq!(copy_placement_cap(budget, false, 0, None), base);
            assert_eq!(copy_placement_cap(budget, true, stacked, None), base - stacked);
            // Explicit LARP_COPY_ADMIT_RESERVE_MB=0 restores stock placement_cap.
            assert_eq!(copy_placement_cap(budget, true, stacked, Some(0)), base);
            assert_eq!(
                copy_placement_cap(budget, true, stacked, Some(1024 << 20)),
                base - (1024 << 20)
            );
        }
        // Tight cards keep at least the 512 / 768 MiB floor and clamp at budget / 2.
        let small = 6 * GIB;
        assert_eq!(copy_placement_cap(small, false, 256 << 20, None), small / 10 * 8 - (512 << 20));
        assert_eq!(copy_placement_cap(small, true, stacked, None), small / 2);
    }

    #[test]
    fn tight_copy_reserve_does_not_move_pressure_or_compaction() {
        for budget in [5226 << 20, 7064 << 20, SHARE_UNDER, 11500 << 20] {
            let f = Figures { budget, system: budget, used: 0 };
            let base = budget / 10 * 8;
            for upscaler in [false, true] {
                let tight = budget < SHARE_UNDER;
                let reserve = if !tight { 0 } else if upscaler { 768 << 20 } else { 512 << 20 };
                let legacy = base - if tight && upscaler { UPSCALER_ROOM } else { 0 };
                assert_eq!(copy_placement_cap(budget, upscaler, 0, None), base - reserve);
                assert_eq!(copy_placement_cap(budget, upscaler, 0, Some(0)), legacy);
                assert_eq!(copy_placement_cap(budget, upscaler, 0, Some(u64::MAX)), budget / 2);
                assert_eq!(copy_placement_cap(budget, upscaler, 0, Some(1 << 20)), base - (1 << 20));
                assert_eq!(compaction_threshold_for(f, upscaler), (f.target() - (256 << 20)).min(legacy));
                assert_eq!(f.target(), budget - (budget / 32).max(MARGIN_LEAST));
            }
        }
        assert_eq!(copy_placement_cap(GIB, true, 0, None), GIB / 2);
    }

    #[test]
    fn the_card_room_is_what_is_used_against_the_target_and_short_under_pressure() {
        // A 12 GB card: DXGI gives it 11 GiB.
        let card = Figures { budget: 11 * GIB, system: 11 * GIB, used: 7 * GIB };
        let calm = CardRoom { used: 7 * GIB, target: 11 * GIB - 11 * GIB / 32, short: false };
        assert_eq!(card_room_of(Some(card), 0, false), Some(calm));
        assert_eq!(card_room_of(Some(card), 1, false), Some(CardRoom { short: true, ..calm }));
        assert_eq!(card_room_of(Some(card), 0, true), Some(CardRoom { short: true, ..calm }));
        // No figures, or no budget: nothing to grow with.
        assert_eq!(card_room_of(None, 0, false), None);
        assert_eq!(card_room_of(Some(Figures { budget: 0, ..card }), 0, false), None);
    }

    /// A 7.0 GB budget (an RTX 4060 with 3x frame generation).
    const SPILL_BUDGET: u64 = 7 * GIB;

    fn spill_card(used: u64) -> Option<Figures> {
        Some(Figures { budget: SPILL_BUDGET, system: SPILL_BUDGET, used })
    }

    #[test]
    fn the_spill_guard_trims_once_a_spill_lasts_then_cools_down() {
        let card = 16 * GIB;
        let over = Figures { budget: 15 * GIB, system: 15 * GIB, used: 15 * GIB + 1 };
        let under = Figures { used: 14 * GIB, ..over };
        let mut g = WddmSpillGuard::new();
        // Not eligible: 6 GB or 24 GB cards are left to the budget and never spill here.
        for dedicated in [6 * GIB, 24 * GIB] {
            for _ in 0..100 {
                assert_eq!(g.observe(dedicated, over), WddmSpillAction::default());
            }
        }
        // A brief spike does nothing.
        for _ in 1..SPILL_SUSTAINED_LOOKS {
            assert!(!g.observe(card, over).trim);
        }
        assert_eq!(g.observe(card, under).sustained, 0);
        for _ in 1..SPILL_SUSTAINED_LOOKS {
            assert!(!g.observe(card, over).trim);
        }
        let first = g.observe(card, over);
        assert_eq!(first, WddmSpillAction { warn: true, trim: true, sustained: SPILL_SUSTAINED_LOOKS });
        // Cooling down: no trim for the cooldown, and the warning is said once.
        for _ in 0..SPILL_TRIM_COOLDOWN_LOOKS {
            let a = g.observe(card, over);
            assert!(!a.trim && !a.warn);
        }
        assert!(g.observe(card, over).trim, "the spill lasts: trim again after the cooldown");
        // The texheap spares follow the spill: given back while it lasts, kept once it ends.
        assert!(g.observe(card, over).spares());
        assert!(!g.observe(card, under).spares());
        let mut g = WddmSpillGuard::new();
        for _ in 1..SPILL_SUSTAINED_LOOKS {
            assert!(!g.observe(card, over).spares(), "a brief spike keeps the spares");
        }
        assert!(g.observe(card, over).spares());
        for dedicated in [6 * GIB, 24 * GIB] {
            assert!(!g.observe(dedicated, over).spares());
        }
        // A zero system budget is no signal.
        let mut g = WddmSpillGuard::new();
        for _ in 0..100 {
            assert!(!g.observe(card, Figures { budget: 0, system: 0, used: u64::MAX }).trim);
        }
    }

    #[test]
    fn the_spill_trim_runs_off_thread_one_at_a_time() {
        static GATE: Mutex<()> = Mutex::new(());
        static RAN: AtomicU64 = AtomicU64::new(0);
        fn slow() {
            let _held = GATE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            RAN.fetch_add(1, Relaxed);
        }
        let held = GATE.lock().unwrap();
        assert_eq!(trim_spill_with(slow), SpillTrim::Started);
        assert_eq!(trim_spill_with(slow), SpillTrim::StillRunning, "never two trims at once");
        drop(held);
        let t0 = Instant::now();
        while SPILL_TRIM_RUNNING.load(std::sync::atomic::Ordering::Acquire) {
            assert!(t0.elapsed() < Duration::from_secs(10));
            std::thread::yield_now();
        }
        assert_eq!(RAN.load(Relaxed), 1);
        assert_eq!(trim_spill_with(|| {}), SpillTrim::Started);
        while SPILL_TRIM_RUNNING.load(std::sync::atomic::Ordering::Acquire) {
            std::thread::yield_now();
        }
    }

    #[test]
    fn a_card_that_never_crosses_its_budget_never_recovers() {
        // A 16 GB card at steady state: level 0 and zero overhead.
        let mut r = Recovery::NEW;
        let roomy = Figures { budget: 15 * GIB, system: 15 * GIB, used: 12 * GIB };
        for used in [0, roomy.target(), roomy.budget] {
            for _ in 0..10_000 {
                assert_eq!(r.step(Some(Figures { used, ..roomy })), None);
            }
        }
        assert!(!r.active());
        // No figures, or no usable budget: no signal either way.
        assert_eq!(r.step(None), None);
        assert_eq!(r.step(Some(Figures { budget: 0, system: 0, used: u64::MAX })), None);
        assert!(!r.active());
        assert_eq!(elastic_target(roomy, false), roomy.target());
    }

    #[test]
    fn a_spill_recovers_until_the_use_stays_under_the_floor() {
        let mut r = Recovery::NEW;
        let f = spill_card(0).unwrap();
        let floor = Recovery::floor(f);
        assert_eq!(floor, f.target() - f.reserve());
        assert!(floor < f.target() && f.target() < f.budget);
        // Down the car elevator: past the budget.
        assert_eq!(r.step(spill_card(SPILL_BUDGET + 1)), Some(true));
        assert!(r.active());
        assert_eq!(r.step(spill_card(SPILL_BUDGET + (512 << 20))), None, "entered once");
        // Back outside, under the target but over the floor: still recovering,
        // and the elastic pool aims at the floor rather than the target.
        for _ in 0..RECOVER_CALM * 4 {
            assert_eq!(r.step(spill_card(f.target() - 1)), None);
        }
        assert!(r.active());
        assert_eq!(elastic_target(f, r.active()), floor);
        assert_eq!(elastic_target(f, false), f.target());
        // Under the floor, but not for long enough: a bounce restarts the count.
        for _ in 0..RECOVER_CALM - 1 {
            assert_eq!(r.step(spill_card(floor)), None);
        }
        assert_eq!(r.step(spill_card(floor + 1)), None);
        for _ in 0..RECOVER_CALM - 1 {
            assert_eq!(r.step(spill_card(floor - (64 << 20))), None);
        }
        assert_eq!(r.step(spill_card(floor)), Some(false));
        assert!(!r.active());
        // A sample over the budget re-enters.
        assert_eq!(r.step(spill_card(SPILL_BUDGET + 1)), Some(true));
    }

    #[test]
    fn a_recovery_that_cannot_reach_its_floor_ends_after_the_most_frames() {
        let mut r = Recovery::NEW;
        let f = spill_card(0).unwrap();
        assert_eq!(r.step(spill_card(SPILL_BUDGET + 1)), Some(true));
        for _ in 0..RECOVER_MOST - 1 {
            assert_eq!(r.step(spill_card(f.target())), None);
        }
        // A sample over the budget meanwhile restarts the window.
        assert_eq!(r.step(spill_card(SPILL_BUDGET + 1)), None);
        for _ in 0..RECOVER_MOST - 1 {
            assert_eq!(r.step(spill_card(f.target())), None);
        }
        assert!(r.active());
        // Frames with no figures hold the state and do not count.
        assert_eq!(r.step(None), None);
        assert_eq!(r.step(spill_card(f.target())), Some(false));
        assert!(!r.active());
    }

    #[test]
    fn cold_pipelines_go_only_under_pressure_or_with_no_pool_past_its_share_on_small_cards() {
        let small = Figures { budget: SPILL_BUDGET, system: SPILL_BUDGET, used: 6 * GIB };
        let roomy = Figures { budget: 15 * GIB, system: 15 * GIB, used: 12 * GIB };
        let share = |f: Figures| f.budget / 1000 * COLD_PIPELINES_NO_POOL_MILLI;
        // Level 0, no recovery, what no pool names under its share: never.
        assert!(!cold_pipelines_wanted_for(0, false, small, small.used - share(small) + (1 << 20)));
        assert!(!cold_pipelines_wanted_for(0, false, small, small.used));
        // A 16 GB card at level 0 keeps them whatever no pool names
        // (3,000+ MB of headroom there, as measured on an RTX 4080).
        assert!(!cold_pipelines_wanted_for(0, false, roomy, 0));
        // Pressure or a recovery: any card.
        for f in [small, roomy] {
            assert!(cold_pipelines_wanted_for(1, false, f, f.used));
            assert!(cold_pipelines_wanted_for(MOST_PRESSURE, false, f, f.used));
            assert!(cold_pipelines_wanted_for(0, true, f, f.used));
        }
        // What no pool names past 30% of a small card's budget (3.4 GB of 7).
        assert!(cold_pipelines_wanted_for(0, false, small, small.used - share(small) - (1 << 20)));
        let twelve = Figures { budget: COLD_PIPELINES_CARD, system: COLD_PIPELINES_CARD, used: 11 * GIB };
        assert!(cold_pipelines_wanted_for(0, false, twelve, twelve.used - share(twelve) - (1 << 20)));
        let over = Figures { budget: COLD_PIPELINES_CARD + 1, ..twelve };
        assert!(!cold_pipelines_wanted_for(0, false, over, 0));
        // No usable budget: never.
        assert!(!cold_pipelines_wanted_for(4, true, Figures { budget: 0, system: 0, used: GIB }, 0));
    }

    #[test]
    fn cards_with_room_place_as_before_with_the_upscaler_on() {
        for budget in [SHARE_UNDER, 15 * GIB, 16 * GIB, 22 * GIB, 24 * GIB] {
            assert_eq!(placement_cap(budget, true), budget / 10 * 8, "budget {} MB", budget >> 20);
            assert_eq!(placement_cap(budget, false), budget / 10 * 8);
        }
    }

    #[test]
    fn alias_sharing_requires_a_small_card_and_budget_even_when_requested() {
        let small = Figures { budget: EIGHT_GB_BUDGET, system: EIGHT_GB_BUDGET, used: 0 };
        assert!(alias_allowed(small, 8 * GIB, None, false));
        assert!(!alias_allowed(small, 8 * GIB, Some(false), false));
        assert!(!alias_allowed(small, SHARE_UNDER, Some(true), false));
        assert!(!alias_allowed(small, 16 * GIB, None, false));
        assert!(!alias_allowed(Figures { system: SHARE_UNDER, ..small }, 0, Some(true), false));
        assert!(!alias_allowed(Figures { budget: 0, ..small }, 0, None, false));
        // Beer RR does not start beside a shared pool: it goes first, unless the
        // pool was asked for by name.
        assert!(!alias_allowed(small, 8 * GIB, None, true) && alias_allowed(small, 8 * GIB, Some(true), true));
        for unset in [None, Some(""), Some("maybe")] {
            assert_eq!(share_asked(unset), None, "{unset:?}");
        }
        for on in ["1", "on", "ON", " true ", "yes"] {
            assert_eq!(share_asked(Some(on)), Some(true), "{on:?}");
        }
        for off in ["0", "off", "OFF", " false ", "no"] {
            assert_eq!(share_asked(Some(off)), Some(false), "{off:?}");
        }
        for budget in [EIGHT_GB_BUDGET, 7064 << 20, 9 * GIB, SHARE_UNDER - 1] {
            assert!(share_by_budget(budget), "budget {} MB shares", budget >> 20);
        }
        for budget in [SHARE_UNDER, 11500 << 20, 16 * GIB, 24 * GIB] {
            assert!(!share_by_budget(budget), "budget {} MB keeps its own copies", budget >> 20);
        }
    }

    #[test]
    fn the_target_is_unchanged_by_the_upscaler_room() {
        // (LarpCity PR #5691: the margin is a thirty-second now.)
        let f = Figures { budget: EIGHT_GB_BUDGET, system: EIGHT_GB_BUDGET, used: 0 };
        assert_eq!(f.target(), EIGHT_GB_BUDGET - EIGHT_GB_BUDGET / 32);
    }

    #[test]
    fn compaction_threshold_aligns_with_placement_cap() {
        let card = |budget| Figures { budget, system: budget, used: 0 };
        let f = card(EIGHT_GB_BUDGET);
        let plain = compaction_threshold_for(f, false);
        assert_eq!(plain, placement_cap(f.budget, false));
        assert!(plain < f.target() - (256 << 20));
        assert_eq!(compaction_threshold_for(f, true), plain - UPSCALER_ROOM);
        for budget in [SHARE_UNDER, 16 * GIB] {
            assert_eq!(compaction_threshold_for(card(budget), true), placement_cap(budget, false));
        }
        // On a small budget the existing target margin can be tighter.
        let tiny = card(2 * GIB);
        assert_eq!(compaction_threshold_for(tiny, false), tiny.target() - (256 << 20));
        assert_eq!(compaction_threshold_for(card(256 << 20), false), 0);
    }

    // LarpCity PR #5691: the streaming pressure.
    const PRESSED: Sample = Sample { refused: 1000, pool_milli: 1000, card_floor: Some(0), only_fg_room: false };
    const CALM: Sample = Sample { refused: 0, pool_milli: 700, card_floor: Some(0), only_fg_room: false };
    const OVER_TARGET: Sample = Sample { card_floor: Some(CARD_OVER), ..CALM };

    fn first_floor(f: Figures) -> Option<u32> {
        let mut look = Look::default();
        look.record(1, Some(f));
        look.pressure_floor()
    }

    fn run(p: &mut Pressure, s: Sample, frames: u32) -> Vec<u32> {
        (0..frames).filter_map(|_| p.step(s)).collect()
    }

    #[test]
    fn far_bands_are_thinned_first_and_the_nearest_last() {
        for level in 0..=MOST_PRESSURE {
            for band in 0..3 {
                assert!(adaptive_drop(level, band) >= adaptive_drop(level, band + 1), "level {level} band {band}");
            }
            if level < MOST_PRESSURE {
                for band in 0..=3 {
                    assert!(adaptive_drop(level, band) <= adaptive_drop(level + 1, band));
                }
            }
        }
        assert_eq!((0..=3).map(|b| adaptive_drop(0, b)).collect::<Vec<_>>(), [0, 0, 0, 0]);
        assert_eq!((0..=3).map(|b| adaptive_drop(1, b)).collect::<Vec<_>>(), [1, 1, 0, 0]);
        assert_eq!((0..=3).map(|b| adaptive_drop(2, b)).collect::<Vec<_>>(), [1, 1, 1, 0]);
        assert_eq!((0..=3).map(|b| adaptive_drop(3, b)).collect::<Vec<_>>(), [2, 2, 1, 1]);
        assert_eq!((0..=3).map(|b| adaptive_drop(MOST_PRESSURE, b)).collect::<Vec<_>>(), [2, 2, 2, 2]);
    }

    #[test]
    fn a_card_with_room_is_never_thinned() {
        let mut p = Pressure::default();
        assert!(run(&mut p, CALM, 10_000).is_empty());
        assert!(run(&mut p, Sample { pool_milli: 950, ..CALM }, 10_000).is_empty());
        assert_eq!(p.level, 0);
    }

    #[test]
    fn budget_growth_prevents_thinning_until_the_pool_stops_growing() {
        let mut p = Pressure::default();
        let mut budget = 3977 << 20;
        for _ in 0..RAISE_FRAMES * MOST_PRESSURE {
            let next = budget + (32 << 20);
            let refused = shortage(102, 0, budget, Some(next));
            assert_eq!(p.step(Sample { refused, ..PRESSED }), None);
            budget = next;
        }
        assert_eq!(p.level, 0);
        let refused = shortage(102, 0, budget, None);
        assert_eq!(run(&mut p, Sample { refused, ..PRESSED }, RAISE_FRAMES), [1]);
        assert_eq!(shortage(102, 0, budget, Some(budget)), 102);
        assert_eq!(shortage(102, 0, budget, Some(budget - 1)), 102);
    }

    #[test]
    fn a_space_refusal_is_counted_once_across_growing_and_steady_frames() {
        for grows_first in [true, false] {
            let mut seen = Refusals::default();
            for delayed in [false, true] {
                let mut charges = 0;
                for i in 0..2 {
                    let grows = grows_first == (i == 0);
                    let budget = seen.budget + u64::from(grows);
                    let space = seen.space + u64::from(delayed == (i == 1));
                    let d = seen.sample(budget, space);
                    let next = (d.budget > 0).then_some(2);
                    charges += shortage(d.budget + d.space, d.space, 1, next);
                }
                assert_eq!(charges, 1);
            }
        }
    }

    #[test]
    fn pool_growth_does_not_hide_arena_or_card_pressure() {
        let mut p = Pressure::default();
        let mixed = shortage(102, 2, 4 * GIB, Some(4 * GIB + (32 << 20)));
        assert_eq!(mixed, 2);
        assert_eq!(run(&mut p, Sample { refused: mixed, ..PRESSED }, RAISE_FRAMES), [1]);
        let covered = shortage(102, 0, 4 * GIB, Some(4 * GIB + (32 << 20)));
        let over = Sample { refused: covered, card_floor: Some(CARD_OVER), ..PRESSED };
        assert_eq!(run(&mut p, over, RAISE_FRAMES * MOST_PRESSURE), [CARD_OVER]);
    }

    #[test]
    fn refusals_raise_fast_and_calm_lowers_slowly() {
        let mut p = Pressure::default();
        assert_eq!(run(&mut p, PRESSED, RAISE_FRAMES * MOST_PRESSURE), [1, 2, 3, 4]);
        // Held at the most.
        assert!(run(&mut p, PRESSED, 1000).is_empty());
        // Without a usable card budget a full pool still holds the level.
        assert!(run(&mut p, Sample { pool_milli: 990, card_floor: None, ..CALM }, 10_000).is_empty());
        // So does one whose card is past its target.
        let held = Sample { pool_milli: 990, card_floor: Some(CARD_OVER), ..CALM };
        assert!(run(&mut p, Sample { refused: 0, ..held }, 10_000).is_empty());
        assert_eq!(run(&mut p, CALM, LOWER_FRAMES - 1), Vec::<u32>::new());
        assert_eq!(run(&mut p, CALM, 1), [3]);
        // The card past its target presses as refusals do.
        let mut q = Pressure::default();
        assert_eq!(run(&mut q, OVER_TARGET, RAISE_FRAMES), [1]);
    }

    #[test]
    fn a_busy_pool_recovers_every_150_calm_frames_at_or_below_target() {
        let card = Figures { budget: EIGHT_GB_BUDGET, system: EIGHT_GB_BUDGET, used: 0 };
        let sample = |used| Sample {
            pool_milli: 920,
            card_floor: first_floor(Figures { used, ..card }),
            ..CALM
        };
        for used in [card.target(), card.target() - 1] {
            let mut p = Pressure::default();
            assert_eq!(run(&mut p, sample(card.budget + 1), RAISE_FRAMES * MOST_PRESSURE), [3, 4]);
            assert!(run(&mut p, sample(card.target() + 1), 600).is_empty());
            for level in [3, 2, 1, 0] {
                assert!(run(&mut p, sample(used), LOWER_FRAMES - 1).is_empty());
                assert_eq!(p.step(sample(used)), Some(level));
            }
        }
    }

    #[test]
    fn fg_headroom_lowers_the_target_only() {
        let budget = 10_837 << 20;
        let plain = target_for(budget, fg_headroom(0));
        assert_eq!(plain, budget - budget / 32);
        assert_eq!(plain >> 20, 10_498);
        for (generated, mib) in [(1, 384), (2, 448), (3, 512)] {
            let headroom = fg_headroom(generated);
            assert_eq!(headroom, mib << 20);
            assert_eq!(target_for(budget, headroom), plain - headroom);
            assert_eq!(target_for(256 << 20, headroom), 0);
        }
        assert_eq!(target_for(budget, fg_headroom(1)) >> 20, 10_114);
        let f = Figures { budget, system: budget, used: budget };
        assert!(!f.over_budget());
        assert!(Figures { used: budget + 1, ..f }.over_budget());
    }

    /// Steps the look and the pressure by `frames` frames of a full pool with
    /// the card at `used`; the levels it changed to.
    fn run_look(look: &mut Look, p: &mut Pressure, f: Figures, used: u64, refused: u64, frames: u32) -> Vec<u32> {
        (0..frames)
            .filter_map(|_| {
                look.record(look.frame + 1, Some(Figures { used, ..f }));
                let (card_floor, only_fg_room) = (look.pressure_floor(), look.only_fg_room());
                p.step(Sample { refused, card_floor, only_fg_room, ..FULL })
            })
            .collect()
    }

    // This test and the next two: adapted from VODKA v0.9.0 (f994df725),
    // GPL-3.0-or-later.
    #[test]
    fn the_room_for_fg_thins_far_textures_and_never_the_near_ones() {
        // A 12 GB card (VODKA #4928), and a 16 GB one of a played session:
        // 13,662 MB in use with the targets at 13,534 and 13,918.
        for (budget, seen) in [(10_770 << 20, 10_326 << 20), (14_367 << 20, 13_662 << 20)] {
            with_fg(1, true, || {
                let f = Figures { budget, system: budget, used: 0 };
                let (target, base) = (f.target(), f.base_target());
                assert_eq!(base - target, 384 << 20);
                let (mut look, mut p) = (Look::default(), Pressure::default());
                assert_eq!(run_look(&mut look, &mut p, f, target + 1, 0, 900), [1, 2]);
                for used in [seen, base, target + 1] {
                    assert!(run_look(&mut look, &mut p, f, used, 0, 900).is_empty());
                    assert!(look.only_fg_room());
                    // The placement line still goes by the whole target.
                    assert!(look.demote_due());
                }
                assert_eq!(look.over_since, Some(1));
                assert_eq!(adaptive_drop(p.level, 3), 0);
                assert_eq!(run_look(&mut look, &mut p, f, target, 0, LOWER_FRAMES * 2), [1, 0]);
            });
        }
    }

    #[test]
    fn only_time_inside_the_usual_margin_counts_toward_level_3() {
        for budget in [EIGHT_GB_BUDGET, 10_770 << 20, 14_367 << 20] {
            with_fg(1, true, || {
                let f = Figures { budget, system: budget, used: 0 };
                let base = f.base_target();
                let (mut look, mut p) = (Look::default(), Pressure::default());
                assert_eq!(run_look(&mut look, &mut p, f, base, 0, 900), [1, 2]);
                // A frame back at the base target starts the count again.
                let sustained = SUSTAINED_FRAMES as u32;
                for _ in 0..2 {
                    assert!(run_look(&mut look, &mut p, f, base + 1, 0, sustained - 1).is_empty());
                    assert_eq!(look.pressure_floor(), Some(CARD_OVER));
                    assert!(!look.only_fg_room());
                    assert!(run_look(&mut look, &mut p, f, base, 0, 1).is_empty());
                }
                assert!(run_look(&mut look, &mut p, f, base + 1, 0, sustained + RAISE_FRAMES - 2).is_empty());
                assert_eq!(run_look(&mut look, &mut p, f, base + 1, 0, 1), [3]);
                // Near detail comes back with only the room for FG in use.
                assert_eq!(run_look(&mut look, &mut p, f, base, 0, LOWER_FRAMES), [2]);
            });
        }
    }

    #[test]
    fn near_detail_waits_for_calm_and_a_free_margin_after_an_emergency() {
        let budget = 10_770 << 20;
        with_fg(1, true, || {
            let f = Figures { budget, system: budget, used: 0 };
            let base = f.base_target();
            for (used, refused) in [(budget + 1, 0), (base, 1)] {
                let (mut look, mut p) = (Look::default(), Pressure::default());
                assert_eq!(run_look(&mut look, &mut p, f, base, 0, RAISE_FRAMES * 2), [1, 2]);
                assert_eq!(run_look(&mut look, &mut p, f, used, refused, RAISE_FRAMES * 2), [3, 4]);
                assert!(run_look(&mut look, &mut p, f, base + 1, 0, 900).is_empty());
                for level in [3, 2] {
                    assert!(run_look(&mut look, &mut p, f, base, 0, LOWER_FRAMES - 1).is_empty());
                    assert!(run_look(&mut look, &mut p, f, base, 1, 1).is_empty());
                    assert!(run_look(&mut look, &mut p, f, base, 0, LOWER_FRAMES - 1).is_empty());
                    assert_eq!(run_look(&mut look, &mut p, f, base, 0, 1), [level]);
                }
                assert!(run_look(&mut look, &mut p, f, base, 0, 900).is_empty());
                assert_eq!(adaptive_drop(p.level, 3), 0);
            }
        });
    }

    #[test]
    fn a_spill_recovery_holds_near_textures_to_the_whole_target() {
        // An 8 GB card with 3x generation goes past its budget and back to
        // the base target. Stepped as in `pressure_tick`, with the rule of
        // `near_base_target`.
        let budget = 7_000 << 20;
        let (mut look, mut p, mut r) = (Look::default(), Pressure::default(), Recovery::NEW);
        let mut run = |used: u64, frames: u32| {
            let mut levels = Vec::new();
            for _ in 0..frames {
                with_fg(2, !r.active(), || {
                    let f = Figures { budget, system: budget, used };
                    look.record(look.frame + 1, Some(f));
                    r.step(Some(f));
                    let (card_floor, only_fg_room) = (look.pressure_floor(), look.only_fg_room());
                    levels.extend(p.step(Sample { card_floor, only_fg_room, ..FULL }));
                });
            }
            levels
        };
        assert_eq!(run(budget + 1, OVER_RAISE_FRAMES * 2), [3, 4]);
        let base = target_for(budget, 0);
        assert!(run(base, RECOVER_MOST + LOWER_FRAMES - 1).is_empty());
        assert_eq!(run(base, LOWER_FRAMES + 1), [3, 2]);
    }

    #[test]
    fn without_the_switch_the_room_for_fg_thins_near_textures_too() {
        let budget = 14_367 << 20;
        with_fg(1, false, || {
            let f = Figures { budget, system: budget, used: 0 };
            assert_eq!(f.base_target(), f.target());
            let (mut look, mut p) = (Look::default(), Pressure::default());
            for (used, levels) in [(f.target() + 1, vec![1, 2, 3]), (13_662 << 20, vec![])] {
                assert_eq!(run_look(&mut look, &mut p, f, used, 0, 900), levels);
                assert!(!look.only_fg_room());
            }
            assert_eq!(adaptive_drop(p.level, 3), 1);
        });
    }

    #[test]
    fn map_step_fits_with_fg() {
        let budget = 10_837 << 20;
        // Level-2 hover, opening the map, then resuming generation.
        let burst = (290 + 176 + 104) << 20;
        assert!(target_for(budget, 0) + burst > budget);
        assert!(target_for(budget, fg_headroom(1)) + burst <= budget);
    }

    #[test]
    fn a_small_cards_target_leaves_a_thirty_second_of_its_budget() {
        let f = |budget: u64| Figures { budget, system: budget, used: 0 };
        // A 6 GB laptop's budget: 5226 MB, the target 163 MB under it.
        assert_eq!(f(5226 << 20).target() >> 20, 5226 - 5226 / 32 - 1);
        // A small budget keeps the least margin.
        assert_eq!(f(4096 << 20).target(), (4096 - 160) << 20);
        // A large one a thirty-second.
        assert_eq!(f(16 << 30).target(), (16 << 30) - (512 << 20));
    }

    #[test]
    fn sustained_over_target_reaches_level_3_without_crossing_budget() {
        let mut look = Look::default();
        let mut p = Pressure::default();
        let budget = 10_837 << 20;
        let mut f = Figures { budget, system: budget, used: 0 };
        f.used = f.target() + 1;
        assert!(!f.over_budget());
        // A skipped frame breaks the streak. Repeated samples do not advance it.
        look.record(1, Some(f));
        for elapsed in 0..(SUSTAINED_FRAMES + 100) {
            let frame = 3 + elapsed;
            look.record(frame, Some(f));
            look.record(frame, Some(f));
            let floor = look.pressure_floor();
            assert_eq!(floor, Some(if elapsed < 299 { 2 } else { 3 }));
            p.step(Sample { card_floor: floor, ..CALM });
            if elapsed == 298 {
                assert_eq!(p.level, 2);
            }
        }
        assert_eq!(p.level, 3);
        look.record(look.frame + 1, Some(Figures { used: f.target(), ..f }));
        assert_eq!(look.pressure_floor(), Some(0));
        look.record(look.frame + 1, Some(f));
        assert_eq!(look.pressure_floor(), Some(2));
    }

    #[test]
    fn sustained_level_3_reraise_damps_instead_of_cycling() {
        // The first emergency sample also counts as the first hot frame.
        let reraise = SUSTAINED_FRAMES as u32 - 1 + RAISE_FRAMES;
        assert_eq!(reraise, 307);
        let mut p = Pressure { level: 3, ..Pressure::default() };
        let mut look = Look::default();
        let mut f = Figures { budget: 8 * GIB, system: 8 * GIB, used: 0 };
        f.used = f.target() + 1;
        assert_eq!(run(&mut p, CALM, LOWER_FRAMES), [2]);
        for bounce in 1..=2 {
            look.record(look.frame + 1, Some(Figures { used: f.target(), ..f }));
            assert_eq!(look.pressure_floor(), Some(0));
            for frame in 1..=reraise {
                look.record(look.frame + 1, Some(f));
                let sample = Sample { card_floor: look.pressure_floor(), ..CALM };
                assert_eq!(p.step(sample), (frame == reraise).then_some(3));
            }
            assert_eq!(p.bounces, bounce);
            assert!(run(&mut p, CALM, (LOWER_FRAMES << bounce) - 1).is_empty());
            assert_eq!(p.step(CALM), Some(2));
        }

        // #3040: a 2 -> 1 lowering held this long loses its previous bounce.
        let mut p = Pressure { level: 2, bounces: 1, ..Pressure::default() };
        assert_eq!(run(&mut p, CALM, LOWER_FRAMES * 2), [1]);
        let hold = Sample { card_floor: None, ..FULL };
        assert!(run(&mut p, hold, reraise - RAISE_FRAMES).is_empty());
        assert_eq!(p.bounces, 1);
        assert_eq!(run(&mut p, OVER_TARGET, RAISE_FRAMES), [2]);
        assert_eq!(p.bounces, 0);
        assert_eq!(run(&mut p, CALM, LOWER_FRAMES), [1]);
    }

    #[test]
    fn emergency_levels_hold_inside_the_margin() {
        for level in [3, 4] {
            let mut p = Pressure::default();
            run(&mut p, PRESSED, RAISE_FRAMES * level);
            assert_eq!(p.level, level);
            for card_floor in [Some(2), Some(3), None] {
                assert!(run(&mut p, Sample { card_floor, ..CALM }, LOWER_FRAMES * 2).is_empty());
            }
            assert!(run(&mut p, CALM, LOWER_FRAMES - 1).is_empty());
            assert_eq!(p.step(CALM), Some(level - 1));
        }
    }

    #[test]
    fn levels_up_to_2_still_decay_as_3040() {
        for level in [1, 2] {
            for (pool_milli, card_floor, recovers) in [
                (899, None, true),
                (900, None, false),
                (950, Some(0), true),
            ] {
                let mut p = Pressure { level, ..Pressure::default() };
                let sample = Sample { pool_milli, card_floor, ..CALM };
                assert!(run(&mut p, sample, LOWER_FRAMES - 1).is_empty());
                assert_eq!(p.step(sample), recovers.then_some(level - 1));
            }
        }
    }

    #[test]
    fn only_usage_past_a_valid_budget_immediately_requests_emergency_pressure() {
        for budget in [EIGHT_GB_BUDGET, 16 * GIB] {
            let f = Figures { budget, system: budget, used: 0 };
            for (used, floor) in [
                (0, 0),
                (f.target(), 0),
                (f.target() + 1, 2),
                (budget, 2),
                (budget + 1, 4),
            ] {
                assert_eq!(first_floor(Figures { used, ..f }), Some(floor));
            }
        }
        assert_eq!(first_floor(Figures { budget: 0, system: 0, used: GIB }), None);
    }

    #[test]
    fn sustained_card_overruns_raise_to_four_then_recover_at_target() {
        // #1905: both the moving DXGI budget and a lower launch cap.
        for (budget, used) in [(6629_u64, 6813_u64), (5800, 6377)] {
            let f = Figures { budget: budget << 20, system: 6629 << 20, used: used << 20 };
            let over = Sample { card_floor: first_floor(f), ..CALM };
            let mut p = Pressure::default();
            // Past the budget: straight to 3, then 4, two frames each.
            for level in [OVER_FIRST_LEVEL, MOST_PRESSURE] {
                assert!(run(&mut p, over, OVER_RAISE_FRAMES - 1).is_empty());
                assert_eq!(p.step(over), Some(level));
            }
            assert!(run(&mut p, over, 10_000).is_empty());
            let margin = Sample { card_floor: first_floor(Figures { used: f.budget, ..f }), ..CALM };
            assert!(run(&mut p, margin, LOWER_FRAMES * 3).is_empty());
            assert_eq!(run(&mut p, CALM, LOWER_FRAMES * 4), [3, 2, 1, 0]);
        }
    }

    #[test]
    fn brief_budget_crossings_reset_the_raise_and_recovery_timers() {
        let mut p = Pressure::default();
        assert_eq!(run(&mut p, OVER_TARGET, RAISE_FRAMES * 2), [1, 2]);
        let over = Sample { card_floor: Some(MOST_PRESSURE), ..CALM };
        for _ in 0..10 {
            assert!(run(&mut p, over, OVER_RAISE_FRAMES - 1).is_empty());
            assert_eq!(p.step(OVER_TARGET), None);
        }
        assert_eq!(run(&mut p, over, OVER_RAISE_FRAMES * 2), [3, 4]);
        assert!(run(&mut p, CALM, LOWER_FRAMES - 1).is_empty());
        assert_eq!(p.step(OVER_TARGET), None);
        assert!(run(&mut p, CALM, LOWER_FRAMES - 1).is_empty());
        assert_eq!(p.step(CALM), Some(3));
        assert_eq!(run(&mut p, over, OVER_RAISE_FRAMES), [4]);
        assert!(run(&mut p, CALM, LOWER_FRAMES * 2 - 1).is_empty());
        assert_eq!(p.step(CALM), Some(3));
    }

    #[test]
    fn a_lowering_undone_soon_after_asks_for_a_longer_calm() {
        let mut p = Pressure::default();
        run(&mut p, PRESSED, RAISE_FRAMES * 2);
        assert_eq!(p.level, 2);
        assert_eq!(run(&mut p, CALM, LOWER_FRAMES), [1]);
        // Pressed again at once: a bounce.
        assert_eq!(run(&mut p, PRESSED, RAISE_FRAMES), [2]);
        assert_eq!(p.bounces, 1);
        assert!(run(&mut p, CALM, LOWER_FRAMES * 2 - 1).is_empty());
        assert_eq!(run(&mut p, CALM, 1), [1]);
        // Bounces are bounded.
        for _ in 0..10 {
            run(&mut p, PRESSED, RAISE_FRAMES);
            run(&mut p, CALM, LOWER_FRAMES << MOST_BOUNCES);
        }
        assert!(p.bounces <= MOST_BOUNCES);
    }

    /// At the most pressure with the longest calm asked for: every lowering
    /// so far was undone at once.
    fn bounced() -> Pressure {
        let mut p = Pressure::default();
        run(&mut p, PRESSED, RAISE_FRAMES * MOST_PRESSURE);
        for _ in 0..MOST_BOUNCES {
            while p.step(CALM).is_none() {}
            run(&mut p, PRESSED, RAISE_FRAMES);
        }
        assert_eq!((p.level, p.bounces), (MOST_PRESSURE, MOST_BOUNCES));
        p
    }

    /// A full pool with nothing refused; `card_floor` says what the card reports.
    const FULL: Sample = Sample { refused: 0, pool_milli: 950, card_floor: Some(0), only_fg_room: false };

    #[test]
    fn a_full_pool_with_confirmed_room_recovers_faster_as_lowerings_hold() {
        let mut p = bounced();
        // Both emergency lowerings need 600 frames to lose a bounce.
        // After leaving level 2 the ordinary 300-frame window applies again.
        for (level, calm) in [(3, 1200), (2, 600), (1, 600), (0, 300)] {
            assert!(run(&mut p, FULL, calm - 1).is_empty());
            assert_eq!(p.step(FULL), Some(level));
        }
        assert_eq!(p.bounces, 0);
    }

    #[test]
    fn a_full_pool_without_telemetry_holds_the_level() {
        let unknown = Sample { card_floor: None, ..FULL };
        let mut p = bounced();
        assert!(run(&mut p, unknown, 10_000).is_empty());
        // No lowering has held, so nothing decays either.
        assert_eq!((p.level, p.bounces), (MOST_PRESSURE, MOST_BOUNCES));
        // Part of the way down, losing the telemetry holds it there.
        assert_eq!(run(&mut p, FULL, LOWER_FRAMES << MOST_BOUNCES), [3]);
        assert!(run(&mut p, unknown, 10_000).is_empty());
        assert_eq!(p.level, 3);
        // Calm counts from when room is confirmed again.
        assert!(run(&mut p, FULL, LOWER_FRAMES - 1).is_empty());
        assert_eq!(p.step(FULL), Some(2));
    }

    #[test]
    fn fresh_refusals_stop_a_full_pools_recovery() {
        let refusing = Sample { refused: 1, ..FULL };
        // Soon after a lowering they undo it: back up, the longest calm again.
        let mut p = bounced();
        assert_eq!(run(&mut p, FULL, LOWER_FRAMES << MOST_BOUNCES), [3]);
        assert_eq!(run(&mut p, refusing, RAISE_FRAMES), [4]);
        assert_eq!(p.bounces, MOST_BOUNCES);
        assert!(run(&mut p, FULL, (LOWER_FRAMES << MOST_BOUNCES) - 1).is_empty());
        assert_eq!(p.step(FULL), Some(3));
        // A raise exactly at the end of the emergency window is no bounce.
        assert!(run(&mut p, FULL, EMERGENCY_BOUNCE_FRAMES - RAISE_FRAMES).is_empty());
        assert_eq!(p.bounces, MOST_BOUNCES);
        assert_eq!(run(&mut p, refusing, RAISE_FRAMES), [4]);
        assert_eq!(p.bounces, MOST_BOUNCES - 1);
    }

    #[test]
    fn one_undone_lowering_is_one_bounce_however_far_it_is_raised() {
        let mut p = Pressure::default();
        run(&mut p, PRESSED, RAISE_FRAMES);
        assert_eq!(run(&mut p, CALM, LOWER_FRAMES), [0]);
        assert_eq!(run(&mut p, PRESSED, RAISE_FRAMES * MOST_PRESSURE), [1, 2, 3, 4]);
        assert_eq!(p.bounces, 1);
        assert!(run(&mut p, PRESSED, 10_000).is_empty());
        assert_eq!(p.bounces, 1);
    }

    /// Marc Mas' report (RTX 4060 8 GB, budget about 6.4 GB): closing photo
    /// mode's field of view brought far objects into the nearest band, which
    /// level 2 leaves whole, and the card went from 6.3 to 6.6 GB.
    #[test]
    fn a_photo_mode_burst_past_the_budget_thins_the_nearest_band_within_two_frames() {
        let card = Figures { budget: 6554 << 20, system: 6554 << 20, used: 6400 << 20 };
        let between = Sample { card_floor: first_floor(card), ..CALM };
        assert_eq!(between.card_floor, Some(CARD_OVER));
        let mut p = Pressure::default();
        assert_eq!(run(&mut p, between, RAISE_FRAMES * 2), [1, 2]);
        assert_eq!(adaptive_drop(p.level, 3), 0, "level 2 keeps the nearest band whole");
        let burst = Sample { card_floor: first_floor(Figures { used: 6600 << 20, ..card }), ..CALM };
        assert_eq!(p.step(burst), None, "one sample past the budget raises nothing");
        assert_eq!(p.step(burst), Some(OVER_FIRST_LEVEL));
        assert_eq!(adaptive_drop(p.level, 3), 1, "the nearest band no longer streams its finest level");
        assert_eq!(run(&mut p, burst, OVER_RAISE_FRAMES), [MOST_PRESSURE]);
        // From a card with room the first raise is to 3 as well.
        let mut q = Pressure::default();
        assert_eq!(run(&mut q, burst, OVER_RAISE_FRAMES), [OVER_FIRST_LEVEL]);
        // Returning to the margin alone cannot restore near mips.
        assert!(run(&mut p, between, LOWER_FRAMES * 8).is_empty());
        assert_eq!(run(&mut p, CALM, LOWER_FRAMES * 4), [3, 2, 1, 0]);
    }

    #[test]
    fn a_level_two_floor_alone_does_not_bounce() {
        let mut p = Pressure::default();
        // Past the target but under the budget: the same 8-frame raise to 2.
        for level in 1..=CARD_OVER {
            assert!(run(&mut p, OVER_TARGET, RAISE_FRAMES - 1).is_empty());
            assert_eq!(p.step(OVER_TARGET), Some(level));
        }
        assert!(run(&mut p, OVER_TARGET, 100_000).is_empty());
        assert_eq!((p.level, p.bounces), (CARD_OVER, 0));
        // Pool refusals with the card under its budget keep the 8-frame raise.
        let refused = Sample { refused: 5, pool_milli: 1000, ..OVER_TARGET };
        assert!(run(&mut p, refused, RAISE_FRAMES - 1).is_empty());
        assert_eq!(p.step(refused), Some(3));
        // Single samples past the budget between ones under it never raise.
        let mut q = Pressure::default();
        let over = Sample { card_floor: Some(MOST_PRESSURE), ..CALM };
        for _ in 0..1_000 {
            assert_eq!(q.step(over), None);
            assert_eq!(q.step(CALM), None);
        }
        assert_eq!((q.level, q.bounces), (0, 0));
    }

    #[test]
    fn the_spill_guard_trims_a_burst_past_the_budget_within_two_looks() {
        let card = 8 * GIB;
        let budget = 6554_u64 << 20;
        let burst = Figures { budget, system: budget, used: 6800 << 20 };
        assert!(spill_burst(budget, burst.used));
        assert!(!spill_burst(budget, budget + (64 << 20)), "a small overrun is not a burst");
        assert!(!spill_burst(16 * GIB, 16 * GIB + (200 << 20)), "a sixty-fourth of a large budget");
        assert!(spill_burst(16 * GIB, 16 * GIB + (256 << 20)));
        let mut g = WddmSpillGuard::new();
        assert!(!g.observe(card, burst).trim, "one look is no burst");
        let a = g.observe(card, burst);
        assert!(a.trim && a.warn);
        // The cooldown and the spares' rule are unchanged.
        for _ in 0..SPILL_TRIM_COOLDOWN_LOOKS {
            assert!(!g.observe(card, burst).trim);
        }
        assert!(g.observe(card, burst).trim);
        let mut g = WddmSpillGuard::new();
        assert!(!g.observe(card, burst).spares() && !g.observe(card, burst).spares());
    }

    const MIB: u64 = 1 << 20;

    /// Steps `r` every 100 ms from `from` through `to` with fixed heaps.
    fn hold(r: &mut Rollback, from: u64, to: u64, budget: u64, heaps: u64, taken: u64, block: u64) -> bool {
        let mut on = false;
        for now in (from..=to).step_by(100) {
            on = r.step(now, budget, heaps, taken, block, ROLLBACK_IDLE_MS);
        }
        on
    }

    #[test]
    fn a_warm_rollback_still_waits_for_slack_and_rests_on_growth() {
        let mut r = Rollback::default();
        let (budget, block, taken) = (15 * GIB, 64 * MIB, 3 * GIB);
        let heaps = taken + 640 * MIB;
        assert!(!r.step(0, budget, heaps, taken, block, ROLLBACK_WARM_MS));
        assert!(!r.step(2_999, budget, heaps, taken, block, ROLLBACK_WARM_MS));
        assert!(r.step(3_000, budget, heaps, taken, block, ROLLBACK_WARM_MS));
        assert!(r.step(3_100, budget, heaps, taken, block, ROLLBACK_IDLE_MS));
        assert!(!r.step(3_200, budget, heaps + block, taken, block, ROLLBACK_WARM_MS));
        assert_eq!(r.rest_until, 3_200 + ROLLBACK_REST_MS);
    }

    #[test]
    fn rollback_floors_follow_the_card_and_keep_three_blocks() {
        assert_eq!(rollback_floor(EIGHT_GB_BUDGET, 32 * MIB), 128 * MIB);
        assert_eq!(rollback_floor(SHARE_UNDER - 1, 32 * MIB), 128 * MIB);
        assert_eq!(rollback_floor(SHARE_UNDER, 32 * MIB), 192 * MIB);
        assert_eq!(rollback_floor(11 * GIB, 32 * MIB), 192 * MIB);
        assert_eq!(rollback_floor(12 * GIB, 32 * MIB), 192 * MIB);
        assert_eq!(rollback_floor(15 * GIB, 64 * MIB), 320 * MIB);
        assert_eq!(rollback_floor(16 * GIB, 128 * MIB), 384 * MIB);
        assert_eq!(rollback_floor(22 * GIB, 128 * MIB), 384 * MIB);
        assert_eq!(rollback_floor(EIGHT_GB_BUDGET, 64 * MIB), 192 * MIB);
    }

    /// Dusk on a 16 GB card: night's lamps stream in, daytime textures leave
    /// 640 MiB stranded. Nothing moves until it has stayed for the idle time;
    /// the heaps go back at most two blocks a second; the rollback ends at
    /// its floor, which stays as the warm reserve.
    #[test]
    fn a_night_burst_rolls_back_paced_to_the_warm_reserve() {
        let (budget, block) = (15 * GIB, 64 * MIB);
        let taken = 5 * GIB;
        let mut heaps = taken + 640 * MIB;
        let mut r = Rollback::default();
        assert!(!hold(&mut r, 0, ROLLBACK_IDLE_MS - 100, budget, heaps, taken, block));
        assert!(r.step(ROLLBACK_IDLE_MS, budget, heaps, taken, block, ROLLBACK_IDLE_MS));
        assert_eq!(r.starts, 1);
        // Two blocks within one second pause it until the next.
        let mut now = ROLLBACK_IDLE_MS + 100;
        heaps -= block;
        assert!(r.step(now, budget, heaps, taken, block, ROLLBACK_IDLE_MS));
        now += 100;
        heaps -= block;
        assert!(!r.step(now, budget, heaps, taken, block, ROLLBACK_IDLE_MS), "two blocks in a second are the most");
        assert!(!r.step(now + 500, budget, heaps, taken, block, ROLLBACK_IDLE_MS));
        now = ROLLBACK_IDLE_MS + 1_000;
        assert!(r.step(now, budget, heaps, taken, block, ROLLBACK_IDLE_MS), "a new second goes on");
        // Down to the floor: ended, the reserve kept, the bytes counted.
        heaps -= 4 * block;
        assert!(heaps - taken < rollback_floor(budget, block));
        assert!(!r.step(now + 100, budget, heaps, taken, block, ROLLBACK_IDLE_MS));
        assert_eq!(r.released, 6 * block);
        assert!(r.above_since.is_none() && r.second.is_none());
        // Back to steady: the reserve stays, however long.
        assert!(!hold(&mut r, now + 200, now + 60_000, budget, heaps, taken, block));
        assert_eq!(r.starts, 1);
    }

    /// A 16 GB card with 3 GB unused keeps what a scene left behind for the
    /// next one, and gives it back once the card fills.
    #[test]
    fn a_card_with_room_keeps_its_stranded_space_until_it_fills() {
        let (budget, block, taken) = (15 * GIB, 64 * MIB, 2 * GIB);
        let card = |used| Figures { budget, system: budget, used };
        let target = card(0).target();
        assert_eq!(card(target - 3 * GIB).spare(), SPARE_MOST);
        assert_eq!(card(target - 400 * MIB).spare(), 400 * MIB);
        assert_eq!((card(target + 1).spare(), card(budget + 1).spare()), (0, 0));
        // Smaller cards keep to their floors.
        assert_eq!(Figures { budget: 12 * GIB, system: 12 * GIB, used: GIB }.spare(), 0);
        assert_eq!(Figures { budget: 0, system: 0, used: GIB }.spare(), 0);
        let heaps = taken + 700 * MIB;
        let mut r = Rollback { spare: card(target - 3 * GIB).spare(), ..Rollback::default() };
        assert!(!hold(&mut r, 0, 60_000, budget, heaps, taken, block));
        r.spare = card(target - 400 * MIB).spare();
        assert!(hold(&mut r, 60_100, 60_100 + ROLLBACK_IDLE_MS, budget, heaps, taken, block));
        // Down to what there is room for, and no further.
        assert!(!r.step(70_000, budget, taken + 390 * MIB, taken, block, ROLLBACK_IDLE_MS));
        assert_eq!(r.starts, 1);
    }

    /// Four fifths of a 16 GB card are in use once the world is there: what
    /// streams in after that still goes to the card while it has room.
    #[test]
    fn copies_go_on_to_a_large_card_under_its_target() {
        let budget = 15 * GIB;
        let features = feature_reserve_bytes(true, true, 1, true);
        let room = |used, reserve| placement_room_since(Figures { budget, system: budget, used }, 0, true, features, reserve);
        let target = Figures { budget, system: budget, used: 0 }.target();
        assert_eq!(room(12 * GIB, None), target - COPIES_LEAVE - 12 * GIB);
        assert_eq!(room(target - COPIES_LEAVE, None), 0);
        // A reserve that was asked for holds, and so does a smaller card's cap.
        assert_eq!(room(12 * GIB, Some(GIB)), 0);
        let small = Figures { budget: 12 * GIB, system: 12 * GIB, used: 10 * GIB };
        assert_eq!(placement_room_since(small, 0, false, 0, None), 0);
    }

    /// The stranded space must stay past the floor for the whole idle time: a
    /// dip under it starts the wait again.
    #[test]
    fn a_rollback_waits_for_the_stranded_space_to_settle() {
        let (budget, block, taken) = (12 * GIB, 64 * MIB, 4 * GIB);
        let high = taken + GIB;
        let mut r = Rollback::default();
        assert!(!hold(&mut r, 0, 7_000, budget, high, taken, block));
        assert!(!r.step(7_100, budget, taken + 100 * MIB, taken, block, ROLLBACK_IDLE_MS));
        assert!(!hold(&mut r, 7_200, 7_200 + ROLLBACK_IDLE_MS - 100, budget, high, taken, block));
        assert!(r.step(7_200 + ROLLBACK_IDLE_MS, budget, high, taken, block, ROLLBACK_IDLE_MS));
    }

    /// A heap made while a rollback runs (the title wants the room again) or
    /// a run that gives nothing back rests it: no thrash.
    #[test]
    fn growth_or_futility_rests_the_rollback() {
        let (budget, block, taken) = (16 * GIB, 64 * MIB, 6 * GIB);
        let heaps = taken + GIB;
        let mut r = Rollback::default();
        assert!(hold(&mut r, 0, ROLLBACK_IDLE_MS, budget, heaps, taken, block));
        let now = ROLLBACK_IDLE_MS + 100;
        assert!(!r.step(now, budget, heaps + block, taken, block, ROLLBACK_IDLE_MS));
        assert_eq!(r.rest_until, now + ROLLBACK_REST_MS);
        assert!(!hold(&mut r, now, now + ROLLBACK_REST_MS - 100, budget, heaps, taken, block));
        let back = now + ROLLBACK_REST_MS;
        assert!(!hold(&mut r, back, back + ROLLBACK_IDLE_MS - 100, budget, heaps, taken, block));
        let start = back + ROLLBACK_IDLE_MS;
        assert!(r.step(start, budget, heaps, taken, block, ROLLBACK_IDLE_MS));
        assert_eq!(r.starts, 2);
        // Nothing given back for the futile time: rests.
        assert!(hold(&mut r, start + 100, start + ROLLBACK_FUTILE_MS - 100, budget, heaps, taken, block));
        assert!(!r.step(start + ROLLBACK_FUTILE_MS, budget, heaps, taken, block, ROLLBACK_IDLE_MS));
        assert_eq!(r.rest_until, start + ROLLBACK_FUTILE_MS + ROLLBACK_REST_MS);
    }

    #[test]
    fn no_rollback_without_a_budget_or_an_allocator() {
        let mut r = Rollback::default();
        assert!(!hold(&mut r, 0, 30_000, 0, 8 * GIB, GIB, 64 * MIB));
        assert!(!hold(&mut r, 0, 30_000, 16 * GIB, 8 * GIB, GIB, 0));
        assert_eq!(r.starts, 0);
    }

    /// A rollback opens the compaction's check under the placement cap only
    /// on cards at or over [`SHARE_UNDER`] (10 GiB, every vendor): a tight
    /// card keeps its threshold, which its GPU detile arenas go by.
    #[test]
    fn a_rollback_lowers_the_compaction_check_only_from_ten_gib() {
        assert_eq!(SHARE_UNDER, 10 << 30);
        for budget in [EIGHT_GB_BUDGET, 9 * GIB, SHARE_UNDER - 1] {
            let f = Figures { budget, system: budget, used: budget / 2 };
            assert_eq!(rollback_threshold(f, true), None);
            assert!(share_by_budget(budget) && rollback_floor(budget, 32 * MIB) == 128 * MIB);
        }
        for budget in [SHARE_UNDER, 12 * GIB, 16 * GIB, 24 * GIB] {
            let f = Figures { budget, system: budget, used: budget / 2 };
            assert_eq!(rollback_threshold(f, true), Some(0));
            assert_eq!(rollback_threshold(f, false), None);
            assert!(!share_by_budget(budget));
        }
    }

    /// Tequila 0.4.3 invariant: alias pools are shared only under 10 GiB, on
    /// every vendor.
    #[test]
    fn alias_pools_are_shared_only_under_ten_gib() {
        assert_eq!(SHARE_UNDER, 10 << 30);
        for budget in [EIGHT_GB_BUDGET, 9 * GIB, SHARE_UNDER - 1] {
            assert!(share_by_budget(budget), "{budget}");
        }
        for budget in [SHARE_UNDER, 12 * GIB, 16 * GIB, 24 * GIB] {
            assert!(!share_by_budget(budget), "{budget}");
        }
    }
}
