//! DLSS Ray Reconstruction: what it wants to know besides the picture, found in what the engine draws, and brought into the shape it takes.
//!
//! The model that makes the picture large takes the noise out of traced light as well if it knows the surfaces: their colours, the way they face,
//! how rough they are, how far away what they mirror is, and the camera. The engine has all that, and nothing but its programs says where:
//!
//! * the **surfaces** are the last six targets bound at once with the depth texture the picture has, by their formats ([`SURFACES`]);
//! * the **camera** is in the constants of the draw that writes how everything moved, or of the dispatches that trace what is mirrored ([`View`]);
//! * **what is mirrored** is copied where the engine lays its reflections over those before ([`super::rr_hit`]).
//!
//! Recorders tell of those ([`targets`], [`Recorder::tell_of_rays`]); [`find`] takes what fits the picture that is to be made. Without surfaces, which
//! is said once, DLSS makes the picture alone. From Darner's `dlss/rr.rs` and Tequila's `rr.rs`, `rr/convert.rs`, `rrdecode.rs` (GPL-3.0-or-later).
use std::cell::LazyCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, Weak};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::dlss::held;
use super::dlss_inputs::{self, Masks};
use super::engine::Pipe;
use super::layouts::Bound;
use super::passes::{Batch, Is, Pass, plain, texture, turn_batch};
use super::recorder::{Lists, Recorder, Renderer};
use super::records::Says;
use super::textures::Tex;
use crate::title::get;

#[path = "rr_glow.rs"]
pub(super) mod glow;
#[path = "rr_reflections.rs"]
mod reflections;
#[path = "rr_objects.rs"]
mod objects;

static ASKED: AtomicBool = AtomicBool::new(false);
static THERE: AtomicBool = AtomicBool::new(false);
static BACKOFF: Backoff = Backoff::new(30);

pub(super) fn recover() -> bool {
    static RECOVER: OnceLock<bool> = OnceLock::new();
    *RECOVER.get_or_init(|| dlss_inputs::says("LARP_PC_RAW_RECOVER"))
}

pub(super) fn now_ms() -> u64 {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    BEGAN.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// RR and raw reflections retry independently. Draws only read the deadline, and only
/// consult the clock during a pause. The streak is shared by concurrent recorders.
pub(super) struct Backoff {
    limit: u32,
    until: AtomicU64,
    streak: Mutex<Streak>,
}

#[derive(Default)]
struct Streak {
    failed: u32,
    level: usize,
    /// Raw passes can finish out of order. Remember successful frames too, so a
    /// late report cannot start another streak. RR itself counts evaluations.
    last_frame: Option<u64>,
}

impl Backoff {
    pub(super) const fn new(limit: u32) -> Self {
        Self { limit, until: AtomicU64::new(0), streak: Mutex::new(Streak { failed: 0, level: 0, last_frame: None }) }
    }

    /// Only the rollback switch retains the old permanent refusal.
    pub(super) fn permanent(&self) -> bool {
        self.until.load(Relaxed) == u64::MAX
    }

    /// Diagnostics must never consume a retry deadline.
    pub(super) fn paused(&self) -> bool {
        let until = self.until.load(Acquire);
        until != 0 && (until == u64::MAX || now_ms() < until)
    }

    #[inline]
    pub(super) fn waiting(&self, clock: impl FnOnce() -> u64) -> bool {
        let until = self.until.load(Acquire);
        if until == 0 || until == u64::MAX {
            return until != 0;
        }
        let now = clock();
        if now < until {
            return true;
        }
        // A concurrent toggle or a new pause takes precedence over the expired one.
        self.until.compare_exchange(until, 0, AcqRel, Acquire).is_err_and(|other| now < other)
    }

    /// Seconds until the next attempt if this failure started a pause. Ignore late
    /// failures from lists already being recorded during the pause.
    pub(super) fn fail(&self, now: u64, recover: bool, frame: Option<u64>) -> Option<u64> {
        const SECONDS: [u64; 3] = [10, 30, 60];
        let mut streak = self.streak.lock().unwrap_or_else(|e| e.into_inner());
        if self.until.load(Relaxed) != 0 {
            return None;
        }
        if let Some(frame) = frame {
            if let Some(last) = streak.last_frame {
                if frame <= last {
                    return None;
                }
                // The engine can stop tracing without ever switching the opaque form off.
                if frame - last > 1 {
                    streak.failed = 0;
                }
            }
            streak.last_frame = Some(frame);
        }
        streak.failed += 1;
        if streak.failed < self.limit {
            return None;
        }
        streak.failed = 0;
        let seconds = SECONDS[streak.level];
        streak.level = (streak.level + 1).min(SECONDS.len() - 1);
        self.until.store(if recover { now + seconds * 1000 } else { u64::MAX }, Release);
        Some(seconds)
    }

    /// Resuming the opaque passes starts a fresh count. Only success resets the delay.
    pub(super) fn restart_count(&self) {
        self.streak.lock().unwrap_or_else(|e| e.into_inner()).failed = 0;
    }

    #[cfg(test)]
    pub(super) fn failed(&self) -> u32 {
        self.streak.lock().unwrap_or_else(|e| e.into_inner()).failed
    }

    /// A successful picture or an explicit change of setting. Whether we recovered.
    pub(super) fn reset(&self, frame: Option<u64>) -> bool {
        let mut streak = self.streak.lock().unwrap_or_else(|e| e.into_inner());
        if self.permanent() || matches!((frame, streak.last_frame), (Some(now), Some(last)) if now < last) {
            return false;
        }
        let retried = streak.level != 0;
        *streak = Streak { last_frame: frame, ..Streak::default() };
        self.until.store(0, Release);
        retried
    }
}

#[inline]
pub(super) fn backing_off() -> bool {
    BACKOFF.waiting(now_ms)
}

pub(super) fn paused() -> bool {
    BACKOFF.paused()
}

/// The player wants it, or not any more.
pub(crate) fn ask(on: bool) {
    let changed = ASKED.swap(on, Relaxed) != on;
    if recover() {
        BACKOFF.reset(None);
        if on {
            super::raw::reset_backoff();
        }
    }
    if on {
        held(&PRESSURE).reset_trips(now_ms());
    } else {
        held(&PRESSURE).short_since = None;
    }
    if changed {
        super::dlss::log_state("rr_ask");
    }
}

static MODEL: AtomicU32 = AtomicU32::new(0);

/// The model the player wants, by the library's number (0: its own choice).
pub(crate) fn ask_model(model: u32) {
    if MODEL.swap(model, Relaxed) != model {
        super::dlss::log_state("rr_ask_model");
    }
}

pub(super) fn model() -> u32 {
    MODEL.load(Relaxed)
}

/// Whether the library has it for this card (`why`: what it says otherwise).
pub(super) fn offered(there: bool, why: &str) {
    THERE.store(there, Relaxed);
    if there {
        tracing::info!("Ray Reconstruction: to be had");
    } else {
        tracing::info!("Ray Reconstruction: not to be had ({why})");
    }
}

/// The player wants it, whether or not it is to be had.
pub(super) fn asked() -> bool {
    ASKED.load(Relaxed)
}

/// Whether whoever makes the engine's picture has it for this card.
pub(super) fn is_offered() -> bool {
    if super::upscaler::by_anr() { super::anr::rays() } else { offered_by_nvidia() }
}

pub(super) fn offered_by_nvidia() -> bool {
    THERE.load(Relaxed)
}

/// [`enabled`], before the engine has asked who makes its picture: if ANR is to do it.
pub(super) fn enabled_by_anr() -> bool {
    usable(asked(), super::anr::rays(), BACKOFF.permanent(), super::light::rays)
}

/// Whether to prepare it at startup. A temporary budget pause is reversible.
pub(super) fn enabled() -> bool {
    usable(asked(), is_offered(), BACKOFF.permanent(), super::light::rays)
}

/// Not without rays (`ray_tracing` off): there would be nothing to reconstruct but empty buffers. They are asked about last, when a card is chosen
/// and the settings are read: the first answer holds for the run.
pub(super) fn usable(asked: bool, offered: bool, given_up: bool, rays: impl FnOnce() -> bool) -> bool {
    asked && offered && !given_up && rays()
}

#[inline]
pub(super) fn no_room_active() -> bool {
    NO_ROOM.load(Relaxed)
}

/// Whether it is to make the pictures: never while another than DLSS (or ANR, which has one too) makes them, whatever the player said of it. (Then the engine's surfaces are
/// not kept for it, nothing runs beside the next frame for it, and its shadows and reflections stay the engine's.)
#[inline]
pub(super) fn on() -> bool {
    (super::upscaler::may_be_dlss() || super::upscaler::by_anr()) && enabled() && !no_room_active() && !backing_off()
}

/// The card has too little memory for it just now.
static NO_ROOM: AtomicBool = AtomicBool::new(false);
/// On a card with less than this what it needs may not fit beside generated pictures, nor while memory is short. (One of 10 GB has some 9.3 GiB for us.)
const NEEDS_CARD: u64 = 19 << 29;
/// Keep the long hold after exhaustion or Frame Generation. The card's early warning
/// (less than 768 MiB free) gets a grace period and a shorter hold of its own.
const STAYS_AWAY_MS: u64 = 15_000;
const GRACE_MS: u64 = 250;
const RECOVER_MS: u64 = 2_000;
// SR frees roughly 670 MiB. Allow 768 MiB for RR on top of card::short's 768 MiB margin.
const RR_RECOVERY_HEADROOM: u64 = 1536 << 20;
const RETRIP_MS: u64 = 30_000;
const STABLE_MS: u64 = 60_000;
const COOLDOWN_MS: [u64; 4] = [RECOVER_MS, 15_000, 60_000, 300_000];

/// `LARP_PC_RR_CAR_OPT=0`: on a card with less than [`NEEDS_CARD`] it steps aside whenever pictures are generated or less than 768 MiB are free, as before.
/// (Super Resolution, which then takes its place without a word in the picture, leaves the grain of mirrored light on the paint of cars.)
fn car_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| dlss_inputs::says("LARP_PC_RR_CAR_OPT"))
}

/// What [`need`] says of the picture that is made now (0: none was asked for yet).
static NEED: AtomicU64 = AtomicU64::new(0);

/// A picture drawn and shown so large is asked for.
pub(super) fn shows(render: [u32; 2], output: [u32; 2]) {
    if car_opt() {
        NEED.store(need(render, output), Relaxed);
    }
    sync_glass_rays();
}

/// The bytes it takes of the card for a picture: the library's part, and our [`FORMATS`] with the distance that is kept. The library's is a line through
/// what an RTX 4080 with driver 621.14 gave each of its models (`dlss::tests::what_each_kind_takes_of_the_card_s_memory`), the most of them:
///
/// | drawn, shown | D, E | F | Super Resolution K | M |
/// |---|---|---|---|---|
/// | 720p, 1080p | 157 MiB | 176 | 80 | 164 |
/// | 960p, 1440p | 334 | 307 | 141 | 287 |
/// | 1440p, 2160p | 606 | 688 | 303 | 646 |
/// | 2160p, 2160p | 1314 | 1308 | 303 | 1085 |
///
/// So Super Resolution in its place, which is M by itself, gives next to nothing back: in play at 960p for 1440p with 7400 MiB, 6480 to 6544 MiB were in
/// use with M and 6566 to 6583 with E. (668 MiB less were seen while neither was there.)
fn need(render: [u32; 2], output: [u32; 2]) -> u64 {
    let [drawn, shown] = [render, output].map(|[w, h]| u64::from(w) * u64::from(h));
    let library = (138 * drawn + 24 * shown).max(158 * drawn + 6 * shown);
    // MiB for a million pixels; and bytes for each.
    (library << 20) / 1_000_000 + 31 * drawn
}

/// So much stays free beside it, at the least and at the most: as much as it takes, for whoever takes its place is made before it is gone.
const LEFT: [u64; 2] = [256 << 20, 768 << 20];

fn forced(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
}

fn forced_from(rr_force: Option<&str>, force_rt: Option<&str>) -> bool {
    rr_force.is_some_and(forced) || force_rt.is_some_and(forced)
}

/// The player chose "force on".
static FORCE: AtomicBool = AtomicBool::new(false);
/// This run's Max Ray Tracing was only possible because it is forced. The engine stays changed until the end, and without Ray Reconstruction
/// nothing cleans its rays: so another choice may not let it step aside before the next start.
static FORCE_HELD: AtomicBool = AtomicBool::new(false);

/// "force on" (`true`), or one of the other choices.
pub(crate) fn ask_force(on: bool) {
    if FORCE.swap(on, Relaxed) != on {
        super::dlss::log_state("rr_ask_force");
    }
}

pub(super) fn hold_force() {
    FORCE_HELD.store(true, Relaxed);
}

/// It is told of the water (`LARP_RR_WATER`).
pub(super) fn knows_water() -> bool {
    reflections::water()
}

/// It never steps aside: chosen, or by `LARP_RR_FORCE=1` or `LARP_FORCE_RT=1`, or because the light is that of paths ([`super::vipt`]), which nothing
/// else makes a picture of.
pub(super) fn force_enabled() -> bool {
    super::vipt::on() || FORCE.load(Relaxed) || FORCE_HELD.load(Relaxed) || forced_by_environment()
}

fn forced_by_environment() -> bool {
    static FORCED: OnceLock<bool> = OnceLock::new();
    *FORCED.get_or_init(|| {
        let rr = std::env::var("LARP_RR_FORCE").ok();
        let rt = std::env::var("LARP_FORCE_RT").ok();
        forced_from(rr.as_deref(), rt.as_deref())
    })
}

// Ememas07/tequila (GPL-3.0-or-later). A one-shot raw title patch must not outlive its denoiser.
pub(super) fn enough_card_for_raw(room: u64, force: bool) -> bool {
    force || room == 0 || room >= NEEDS_CARD
}

/// The hard safety hold and the time it was last necessary, in milliseconds.
fn no_room(room: u64, generates: bool, exhausted: bool, was: bool, now: u64, last: u64) -> (bool, u64) {
    if room != 0 && room < NEEDS_CARD && (generates || exhausted) { (true, now) } else { (was && now.saturating_sub(last) < STAYS_AWAY_MS, last) }
}

struct Pressure {
    guard: bool,
    hard: Option<u64>,
    short_since: Option<u64>,
    soft_until: u64,
    recovered_at: Option<u64>,
    trips: usize,
    /// What it takes for the picture of now ([`need`]; 0: there is none yet). None: the card's size and its early warning alone count.
    need: Option<u64>,
}

static PRESSURE: LazyLock<Mutex<Pressure>> = LazyLock::new(|| Mutex::new(Pressure::new(dlss_inputs::says("LARP_PC_RR_THRASH_GUARD"))));

impl Pressure {
    fn new(guard: bool) -> Self {
        Self { guard, hard: None, short_since: None, soft_until: 0, recovered_at: None, trips: 0, need: None }
    }

    fn reset_trips(&mut self, now: u64) {
        self.trips = 0;
        self.recovered_at = None;
        // An explicit retry cancels the extra delay but still needs real headroom.
        self.soft_until = self.soft_until.min(now.saturating_add(RECOVER_MS));
    }

    fn update(&mut self, room: u64, generates: bool, short: bool, now: u64, memory: impl Fn() -> Option<[u64; 2]>) -> bool {
        let was = self.hard.is_some() || self.soft_until != 0;
        if room == 0 {
            // A failed query establishes neither sustained pressure nor recovery.
            self.short_since = None;
            return was;
        }
        if self.recovered_at.is_some_and(|at| now.saturating_sub(at) >= STABLE_MS) {
            self.reset_trips(now);
        }
        // Generated pictures are no reason by themselves where it is known what fits: they are in what is used.
        let left = self.need.map(|need| need.clamp(LEFT[0], LEFT[1]));
        let generates = generates && left.is_none();
        // card::look gives us the budget alone. Query usage once at the most, and only for a warning, exhaustion or a due retry.
        let memory = LazyCell::new(memory);
        let free = || memory.map(|[used, budget]| budget.saturating_sub(used));
        // (More free than the early warning asks for: memory was refused.)
        let warning = room < NEEDS_CARD && short && left.is_none_or(|left| free().is_none_or(|free| free < left || free >= LEFT[1]));
        let exhausted = warning && !generates && memory.is_some_and(|[used, budget]| budget != 0 && used >= budget);
        let (hard, last) = no_room(room, generates, exhausted, self.hard.is_some(), now, self.hard.unwrap_or_default());
        self.hard = hard.then_some(last);
        let sustained = if warning {
            now.saturating_sub(*self.short_since.get_or_insert(now)) >= GRACE_MS
        } else {
            self.short_since = None;
            false
        };
        // Count only a new rr_no_room after rr_room_ok. Neither repeated warnings
        // nor time spent on SR count towards the next trip or a stable minute.
        let retrip = !was && (hard || sustained) && self.recovered_at.take().is_some_and(|at| now.saturating_sub(at) <= RETRIP_MS);
        if retrip {
            self.trips = (self.trips + 1).min(COOLDOWN_MS.len() - 1);
        }
        if retrip || sustained || (warning && self.soft_until != 0) {
            self.soft_until = now.saturating_add(COOLDOWN_MS[self.trips]);
        } else if self.soft_until != 0 && now >= self.soft_until
            && (!self.guard || match self.need.zip(left) {
                None => !hard && !short && free().is_some_and(|free| free >= RR_RECOVERY_HEADROOM),
                Some((need, left)) => !hard && !warning && free().is_some_and(|free| free >= need + left),
            })
        {
            self.soft_until = 0;
        }
        let paused = hard || self.soft_until != 0;
        if self.guard && was && !paused {
            self.recovered_at = Some(now);
        }
        paused
    }
}

/// A frame ended, and so much of the card's memory is ours to use. On a small card Super Resolution and the engine's own filters take its place while
/// pictures are generated or memory is short. (Forced, [`force_enabled`]: never.) From Tequila's `rr.rs` (GPL-3.0-or-later).
pub(super) fn has_room(room: u64, short: bool) {
    // card::look calls us once per engine frame, including after a switch away from DLSS.
    // Poll even when RR is disabled, forced, unavailable or the budget query failed.
    poll(short);
    if !enabled() {
        return;
    }
    if force_enabled() {
        // (Chosen while it had stepped aside: it is back at once.)
        if NO_ROOM.swap(false, Relaxed) {
            tracing::info!("Ray Reconstruction: forced on, it is back");
            super::dlss::log_state("rr_room_ok");
        }
        return;
    }
    let generates = room != 0 && room < NEEDS_CARD && super::generate::wanted().is_ok_and(|n| n > 0);
    let mut pressure = held(&PRESSURE);
    pressure.need = car_opt().then(|| NEED.load(Relaxed)).filter(|&n| n != 0);
    let is = pressure.update(room, generates, short, now_ms(), super::card::memory_used);
    let was = NO_ROOM.swap(is, Relaxed);
    drop(pressure);
    match (was, is) {
        (false, true) => tracing::info!(
            "Ray Reconstruction: {} MiB of the card's memory are less than it needs while {}: Super Resolution takes its place (Ray Reconstruction on \"force on\": it does not)",
            room >> 20,
            if generates && !car_opt() { "pictures are generated" } else { "memory is short" }
        ),
        (true, false) => tracing::info!("Ray Reconstruction: there is room for it again"),
        _ => {}
    }
    if was != is {
        super::dlss::log_state(if is { "rr_no_room" } else { "rr_room_ok" });
    }
}

/// Which of the engine's own filters `LARP_TITLE_DENOISERS` leaves out: none unless it is said. Without them the model has rawer light to see, but
/// windows of cars take on red reflections, and pictures full of reflections take the card up to a third longer (Tequila's `run.rs`). What Ray
/// Reconstruction is told of the distance of mirrored light is their work too. So it can be switched at any time, and the engine stays as it is.
fn left_out(value: &str) -> [bool; 2] {
    let value = value.trim();
    [value == "0" || value.eq_ignore_ascii_case("reflections"), value == "0"]
}

/// A float written by the engine and its redirected slot in nearby memory.
struct GlassRead {
    engine: usize,
    ours: usize,
    raw: f32,
    aimed: Vec<(usize, Vec<u8>, &'static [u8])>,
}

impl GlassRead {
    fn set(&self, off: bool) {
        // SAFETY: both addresses live for the process lifetime and are 4-byte aligned.
        unsafe {
            let engine = (*(self.engine as *const AtomicU32)).load(Relaxed);
            (*(self.ours as *const AtomicU32)).store(if off { self.raw.to_bits() } else { engine }, Relaxed);
        }
    }
}

static GLASS_RAYS: OnceLock<Vec<GlassRead>> = OnceLock::new();

fn keep_glass_rays_from(raw_keeps: Option<&str>, glass_switch: Option<&str>) -> bool {
    let kept_raw = raw_keeps.is_some_and(|s| s.split(',').any(|w| w.trim().eq_ignore_ascii_case("glass")));
    let disabled = glass_switch.is_some_and(|v| ["0", "off", "false", "no"].contains(&v.trim().to_ascii_lowercase().as_str()));
    kept_raw || disabled
}

fn keep_glass_rays() -> bool {
    keep_glass_rays_from(std::env::var("LARP_RAW_KEEPS").ok().as_deref(), std::env::var("LARP_RR_GLASS_RAYS").ok().as_deref())
}

fn aimed_patch(expect: &[u8], address: usize, at: usize, ours: usize) -> Option<Vec<u8>> {
    let end = at.checked_add(expect.len())?;
    if address.checked_add(4)? > expect.len() {
        return None;
    }
    let disp = i32::try_from(ours as isize - end as isize).ok()?;
    let mut new = expect.to_vec();
    new[address..address + 4].copy_from_slice(&disp.to_le_bytes());
    Some(new)
}

unsafe fn restore_aimed(aimed: Vec<(usize, Vec<u8>, &'static [u8])>) {
    for (at, new, old) in aimed {
        // SAFETY: by contract; bytes are verified before restoring.
        let _ = unsafe { larp_loader::patch(at, &new, old) };
    }
}

unsafe fn install_glass_rays(base: usize, build: &larp_game::KnownBuild) -> Vec<GlassRead> {
    let mut all = Vec::new();
    for v in build.glass_rays {
        let engine = base + v.rva;
        let result = larp_loader::near_data(engine, 8).map_err(|e| e.to_string()).and_then(|ours| {
            let mut aimed = Vec::new();
            for p in v.places {
                let at = base + p.rva;
                let Some(new) = aimed_patch(p.expect, p.address, at, ours) else {
                    // SAFETY: by contract.
                    unsafe { restore_aimed(aimed) };
                    return Err(format!("+{:#x}: out of reach", p.rva));
                };
                // SAFETY: by contract; original bytes verified before patching.
                if let Err(e) = unsafe { larp_loader::patch(at, p.expect, &new) } {
                    // SAFETY: by contract.
                    unsafe { restore_aimed(aimed) };
                    return Err(format!("+{:#x}: {e}", p.rva));
                }
                aimed.push((at, new, p.expect));
            }
            Ok(GlassRead { engine, ours, raw: v.raw, aimed })
        });
        match result {
            Ok(one) => {
                // Start with the title's own value until Ray Reconstruction turns on.
                one.set(false);
                all.push(one);
            }
            Err(e) => {
                tracing::warn!("Ray Reconstruction: glass-ray decimation stays enabled ({}): {e}", v.name);
                for prev in all.drain(..) {
                    // SAFETY: by contract.
                    unsafe { restore_aimed(prev.aimed) };
                }
                break;
            }
        }
    }
    all
}

/// Switches redirected glass-ray parameters between all-4-rays (when DLSS RR is active) and the engine's own values.
/// (Those too while VIPT draws what windows mirror: all four rays of every pixel would be for nothing.)
pub(super) fn sync_glass_rays() {
    if let Some(glass) = GLASS_RAYS.get() {
        let disable_decimation = on() && !super::vipt::has_the_panes();
        glass.iter().for_each(|r| r.set(disable_decimation));
    }
}

/// Leaves them out: only at the start.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn filters_off(base: usize) {
    let Some(build) = larp_game::identify(crate::title::BUILD) else { return };
    let which = left_out(&std::env::var("LARP_TITLE_DENOISERS").unwrap_or_default());
    for p in [build.denoiser_filters, build.denoiser_histories].into_iter().zip(which).filter(|(_, off)| *off).flat_map(|(all, _)| all) {
        // SAFETY: by contract; the bytes are compared.
        match unsafe { larp_loader::patch(base + p.rva, p.expect, p.write) } {
            Ok(()) => tracing::info!("LARP_TITLE_DENOISERS: the engine's {}", p.name),
            Err(e) => tracing::warn!("LARP_TITLE_DENOISERS: the engine's filter stays ({} at +{:#x}): {e}", p.name, p.rva),
        }
    }
    if !keep_glass_rays() {
        // SAFETY: by contract.
        let glass = unsafe { install_glass_rays(base, build) };
        if !glass.is_empty() {
            tracing::info!("Ray Reconstruction: glass-ray decimation disabled while RR is active (LARP_RR_GLASS_RAYS=0 or LARP_RAW_KEEPS=glass restores)");
            let _ = GLASS_RAYS.set(glass);
        }
    }
}

// ---- The camera ---------------------------------------------------------------------------------------------------------------------------

type Matrix = [[f32; 4]; 4];

/// The engine's camera, as its constants of 480 bytes have it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct View {
    /// From the world's axes to the camera's, and back.
    turned: Matrix,
    back: Matrix,
    eye: [f32; 3],
    /// By how much the picture is moved.
    jitter: [f32; 2],
    /// From the camera to the picture, which is not moved here.
    pub(super) projection: Matrix,
}

pub(super) const VIEW: usize = 480;

impl View {
    /// `None`: they are no camera's.
    pub(super) fn of(bytes: &[u8; VIEW]) -> Option<View> {
        let word = |i: usize| f32::from_le_bytes([bytes[4 * i], bytes[4 * i + 1], bytes[4 * i + 2], bytes[4 * i + 3]]);
        let block = |at: usize| -> Matrix { std::array::from_fn(|r| std::array::from_fn(|c| word(at + 4 * r + c))) };
        let (turned, mut projection, back) = (block(0), block(16), block(32));
        let along = |i: usize, j: usize| (0..3).map(|k| turned[i][k] * turned[j][k]).sum::<f32>();
        let axes = (0..3).all(|i| (0..3).all(|j| (along(i, j) - f32::from(u8::from(i == j))).abs() < 1e-3 && (turned[i][j] - back[j][i]).abs() < 1e-4));
        let last = [0.0, 0.0, 0.0, 1.0];
        let still = [&turned, &back].iter().all(|m| (0..3).all(|i| m[i][3] == 0.0) && m[3] == last);
        let offset = [word(48), word(49), word(50)];
        let numbers = offset.iter().chain(projection.iter().flatten()).all(|v| v.is_finite());
        if !(axes && still && numbers && projection[0][0] > 0.0 && projection[1][1] > 0.0 && projection[2][3] == -1.0 && projection[3][3] == 0.0) {
            return None;
        }
        let jitter = [projection[2][0], projection[2][1]];
        (projection[2][0], projection[2][1]) = (0.0, 0.0);
        Some(View { turned, back, eye: offset.map(|v| -v), jitter, projection })
    }

    /// From the world to the camera, with where it is.
    pub(super) fn of_world(&self) -> Matrix {
        let mut m = self.turned;
        for (axis, to) in m[3][..3].iter_mut().enumerate() {
            *to = -(0..3).map(|i| self.eye[i] * self.turned[i][axis]).sum::<f32>();
        }
        m
    }

    /// Its three axes in the world, right, up and back, with how it makes a picture and depth behind them.
    pub(super) fn lens(&self) -> [f32; 13] {
        let ([right, up, back, _], p) = (&self.back, &self.projection);
        let axis = |a: &[f32; 4], last: f32| [a[0], a[1], a[2], last];
        let mut all = [p[2][2]; 13];
        [axis(right, p[0][0]), axis(up, p[1][1]), axis(back, p[3][2])].iter().enumerate().for_each(|(i, row)| all[4 * i..4 * i + 4].copy_from_slice(row));
        all
    }

    /// The camera of the next frame, if it goes on as from `before` to this one.
    fn next(&self, before: &View) -> View {
        // (Both turn only: the way back is the matrix on its side.)
        let turned: Matrix = std::array::from_fn(|i| std::array::from_fn(|j| {
            (0..4).flat_map(|k| (0..4).map(move |l| (k, l))).map(|(k, l)| self.turned[i][k] * before.turned[l][k] * self.turned[l][j]).sum()
        }));
        let back = std::array::from_fn(|i| std::array::from_fn(|j| turned[j][i]));
        View { turned, back, eye: std::array::from_fn(|i| 2.0 * self.eye[i] - before.eye[i]), ..*self }
    }

    /// Whether it looks from the same place the same way as another, and makes a picture alike.
    fn same(&self, other: &View) -> bool {
        self.eye == other.eye && self.turned == other.turned && self.alike(other)
    }

    /// Whether it makes a picture as another does, from less than a hundred metres away: that of a shadow or a mirror does not.
    fn alike(&self, other: &View) -> bool {
        let lens = |v: &View| [v.projection[0][0], v.projection[1][1]];
        lens(self).iter().zip(lens(other)).all(|(a, b)| (a / b - 1.0).abs() < 0.05) && (0..3).map(|i| (self.eye[i] - other.eye[i]).powi(2)).sum::<f32>() < 1e4
    }

    /// Whether a picture drawn with it is moved by so many pixels.
    pub(super) fn moved(&self, jitter: [f32; 2], render: [u32; 2]) -> bool {
        (0..2).all(|a| (self.jitter[a] * render[a] as f32 * [-0.5, 0.5][a] - jitter[a]).abs() < 0.015)
    }
}

// ---- What recorders tell -------------------------------------------------------------------------------------------------------------------

/// The formats the surfaces' targets are seen in. The first has the colours, the second how smooth they are (red) and the way they face (the other
/// three), the third what they mirror head on, in a way
/// of its own (`shaders/guides.hlsl`). The engine draws its world into two sets of targets that differ in the fifth: with how things moved, and without.
const SURFACES: [[u32; 6]; 2] = [[29, 28, 28, 28, 34, 28], [29, 28, 28, 28, 28, 28]];
const COLOUR: u32 = 29;
const NUMBERS: u32 = 28;

struct Surfaces {
    frame: u64,
    depth: u32,
    size: [u32; 2],
    textures: [Weak<Tex>; 3],
}

struct Camera {
    frame: u64,
    depth: u32,
    size: [u32; 2],
    /// It is the one the picture is drawn with for sure, and not one of before.
    drawn: bool,
    view: View,
}

#[derive(Default)]
struct Told {
    surfaces: VecDeque<Surfaces>,
    cameras: VecDeque<Camera>,
}

static TOLD: Mutex<Told> = Mutex::new(Told { surfaces: VecDeque::new(), cameras: VecDeque::new() });

fn keep<T>(all: &mut VecDeque<T>, one: T) {
    if all.len() >= 32 {
        all.pop_front();
    }
    all.push_back(one);
}

fn size(tex: &Tex) -> [u32; 2] {
    [tex.title.width as u32, tex.title.height]
}

/// These are bound, seen in these formats, the colours first and depth behind them.
pub(super) fn targets(formats: &[u32], bound: &[Bound], frame: u64) {
    let count = SURFACES[0].len();
    if !SURFACES.iter().any(|of| formats == of) || bound.len() <= count {
        return;
    }
    let (all, depth) = (&bound[..count], &bound[count].tex);
    if !depth.depth() || all.iter().any(|b| size(&b.tex) != size(depth)) {
        return;
    }
    let one = Surfaces { frame, depth: depth.id, size: size(depth), textures: [0, 1, 2].map(|i| Arc::downgrade(&all[i].tex)) };
    let mut told = held(&TOLD);
    told.surfaces.retain(|s| s.depth != one.depth);
    keep(&mut told.surfaces, one);
}

/// The draw that writes how everything moved: its programs.
const MOVED: [u64; 2] = [0x4adc_feaa_24ae_6450, 0x9ab9_6b7a_002d_6ac8];
/// Dispatches that trace what is mirrored.
const TRACED: [u64; 2] = [0x7168_dd78_1ca7_efb9, 0xfd83_93c7_f4e0_e3da];
/// The engine's filters of traced light: a draw's program before its pixels, those of its pixels, and a dispatch.
const FILTERED: u64 = 0x66d4_8483_2187_660b;
const FILTERED_PIXELS: [u64; 2] = [0xb0b1_3939_3368_8a5a, 0x791a_92af_b55b_daf6];
const FILTERED_GROUPS: u64 = 0x6338_1c32_50b2_87fa;
/// Where depth is among what every program can read.
const DEPTH: (u8, u32) = (0, 94);

impl Recorder {
    /// The last draw or dispatch may be one of those that say something of the camera or of traced light.
    ///
    /// # Safety
    /// As [`Recorder::draw`], right behind it.
    pub(super) unsafe fn tell_of_rays(&mut self, pipe: Pipe) {
        let draw = pipe == Pipe::Graphics;
        let [compute, vertex, pixel] = self.hashes();
        // Where the camera's constants are, and whether its picture is the one that is drawn for sure.
        let (camera, drawn) = match (compute, vertex, pixel) {
            // SAFETY: the caller's.
            (Some(objects::TRACE), ..) => return unsafe { self.reflection_trace(pipe) },
            (Some(c), ..) if reflections::water_pass(c) => {
                unsafe { self.capture_reflections(pipe, c) };
                return;
            }
            (Some(c @ super::rr_hit::RESOLVE), ..) => {
                // The resolve's 480-byte block is the previous view. Use the current
                // motion draw or trace for the camera, even when both are recorded now.
                unsafe {
                    if !self.capture_reflections(pipe, c) {
                        self.keep_distance(pipe);
                    }
                }
                return;
            }
            (Some(c), ..) if TRACED.contains(&c) => ((1, 18), false),
            (Some(FILTERED_GROUPS), ..) => ((1, 11), false),
            (None, Some(v), Some(p)) if [v, p] == MOVED || [p, v] == MOVED => ((1, 1), true),
            (None, Some(FILTERED), Some(p)) if FILTERED_PIXELS.contains(&p) => ((1, 12), false),
            _ => return,
        };
        // SAFETY: the caller's, all the way down.
        unsafe {
            let Some(Says::Constant { address, size: bytes }) = self.says(pipe, camera.0, camera.1) else { return };
            let r = self.shared();
            let mut constants = [0u8; VIEW];
            if (bytes as usize) < VIEW || !r.space.read(r.space.title_address(address), constants.as_mut_ptr(), VIEW as u64) {
                return;
            }
            let Some(view) = View::of(&constants) else { return };
            let depth = if drawn {
                self.bound_depth()
            } else {
                match self.says(pipe, DEPTH.0, DEPTH.1) {
                    Some(Says::Shader { resource, .. }) => r.textures.get(resource.object),
                    _ => None,
                }
            };
            let Some(depth) = depth else { return };
            let picture = if draw {
                let viewport: [u32; 6] = get(self.ctx() + super::engine::at::VIEWPORT);
                [viewport[2], viewport[3]].map(|v| f32::from_bits(v).round() as u32)
            } else {
                size(&depth)
            };
            if compute == Some(FILTERED_GROUPS) || vertex == Some(FILTERED) {
                self.reflection_filter(pipe, depth.id, r.space.frames());
            }
            keep(&mut held(&TOLD).cameras, Camera { frame: r.space.frames(), depth: depth.id, size: picture, drawn, view });
        }
    }
}

// ---- What there is for a picture ------------------------------------------------------------------------------------------------------------

/// What was told so many frames ago still counts: lists of a frame are recorded beside each other, and a picture may come before what is told of it.
const FRESH: u64 = 12;

/// The picture that is to be made.
#[derive(Clone, Copy)]
pub(super) struct Wanted<'a> {
    pub(super) render: [u32; 2],
    pub(super) jitter: [f32; 2],
    pub(super) depth: &'a Arc<Tex>,
    pub(super) vectors: &'a Arc<Tex>,
    /// It is of light, not of colours from 0 to 1; how things moved is as large as it is shown.
    pub(super) hdr: bool,
    pub(super) vectors_at_output: bool,
}

/// What there is for it.
pub(super) struct Found {
    pub(super) view: Option<View>,
    surfaces: [Arc<Tex>; 3],
    /// How far mirrored light went: ours, at home.
    mirrored: Option<(Arc<ID3D12Resource>, DXGI_FORMAT, [u32; 2])>,
    /// Both the conversion and a possible second, overlapping list borrow these.
    guides: OnceLock<Arc<Made5>>,
    snapshots: reflections::Snapshots,
    objects: Option<objects::Input>,
    nothing: u64,
    vectors: Arc<Tex>,
    current: Option<View>,
    previous: Option<(View, [f32; 2])>,
    motion: OnceLock<Arc<ID3D12Resource>>,
    pub(super) depth: Arc<Tex>,
}

impl Found {
    pub(super) fn history(&self, frame: u64, render: [u32; 2]) -> Option<(u64, [u32; 2], View)> {
        self.current.map(|view| (frame, render, view))
    }

    pub(super) fn previous(&mut self, last: Option<(u64, [u32; 2], View)>, frame: u64, render: [u32; 2], scale: [f32; 2]) {
        if reflections::motion() && self.current.is_some()
            && let Some((at, size, view)) = last
            && at.checked_add(1) == Some(frame) && size == render
            && scale.iter().all(|v| v.is_finite() && *v != 0.0)
        {
            self.previous = Some((view, scale));
        }
    }

    pub(super) fn specular_motion(&self) -> Option<&ID3D12Resource> {
        self.motion.get().map(Arc::as_ref)
    }

    /// All that is read of the engine's.
    pub(super) fn textures(&self) -> impl Iterator<Item = &Arc<Tex>> {
        self.surfaces.iter()
    }
}

/// Why there is not enough for a picture, and how many frames ago there was, if the surfaces of then are still known.
#[derive(Debug)]
pub(super) struct Missing {
    why: String,
    pub(super) since: Option<u64>,
}

impl Missing {
    pub(super) fn why(&self) -> &str {
        &self.why
    }
}

impl<T: Into<String>> From<T> for Missing {
    fn from(why: T) -> Missing {
        Missing { why: why.into(), since: None }
    }
}

fn camera(told: &Told, w: &Wanted, now: u64) -> Option<View> {
    let fits = |c: &&Camera| c.depth == w.depth.id && c.size == w.render && now.abs_diff(c.frame) <= FRESH;
    let of = |ok: &dyn Fn(&&Camera) -> bool| told.cameras.iter().rev().filter(fits).find(ok).map(|c| c.view);
    let moved = |c: &&Camera| c.view.moved(w.jitter, w.render);
    // (One of the frame before is a frame off, and is better than a picture made another way in between.)
    of(&|c| c.drawn && moved(c)).or_else(|| of(&moved)).or_else(|| of(&|c| c.drawn)).or_else(|| of(&|_| true))
}

/// What there is for the picture at frame `now`; an error says what is missing.
fn look(told: &Told, w: &Wanted, now: u64) -> Result<Found, Missing> {
    if !w.hdr {
        return Err("the engine's picture is not one of light".into());
    }
    if w.vectors_at_output || size(w.vectors).iter().zip(w.render).any(|(s, r)| *s < r) {
        return Err("what the engine says of movement is of another size".into());
    }
    let surfaces = told.surfaces.iter().find(|s| s.depth == w.depth.id).ok_or_else(|| {
        // A menu can switch depth targets as well as stop drawing surfaces.
        // A different depth still being drawn is not evidence of a menu.
        let since = told.surfaces.iter().map(|s| now.abs_diff(s.frame)).min().filter(|&age| age > FRESH);
        Missing { why: "the engine's surfaces are not found".into(), since }
    })?;
    if surfaces.size != w.render {
        return Err(format!("the engine's surfaces are {:?}, the picture is {:?}", surfaces.size, w.render).into());
    }
    let since = now.abs_diff(surfaces.frame);
    if since > FRESH {
        return Err(Missing { why: "the engine draws no surfaces".into(), since: Some(since) });
    }
    let [a, b, c] = surfaces.textures.each_ref().map(Tex::still);
    let textures = a.zip(b).zip(c).map(|((a, b), c)| [a, b, c]).ok_or("the engine's surfaces are gone")?;
    let view = camera(told, w, now);
    if view.is_none() {
        without("the engine's camera is not found: it goes on with the surfaces");
    }
    let current = told.cameras.iter().filter(|c| {
        c.frame == now && c.depth == w.depth.id && c.size == w.render && c.view.moved(w.jitter, w.render)
    }).max_by_key(|c| c.drawn).map(|c| c.view);
    Ok(Found {
        view, surfaces: textures, mirrored: super::rr_hit::kept(w.depth.id, now), guides: OnceLock::new(), depth: w.depth.clone(),
        snapshots: Default::default(), objects: None, nothing: 0, vectors: w.vectors.clone(), current, previous: None, motion: OnceLock::new(),
    })
}

/// The last frame in which the engine drew surfaces.
pub(super) fn surfaces_drawn() -> Option<u64> {
    held(&TOLD).surfaces.iter().map(|s| s.frame).max()
}

static USED: AtomicU64 = AtomicU64::new(0);

/// What there is for a picture. Not enough: the log says why.
pub(super) fn find(r: &Renderer, wanted: &Wanted) -> Result<Found, Missing> {
    let frame = r.space.frames();
    let snapshots = reflections::take(wanted, frame);
    let mut found = look(&held(&TOLD), wanted, frame).inspect_err(|missing| without(&missing.why))?;
    found.nothing = r.nothing.va;
    found.snapshots = snapshots;
    found.objects = objects::find(r, wanted, frame);
    if reflections::motion() && !super::raw::goes() {
        found.view = found.current.or(found.view);
    }
    Ok(found)
}

fn without(why: &str) {
    crate::journal::without_rays(why);
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = held(&SAID);
    if said.len() < 20 && !said.iter().any(|s| s == why) {
        tracing::warn!("Ray Reconstruction: a picture without it or without a part of what it wants: {why}");
        said.push(why.to_owned());
    }
}

/// It made a picture.
pub(super) fn made() {
    crate::journal::by_rays();
    if BACKOFF.reset(None) {
        tracing::info!("Ray Reconstruction: active again");
        super::dlss::log_state("rr_resumed");
    }
    if USED.fetch_add(1, Relaxed) == 0 {
        tracing::info!("Ray Reconstruction: makes the pictures now");
    }
}

/// Thirty consecutive refusals give the library time to recover.
pub(super) fn refused(why: &str) {
    without(why);
    if let Some(seconds) = BACKOFF.fail(now_ms(), recover(), None) {
        if recover() {
            tracing::warn!("Ray Reconstruction: temporarily stepped aside after repeated failures; retrying in {seconds}s");
        } else {
            tracing::warn!("Ray Reconstruction: given up until the game ends");
        }
        super::dlss::log_state("rr_refused");
    }
}

// ---- The shape it takes ---------------------------------------------------------------------------------------------------------------------

const PROGRAM: &[u8] = include_bytes!("../../shaders/guides.dxil");
const WORDS: usize = 40;
const READS: u32 = 14;

/// Colours; what is mirrored head on; the way surfaces face and how rough they are; how far what they mirror is; where the picture of now counts.
const FORMATS: [DXGI_FORMAT; 5] =
    [DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16_FLOAT, DXGI_FORMAT_R8_UNORM];
type Made5 = [ID3D12Resource; 5];

/// What Ray Reconstruction is given beside the picture. All of them are at home.
pub(super) struct Guides<'a> {
    /// The first four of [`FORMATS`].
    pub(super) surfaces: [&'a ID3D12Resource; 4],
    pub(super) mask: Option<&'a ID3D12Resource>,
}

impl Guides<'_> {
    /// The first four as programs see them.
    pub(super) fn seen(&self) -> [super::passes::Seen<'_>; 4] {
        [0, 1, 2, 3].map(|i| (self.surfaces[i], FORMATS[i]))
    }
}

/// What else the guides are made of.
pub(super) struct Beside<'a> {
    pub(super) color: &'a Arc<Tex>,
    /// The engine's masks: where light of its own is, and what is seen through.
    pub(super) masks: [Option<&'a Arc<Tex>>; 2],
    pub(super) planes: [f32; 2],
    pub(super) inverted: bool,
}

const WARM: u32 = 300;

/// The current generation is the only one recorders can acquire. A lease spans the
/// entire recording, including any gap *before* opening a list. Once detached,
/// a generation gets its cutoff only when no recorder can still open another list.
pub(super) struct Cache<K, T> {
    pub(super) current: Option<(K, Arc<T>)>,
    idle: u32,
    left: Vec<(Option<Instant>, Arc<T>)>,
}

impl<K, T> Cache<K, T> {
    pub(super) const fn new() -> Self {
        Self { current: None, idle: 0, left: Vec::new() }
    }

    pub(super) fn acquire(&mut self, fits: impl FnOnce(&K) -> bool) -> Option<Arc<T>> {
        let (_, resource) = self.current.as_ref().filter(|(key, _)| fits(key))?;
        self.idle = 0;
        Some(resource.clone())
    }

    fn detach(&mut self) {
        if let Some((_, resource)) = self.current.take() {
            self.left.push((None, resource));
        }
    }

    pub(super) fn install(&mut self, key: K, resource: T) -> Arc<T> {
        self.detach();
        let resource = Arc::new(resource);
        self.current = Some((key, resource.clone()));
        self.idle = 0;
        resource
    }

    /// Return the completed generations to the caller to drop *after* unlocking.
    /// Resizes always need the same GPU safety, even with idle retirement disabled.
    pub(super) fn poll(&mut self, retire: bool, pressure: bool, through: impl Fn(Instant) -> bool) -> Vec<Arc<T>> {
        if retire && self.current.is_some() {
            self.idle = self.idle.saturating_add(1);
            if pressure || self.idle >= WARM {
                self.detach();
            }
        }
        self.left.extract_if(.., |(cutoff, resource)| {
            if cutoff.is_none() && Arc::get_mut(resource).is_some() {
                *cutoff = Some(Instant::now());
            }
            cutoff.is_some_and(&through)
        }).map(|(_, resource)| resource).collect()
    }
}

static PASS: Mutex<Option<Pass>> = Mutex::new(None);
static GUIDES: Mutex<Cache<([u32; 2], bool), Made5>> = Mutex::new(Cache::new());
// The renderer and its Submission are installed once for the life of the process.
static LISTS: OnceLock<Arc<dyn Lists>> = OnceLock::new();

pub(super) fn watch(renderer: &Renderer) {
    LISTS.get_or_init(|| renderer.lists.clone());
}

/// Postpone aging out scratch if a list as old as the grace period is still in flight.
fn prune_due(frame: u64, trim: bool, through: impl FnOnce(Instant) -> bool) -> bool {
    trim && frame.is_multiple_of(60) && Instant::now().checked_sub(super::dlss::GONE).is_some_and(through)
}

// VK #5238. No context can reuse the guides after a switch away from DLSS.
// Keep the normal warm period for a transient RR miss on the same backend.
fn detach_guides(dlss: bool, active: bool, short: bool, trim: bool) -> bool {
    (!dlss && trim) || (short && !(dlss && active))
}

fn poll(short: bool) {
    static RETIRE: OnceLock<bool> = OnceLock::new();
    // Keep polling after switching upscalers, including when NGX was never installed.
    if prune_due(super::frames::now(), dlss_inputs::vram_trim(), |at| LISTS.get().is_none_or(|lists| lists.through(at))) {
        super::overlap::prune();
        super::raw::prune();
        dlss_inputs::prune();
    }
    let Some(lists) = LISTS.get() else { return };
    let retire = *RETIRE.get_or_init(|| dlss_inputs::says("LARP_PC_RR_GUIDE_RETIRE"));
    let pressure = detach_guides(super::dlss::may_reconstruct(), on(), short, dlss_inputs::vram_trim());
    // Submission::through covers open, delayed and submitted pairs on every queue.
    // Device removal can signal all fence values without completing any work.
    let through = |when| lists.through(when) && super::card::get().is_some_and(|card| {
        // SAFETY: a plain query of the installed device.
        unsafe { card.device.GetDeviceRemovedReason() }.is_ok()
    });
    let done = held(&GUIDES).poll(retire, pressure, through);
    drop(done);
    objects::poll(retire, pressure, through);
    reflections::poll(retire, pressure, &through);
    glow::poll(retire, pressure, through);
    super::rr_hit::poll(retire, pressure, through);
    super::dlss::sweep(through);
}

/// Makes the program before a picture needs it.
pub(super) fn ahead(device: &ID3D12Device) -> Result<(), String> {
    let mut pass = held(&PASS);
    if pass.is_none() {
        *pass = Some(Pass::with_buffers(device, PROGRAM, WORDS as u32, READS, FORMATS.len() as u32, 2)?);
    }
    Ok(())
}

// Flags in word 15 of [`words`].
const HAS_DISTANCE: u32 = 1;
const HAS_MASK: u32 = 1 << 1;
const HAS_DEPTH: u32 = 1 << 2;
const DEPTH_INVERTED: u32 = 1 << 3;
const HAS_LIGHT: u32 = 1 << 4;
const HAS_THROUGH: u32 = 1 << 5;
const SKIP_HIT: u32 = 1 << 6;
const ROUGH_IN_NORMAL: u32 = 1 << 7;
/// Attenuate luminance-only bias on rough surfaces. Explicit fallback
/// diagnostics keep the original curve, as does LARP_RR_FIREFLY_BIAS_FIX=0.
const FIREFLY_BIAS_FIX: u32 = 1 << 8;
/// Distances count for surfaces as rough as the engine traces: at High its program of material masks (`f0c91b4d2578f5bf`) traces every pixel up to
/// 0.5 and none from 0.75, so what it measured on satin and matte paint was given away between 0.36 and 0.48.
const TRACED_REACH: u32 = 1 << 9;
/// The picture has Max Ray Tracing's raw rays: how bright a surface is says nothing of whether it changed, however smooth it is.
const RAW_RAYS: u32 = 1 << 11;
/// Fill raw_distance's untraced result during conversion, without rereading the normal guide.
const UNTRACED: u32 = 1 << 12;
/// Two pixels each way lie over one of how far mirrored light went.
const HALF: u32 = 1 << 10;

pub(super) fn firefly_fix() -> bool {
    static FIX: OnceLock<bool> = OnceLock::new();
    *FIX.get_or_init(|| dlss_inputs::says("LARP_RR_FIREFLY_BIAS_FIX"))
}

/// `LARP_PC_GUIDE_OPT=0`: distances end at a roughness of 0.48 and a bright spark on smooth surfaces forgets the frames before it under Max Ray Tracing
/// too; both as before.
pub(super) fn guide_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| dlss_inputs::says("LARP_PC_GUIDE_OPT"))
}

/// The two distances the engine gives in either order, the nearer one first, if depth can be made a distance by them.
fn near_and_far(planes: [f32; 2]) -> Option<[f32; 2]> {
    let (near, far) = (planes[0].min(planes[1]), planes[0].max(planes[1]));
    (near.is_finite() && far.is_finite() && near > 0.0 && far > near).then_some([near, far])
}

/// What the program is told: the size, which way it looks at a surface without a camera, the camera, what is there, and how far depth reaches.
fn words(render: [u32; 2], view: Option<&View>, flags: u32, distance: [u32; 2], planes: [f32; 2]) -> [u32; WORDS] {
    let mut w = [0; WORDS];
    w[..4].copy_from_slice(&[render[0], render[1], 0.5f32.to_bits(), view.is_some().into()]);
    if let Some(view) = view {
        for (row, axis) in view.back.iter().take(3).enumerate() {
            w[4 + 4 * row..7 + 4 * row].copy_from_slice(&[axis[0], axis[1], axis[2]].map(f32::to_bits));
        }
        (w[7], w[11]) = (view.projection[0][0].to_bits(), view.projection[1][1].to_bits());
    }
    w[15] = flags;
    w[16..20].copy_from_slice(&[distance[0], distance[1], planes[0].to_bits(), planes[1].to_bits()]);
    w
}

struct GuideInputs<'a> {
    reads: [Option<super::passes::Seen<'a>>; READS as usize],
    words: [u32; WORDS],
    unread: Option<&'a Arc<Tex>>,
    untraced: bool,
}

// Share format selection, mask policy and snapshot validation without acquiring any guide UAVs.
fn guide_inputs<'a>(found: &'a Found, render: [u32; 2], beside: &Beside<'a>, raw: Option<&super::raw::Distance>) -> GuideInputs<'a> {
    let seen = |t: &'_ Arc<Tex>, format: u32| t.view_format(format, false, 0).map(|f| DXGI_FORMAT(f as i32)).unwrap_or_else(|| plain(DXGI_FORMAT(t.format as i32)));
    let [colour, facing, head_on] = &found.surfaces;
    let planes = near_and_far(beside.planes);
    let depth = planes.and_then(|_| found.depth.view_format(0, false, 0)).map(|f| (&found.depth.resource, DXGI_FORMAT(f as i32)));
    let policy = Masks::now();
    let [light, through] = beside.masks.map(|m| m.and_then(|t| Some((&t.resource, dlss_inputs::mask_format(t, render)?))));
    // (One of the engine's that our program cannot read goes to the model as it is.)
    let unread = beside.masks[0].filter(|_| light.is_none());
    let masked = unread.is_none() && (light.is_some() || through.is_some() || policy.by_brightness());
    let distance = found.mirrored.as_ref().filter(|_| raw.is_none());
    let untraced = raw.is_some_and(|r| r.untraced() && super::dlss::pipe_opt());
    let size = distance.map_or([0; 2], |d| d.2);
    let flags = [
        (distance.is_some(), HAS_DISTANCE),
        (masked, HAS_MASK),
        (depth.is_some(), HAS_DEPTH),
        (beside.inverted, DEPTH_INVERTED),
        (light.is_some(), HAS_LIGHT),
        (through.is_some(), HAS_THROUGH),
        (raw.is_some(), SKIP_HIT),
        (untraced, UNTRACED),
        (policy == Masks::Auto && light.is_none() && firefly_fix(), FIREFLY_BIAS_FIX),
        (distance.is_some() && size.map(|s| 2 * s) == render, HALF),
        (guide_opt(), TRACED_REACH),
        (guide_opt() && super::raw::goes(), RAW_RAYS),
    ];
    let mut flags: u32 = flags.into_iter().filter(|(on, _)| *on).map(|(_, bit)| bit).sum();
    let normal = Some((&facing.resource, seen(facing, NUMBERS)));
    let mut reads = [
        Some((&colour.resource, seen(colour, COLOUR))),
        normal,
        normal,
        Some((&head_on.resource, seen(head_on, NUMBERS))),
        distance.map(|d| (d.0.as_ref(), d.1)),
        Some((&beside.color.resource, plain(DXGI_FORMAT(beside.color.format as i32)))),
        depth,
        light,
        through,
        None, None, None, None, None,
    ];
    // Only identical resource AND format allow t1's red channel to stand in for t2.
    if reads[1] == reads[2] {
        flags |= ROUGH_IN_NORMAL;
    }
    let mut words = words(render, found.view.as_ref(), flags, size, planes.unwrap_or_default());
    let rays = raw.is_some();
    found.snapshots.bind(&mut reads, &mut words, rays);
    GuideInputs { reads, words, unread, untraced }
}

pub(super) struct FusedInputs<'a> {
    pub(super) reads: [Option<super::passes::Seen<'a>>; 12],
    pub(super) flags: u32,
    pub(super) stamp: u32,
}

pub(super) fn fused_inputs<'a>(found: &'a Found, render: [u32; 2], beside: &Beside<'a>) -> Option<FusedInputs<'a>> {
    let GuideInputs { reads, words, unread, .. } = guide_inputs(found, render, beside, None);
    if unread.is_some() {
        return None;
    }
    // Omit scene hit and scene grid. VIPT supplies the scene distance directly.
    let keep = HAS_MASK | HAS_LIGHT | HAS_THROUGH | ROUGH_IN_NORMAL | FIREFLY_BIAS_FIX | RAW_RAYS | reflections::WATER | reflections::WATER_RAYS;
    let flags = (words[15] & keep) | (u32::from(reads[6].is_some()) << 20) | ((words[21] & 3) << 24);
    Some(FusedInputs { reads: [0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 13].map(|i| reads[i]), flags, stamp: words[20] })
}

#[cfg(test)]
fn guides<'a>(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, found: &'a Found, render: [u32; 2], beside: &Beside<'a>) -> Result<Guides<'a>, String> {
    guides_in(device, &Batch::new(list), found, render, beside, None, None, false)
}

/// Records the guides and any replacement distance together. All textures are at home before and after.
#[expect(clippy::too_many_arguments, reason = "guide inputs and the consumer motion policy")]
pub(super) fn guides_in<'a>(
    device: &ID3D12Device,
    batch: &Batch,
    found: &'a Found,
    render: [u32; 2],
    beside: &Beside<'a>,
    raw: Option<super::raw::Distance>,
    sanitize: Option<(&Arc<Tex>, &mut Option<dlss_inputs::Clean>)>,
    skip_motion: bool,
) -> Result<Guides<'a>, String> {
    ahead(device)?;
    if found.guides.get().is_none() {
        // Only downsize u4 for a fixed mask-off policy. A temporarily missing
        // title mask must not force reallocation when it returns next frame.
        let small_mask = dlss_inputs::rr_gpu_opt() && Masks::now() == Masks::None && beside.masks.iter().all(Option::is_none);
        let key = (render, small_mask);
        let cached = held(&GUIDES).acquire(|size| *size == key);
        let lease = match cached {
            Some(lease) => lease,
            None => {
                let [a, b, c, d, e] = FORMATS.map(|f| texture(device, if small_mask && f == FORMATS[4] { [1, 1] } else { render }, f));
                let made = [a?, b?, c?, d?, e?];
                held(&GUIDES).install(key, made)
            }
        };
        let _ = found.guides.set(lease);
    }
    let guides = found.guides.get().ok_or("no guides")?.as_ref();
    let GuideInputs { reads, mut words, unread, untraced } = guide_inputs(found, render, beside, raw.as_ref());
    let masked = words[15] & HAS_MASK != 0;
    let rays = raw.is_some();
    let writes = [0, 1, 2, 3, 4].map(|i| (&guides[i], FORMATS[i]));
    let tries = super::raw::tries();
    if rays && !tries.guides {
        words[15] &= !(reflections::WATER | reflections::WATER_RAYS);
    }
    let moves = super::raw::specmv() || tries.motion;
    let clean = {
        let mut slot = held(&PASS);
        let Some(pass) = slot.as_mut() else { return Err("Ray Reconstruction guide pass is unavailable".into()) };
        // RR accepts only render-resolution motion. Keep the copies for SR too if
        // recording the raw distance or evaluating RR subsequently fails.
        let clean = sanitize.map(|(vectors, out)| {
            out.insert(dlss_inputs::clean_for_guides(device, batch, [(beside.color, render), (vectors, render)], guides))
        }).map_or([None, None], |clean| clean.each_ref().map(Option::as_ref));
        if clean == [None, None] {
            turn_batch(batch.list, &guides.each_ref().map(|g| (g, Is::Home, Is::Written)));
        }
        pass.run_with(device, batch, &words, &reads, &writes, &[found.nothing; 2], render.map(|s| s.div_ceil(8)));
        clean
    };
    let done = raw.filter(|_| !untraced).map(|raw| raw.record(device, batch, writes[2], writes[3]));
    let raw_done = done.is_some();
    dlss_inputs::guide_barriers(batch.list, guides, clean, false, raw_done);
    done.transpose()?;
    if rays && words[15] & reflections::WATER != 0 {
        reflections::record_water_hit(device, batch, words, &reads, writes[3], found.nothing).ok_or("the water's distances have no pass")?;
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::info!("Max Ray Tracing: Ray Reconstruction is told of the water, and not of the ground below it"));
    }
    if raw_done && moves {
        words[15] |= reflections::SCENE_RAYS;
    }
    // (With raw rays the model finds the movement of what is mirrored by the distances. The water's alone would give all else the ground's.)
    if !skip_motion && (!super::raw::goes() || moves)
        && let Some(motion) = reflections::record_motion(device, batch, found, words, reads, guides) {
        let _ = found.motion.set(motion);
    }
    let [a, b, c, d, mask] = guides;
    let mask = if masked { Some(mask) } else { unread.map(|t| &t.resource) };
    Ok(Guides { surfaces: [a, b, c, d], mask })
}

#[cfg(test)]
#[path = "rr_tests.rs"]
mod tests;

#[test]
fn refusals_retry_after_a_pause_or_immediately_on_request() {
    // (A test before this one may have left the engine with another upscaler.)
    super::upscaler::dlss_stands_in();
    let was = asked();
    let there = THERE.swap(true, Relaxed);
    let used = USED.load(Relaxed);
    held(&PRESSURE).trips = 3;
    ask(true);
    assert_eq!(held(&PRESSURE).trips, 0);
    for _ in 0..29 {
        refused("temporary failure");
        assert!(on());
    }
    refused("temporary failure");
    assert!(!on());
    if recover() {
        assert!(enabled());
        let until = BACKOFF.until.load(Relaxed);
        assert!(BACKOFF.waiting(|| until - 1));
        assert!(!BACKOFF.waiting(|| until));
        assert!(on());
        assert_eq!(BACKOFF.failed(), 0);
        made();
        assert_eq!(BACKOFF.streak.lock().unwrap().level, 0);
        for _ in 0..30 {
            refused("temporary failure");
        }
        assert!(!on());
        ask(true);
        assert!(on());
        assert_eq!(BACKOFF.failed(), 0);
        assert_eq!(BACKOFF.streak.lock().unwrap().level, 0);
    } else {
        ask(true);
        assert!(BACKOFF.permanent() && !on());
        BACKOFF.until.store(0, Relaxed);
        BACKOFF.reset(None);
    }
    // Forced, it is back at once from where memory was short; Max Ray Tracing that needed the force holds it.
    assert!(!forced_by_environment(), "the test needs an environment without it");
    NO_ROOM.store(true, Relaxed);
    ask_force(true);
    has_room(8 << 30, true);
    assert!(force_enabled() && !no_room_active());
    ask_force(false);
    assert!(!force_enabled());
    hold_force();
    assert!(force_enabled(), "until the next start");
    FORCE_HELD.store(false, Relaxed);
    THERE.store(there, Relaxed);
    ASKED.store(was, Relaxed);
    USED.store(used, Relaxed);
}

#[test]
fn firefly_bias_fades_only_luminance_and_preserves_the_title_masks() {
    use super::testgpu::{Gpu, committed};
    use windows::core::Interface;

    let debug = std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1");
    let Some(gpu) = Gpu::get() else {
        assert!(!debug, "D3D12 validation requested but no device is available");
        return;
    };
    let device = &gpu.device;
    if debug {
        device.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer requested");
    }
    let size = [6, 1];
    let buffer = committed(device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
    let input = |format, data: &[u8]| {
        let t = texture(device, size, format).unwrap();
        gpu.write_buffer(&buffer, 0, data);
        gpu.copy_rows(&t, &buffer, format, size, 256, true);
        t
    };
    // Sky, mirror, halfway through the fade, rough, rough with glass, dim.
    let normals = input(DXGI_FORMAT_R8G8B8A8_UNORM, &[
        0, 0, 0, 0, 255, 255, 15, 128, 194, 255, 15, 128, 64, 255, 15, 128, 64, 255, 15, 128, 255, 255, 15, 128,
    ]);
    let hdr: Vec<_> = [128.0f32, 128.0, 128.0, 128.0, 128.0, 1.0].into_iter()
        .flat_map(|red| [red, 0.0, 0.0, 1.0]).flat_map(f32::to_le_bytes).collect();
    let color = input(DXGI_FORMAT_R32G32B32A32_FLOAT, &hdr);
    let light = input(DXGI_FORMAT_R8_UNORM, &[0, 12, 34, 78, 90, 255]);
    let through = input(DXGI_FORMAT_R8_UNORM, &[0, 0, 0, 0, 153, 0]);
    let outputs = FORMATS.map(|format| texture(device, size, format).unwrap());
    let writes = [0, 1, 2, 3, 4].map(|i| (&outputs[i], FORMATS[i]));
    let mut pass = Pass::with_buffers(device, PROGRAM, WORDS as u32, READS, FORMATS.len() as u32, 2).unwrap();
    let mut mask = |flags| {
        let mut reads = [None; READS as usize];
        reads[1] = Some((&normals, DXGI_FORMAT_R8G8B8A8_UNORM));
        reads[2] = reads[1];
        reads[5] = Some((&color, DXGI_FORMAT_R32G32B32A32_FLOAT));
        reads[7] = (flags & HAS_LIGHT != 0).then_some((&light, DXGI_FORMAT_R8_UNORM));
        reads[8] = (flags & HAS_THROUGH != 0).then_some((&through, DXGI_FORMAT_R8_UNORM));
        gpu.run(|list| {
            turn_batch(list, &outputs.each_ref().map(|t| (t, Is::Home, Is::Written)));
            let constants = words(size, None, flags | HAS_MASK | ROUGH_IN_NORMAL, [0; 2], [0.1, 100.0]);
            pass.run_with(device, &Batch::new(list), &constants, &reads, &writes, &[unsafe { buffer.GetGPUVirtualAddress() }; 2], [1, 1]);
            turn_batch(list, &outputs.each_ref().map(|t| (t, Is::Written, Is::Home)));
        });
        gpu.copy_rows(&outputs[4], &buffer, FORMATS[4], size, 256, false);
        gpu.read_buffer(&buffer, 0, size[0].into())
    };
    assert_eq!(mask(0), [217, 217, 217, 217, 217, 0]);
    let fixed = mask(FIREFLY_BIAS_FIX);
    assert!((108..=110).contains(&fixed[2]), "{fixed:?}");
    assert_eq!(fixed, [217, 217, fixed[2], 0, 0, 0]);
    assert_eq!(mask(FIREFLY_BIAS_FIX | HAS_THROUGH | SKIP_HIT), [217, 217, fixed[2], 0, 153, 0]);
    assert_eq!(mask(FIREFLY_BIAS_FIX | HAS_LIGHT | HAS_THROUGH), [0, 12, 34, 78, 153, 255]);
    // Raw rays: a spark on a mirror keeps its history too. The sky, glass and the engine's own masks stay as they are.
    assert_eq!(mask(FIREFLY_BIAS_FIX | RAW_RAYS), [217, 0, 0, 0, 0, 0]);
    assert_eq!(mask(FIREFLY_BIAS_FIX | RAW_RAYS | HAS_THROUGH), [217, 0, 0, 0, 153, 0]);
    assert_eq!(mask(FIREFLY_BIAS_FIX | RAW_RAYS | HAS_LIGHT | HAS_THROUGH), [0, 12, 34, 78, 153, 255]);
    let complaints = gpu.complaints();
    assert!(complaints.is_empty(), "{complaints:?}");
}

/// Satin and matte paint keep what the engine measured, by both ways through the program; without the flag it is as before.
#[test]
fn distances_reach_as_rough_as_the_engine_traces() {
    use super::testgpu::{Gpu, committed};

    let Some(gpu) = Gpu::get() else { return };
    let device = &gpu.device;
    let size = [16, 8];
    let buffer = committed(device, D3D12_HEAP_TYPE_DEFAULT, 256 * 8, D3D12_RESOURCE_FLAG_NONE);
    let input = |size: [u32; 2], format, texel: &dyn Fn(u32) -> [u8; 4]| {
        let t = texture(device, size, format).unwrap();
        let mut rows = vec![0; 256 * size[1] as usize];
        for (i, to) in rows.chunks_exact_mut(4).enumerate().filter(|(i, _)| i % 64 < size[0] as usize) {
            to.copy_from_slice(&texel(i as u32 % 64));
        }
        gpu.write_buffer(&buffer, 0, &rows);
        gpu.copy_rows(&t, &buffer, format, size, 256, true);
        t
    };
    // How smooth each column is, so that they are 0, 0.3, 0.42, 0.47, 0.5, 0.625, 0.7 and 0.8 rough, two pixels each.
    const ROUGH: [f32; 8] = [0.0, 0.3, 0.42, 0.47, 0.5, 0.625, 0.7, 0.8];
    let smooth = |x: u32| ((1.0 - ROUGH[x as usize / 2]) * 255.0).round() as u8;
    let normals = input(size, DXGI_FORMAT_R8G8B8A8_UNORM, &|x| [smooth(x), 255, 15, 128]);
    let guides = FORMATS.map(|f| texture(device, size, f).unwrap());
    let writes = [0, 1, 2, 3, 4].map(|i| (&guides[i], FORMATS[i]));
    let mut pass = Pass::with_buffers(device, PROGRAM, WORDS as u32, READS, FORMATS.len() as u32, 2).unwrap();
    let mut hits = |flags: u32, metres: f32| -> [f32; 8] {
        // One texel for four pixels, or one for each.
        let hit_size = if flags & HALF != 0 { [8, 4] } else { size };
        let far = input(hit_size, DXGI_FORMAT_R32_FLOAT, &|_| metres.to_le_bytes());
        let mut reads = [None; READS as usize];
        reads[1] = Some((&normals, DXGI_FORMAT_R8G8B8A8_UNORM));
        reads[2] = reads[1];
        reads[4] = Some((&far, DXGI_FORMAT_R32_FLOAT));
        gpu.run(|list| {
            turn_batch(list, &guides.each_ref().map(|g| (g, Is::Home, Is::Written)));
            pass.run_with(device, &Batch::new(list), &words(size, None, flags | HAS_DISTANCE | ROUGH_IN_NORMAL, hit_size, [0.1, 100.0]), &reads, &writes, &[unsafe { buffer.GetGPUVirtualAddress() }; 2], [2, 1]);
            turn_batch(list, &guides.each_ref().map(|g| (g, Is::Written, Is::Home)));
        });
        gpu.copy_rows(&guides[3], &buffer, FORMATS[3], size, 256, false);
        let row = gpu.read_buffer(&buffer, 4 * 256, 32);
        let at = |i: usize| {
            let h = u16::from_le_bytes([row[4 * i], row[4 * i + 1]]);
            (1.0 + f32::from(h & 0x3ff) / 1024.0) * 2f32.powi(i32::from(h >> 10 & 31) - 15)
        };
        std::array::from_fn(at)
    };
    let near = |a: [f32; 8], b: [f32; 8]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1.0);
    for way in [0, HALF] {
        for metres in [4.0, -4.0] {
            // (The sign is no miss: the engine's own program takes the distance without it.)
            let before = hits(way, metres);
            assert!(near(before, [4.0, 4.0, 34.0, 59.0, 64.0, 64.0, 64.0, 64.0]), "{way} {before:?}");
            let now = hits(way | TRACED_REACH, metres);
            assert!(near(now, [4.0, 4.0, 4.0, 4.0, 4.0, 34.0, 52.0, 64.0]), "{way} {now:?}");
        }
        // Where nothing was traced nothing is made up.
        assert_eq!(hits(way | TRACED_REACH, 0.0), [64.0; 8]);
    }
    let complaints = gpu.complaints();
    assert!(complaints.is_empty(), "{complaints:?}");
}

#[test]
fn raw_hit_skip_preserves_sky_and_surface_texels_and_independent_roughness() {
    use super::testgpu::{Gpu, committed};

    let Some(gpu) = Gpu::get() else { return };
    let device = &gpu.device;
    let size = [2, 1]; // partial group with one sky pixel and one surface
    let buffer = committed(device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
    let fill = |t, f, data: &[u8]| {
        gpu.write_buffer(&buffer, 0, data);
        gpu.copy_rows(t, &buffer, f, size, 256, true);
    };
    let input = DXGI_FORMAT_R8G8B8A8_UNORM;
    let [normal, rough] = [(); 2].map(|_| texture(device, size, input).unwrap());
    fill(&normal, input, &[0, 0, 0, 0, 255, 255, 15, 128]);
    fill(&rough, input, &[0; 8]);
    let guides = FORMATS.map(|f| texture(device, size, f).unwrap());
    let writes = [0, 1, 2, 3, 4].map(|i| (&guides[i], FORMATS[i]));
    let mut pass = Pass::with_buffers(device, PROGRAM, WORDS as u32, READS, FORMATS.len() as u32, 2).unwrap();
    let read = |i: usize, len| {
        gpu.copy_rows(&guides[i], &buffer, FORMATS[i], size, 256, false);
        gpu.read_buffer(&buffer, 0, len)
    };
    for flags in [SKIP_HIT | HALF, SKIP_HIT | ROUGH_IN_NORMAL, ROUGH_IN_NORMAL, SKIP_HIT | UNTRACED | ROUGH_IN_NORMAL] {
        let marker = [1, 2, 3, 4];
        fill(&guides[3], FORMATS[3], &marker);
        let mut reads = [None; READS as usize];
        reads[1] = Some((&normal, input));
        reads[2] = Some((if flags & ROUGH_IN_NORMAL == 0 { &rough } else { &normal }, input));
        gpu.run(|list| {
            turn_batch(list, &guides.each_ref().map(|g| (g, Is::Home, Is::Written)));
            pass.run_with(device, &Batch::new(list), &words(size, None, flags, [1, 1], [0.1, 100.0]), &reads, &writes, &[unsafe { buffer.GetGPUVirtualAddress() }; 2], [1, 1]);
            turn_batch(list, &guides.each_ref().map(|g| (g, Is::Written, Is::Home)));
        });
        let hits = read(3, 4);
        if flags & UNTRACED != 0 {
            // Compare the fused fill against the original pass on these exact packed normals.
            let mut distance = Pass::shared(device, include_bytes!("../../shaders/raw_distance.dxil"), 18, 4, 1).unwrap();
            let mut params = [0; 18];
            params[..2].copy_from_slice(&size);
            fill(&guides[3], FORMATS[3], &marker);
            gpu.run(|list| {
                turn_batch(list, &[(&guides[3], Is::Home, Is::Written)]);
                distance.run(device, list, &params, &[Some(writes[2]), None, None, None], &writes[3..4], [1, 1]);
                turn_batch(list, &[(&guides[3], Is::Written, Is::Home)]);
            });
            assert_eq!(hits, read(3, 4));
            assert_eq!(hits, [0xff, 0x7b, 0, 0]);
        } else {
            assert_eq!(hits, if flags & SKIP_HIT != 0 { marker } else { [0, 0x54, 0, 0x54] });
        }
        let face = read(2, 16);
        assert_eq!(&face[14..16], if flags & ROUGH_IN_NORMAL == 0 { &[0, 0x3c] } else { &[0, 0] });
    }
    let complaints = gpu.complaints();
    assert!(complaints.is_empty(), "{complaints:?}");
}

#[cfg(test)]
mod pressure_tests {
    use super::*;

    const ROOM: u64 = 7 << 30;
    fn short() -> Option<[u64; 2]> {
        Some([ROOM - (512 << 20), ROOM])
    }

    fn roomy() -> Option<[u64; 2]> {
        Some([ROOM - RR_RECOVERY_HEADROOM, ROOM])
    }

    #[test]
    fn bypassing_the_budget_guard_requires_an_explicit_opt_in() {
        assert!(["1", " On ", "TRUE", "yes"].into_iter().all(forced));
        assert!(!["", "0", "off", "no", "auto"].into_iter().any(forced));
        assert!(!forced_from(None, None));
        assert!(!forced_from(Some("off"), Some("false")));
        for value in ["1", " On ", "TRUE", "yes"] {
            assert!(forced_from(Some(value), Some("0")));
            assert!(forced_from(Some("0"), Some(value)));
        }
    }

    #[test]
    fn isolated_warnings_never_disable_rr_or_accumulate() {
        let mut p = Pressure::new(true);
        for start in [0, 1_000, 12_000, 14_000] {
            assert!(!p.update(ROOM, false, true, start, short));
            assert!(!p.update(ROOM, false, true, start + GRACE_MS - 1, short));
            assert!(!p.update(ROOM, false, false, start + GRACE_MS, || panic!("no warning")));
        }
    }

    #[test]
    fn sustained_warning_requires_stable_headroom_to_resume() {
        let mut p = Pressure::new(true);
        assert!(!p.update(ROOM, false, true, 0, short));
        assert!(p.update(ROOM, false, true, GRACE_MS, short));
        assert!(p.update(ROOM, false, false, GRACE_MS + 100, short));
        assert!(p.update(ROOM, false, true, 500, short));
        assert!(p.update(ROOM, false, false, 500 + RECOVER_MS - 1, roomy));
        assert!(!p.update(ROOM, false, false, 500 + RECOVER_MS, roomy));
        assert!(!p.update(ROOM, false, true, 501 + RECOVER_MS, short));
    }

    #[test]
    fn exhausted_budget_and_generated_frames_pause_immediately() {
        for (generates, used) in [(false, ROOM), (false, ROOM + 1), (true, 0)] {
            let mut p = Pressure::new(true);
            assert!(p.update(ROOM, generates, !generates, 0, || Some([used, ROOM])));
            assert!(p.update(ROOM, generates, !generates, 500, || Some([used, ROOM])));
            assert!(p.update(ROOM, false, false, 499 + STAYS_AWAY_MS, || panic!("still in the hard hold")));
            assert!(!p.update(ROOM, false, false, 500 + STAYS_AWAY_MS, roomy));
        }
    }

    /// Drawn and shown, and the most the library took for any of D, E and F, in MiB: `dlss::tests::what_each_kind_takes_of_the_card_s_memory`.
    #[test]
    fn what_it_needs_is_no_less_than_what_was_measured() {
        for (render, output, measured) in [
            ([1280, 720], [1920, 1080], 176),
            ([1920, 1080], [1920, 1080], 339),
            ([1280, 720], [2560, 1440], 213),
            ([1707, 960], [2560, 1440], 334),
            ([2560, 1440], [2560, 1440], 597),
            ([2293, 960], [3440, 1440], 446),
            ([1920, 1080], [3840, 2160], 464),
            ([2560, 1440], [3840, 2160], 688),
            ([3840, 2160], [3840, 2160], 1314),
        ] {
            let need = need(render, output) >> 20;
            assert!((measured..=measured * 5 / 4 + 16).contains(&need), "{render:?} to {output:?}: {need}, measured {measured}");
        }
        assert_eq!(need([0; 2], [0; 2]), 0);
    }

    /// An 8 GB card with 6.4 GiB for the game and 5.8 in use, a picture of 720p shown in 1080p, and two pictures generated for each: Super Resolution had
    /// always made it, whatever model of Ray Reconstruction was chosen. Now it stays for as long as it fits.
    #[test]
    fn generated_pictures_leave_it_where_it_fits() {
        const MIB: u64 = 1 << 20;
        let room = 6554 * MIB;
        let memory = |free: u64| move || Some([room - free * MIB, room]);
        let mut old = Pressure::new(true);
        assert!(old.update(room, true, true, 0, memory(615)));
        let new = || {
            let mut p = Pressure::new(true);
            p.need = Some(need([1280, 720], [1920, 1080]));
            p
        };
        let mut p = new();
        for ms in (0..60_000).step_by(16) {
            assert!(!p.update(room, true, true, ms, memory(615 - ms / 16 % 300)), "{ms}");
        }
        // Less than what its place would take is left: not for one frame, but where it stays so.
        assert!(!p.update(room, true, true, 60_000, memory(200)));
        assert!(p.update(room, true, true, 60_000 + GRACE_MS, memory(200)));
        // Back only where all of it fits beside that.
        assert!(p.update(room, true, true, 70_000, memory(400)));
        assert!(!p.update(room, true, true, 70_001, memory(615)));
        // Nothing left at all: at once, and for long.
        assert!(p.update(room, true, true, 70_100, memory(0)));
        assert!(p.update(room, true, true, 70_099 + STAYS_AWAY_MS, memory(615)));
        assert!(!p.update(room, true, true, 70_100 + STAYS_AWAY_MS, memory(615)));
        // Memory was refused though Windows says there is plenty.
        let mut p = new();
        assert!(!p.update(room, false, true, 0, memory(2000)));
        assert!(p.update(room, false, true, GRACE_MS, memory(2000)));
        // No budget to be had: the early warning alone counts, and it does not come back blindly.
        let mut p = new();
        assert!(!p.update(room, true, true, 0, || None));
        assert!(p.update(room, true, true, GRACE_MS, || None));
        assert!(p.update(room, true, false, 60_000, || None));
    }

    /// A run at 1440p with 7400 MiB sent it away sixteen times, with never less than 397 MiB free. 2160p keeps nearly the old marks.
    #[test]
    fn a_swinging_budget_does_not_send_it_away_while_there_is_room() {
        const MIB: u64 = 1 << 20;
        let room = 7400 * MIB;
        let away = |need: Option<u64>| {
            let mut p = Pressure::new(true);
            p.need = need;
            let mut pictures = 0;
            for ms in (0..300_000u64).step_by(16) {
                let free = if ms / 5_000 % 4 == 0 { 397 } else { 1600 };
                pictures += u32::from(p.update(room, false, free < 768, ms, || Some([room - free * MIB, room])));
            }
            pictures
        };
        // (Most of the 18750.)
        assert!(away(None) > 9_375, "{}", away(None));
        assert_eq!(away(Some(need([1712, 960], [2560, 1440]))), 0);
        let large = need([2560, 1440], [3840, 2160]);
        assert_eq!(large.clamp(LEFT[0], LEFT[1]), 768 * MIB);
        assert!((large + LEFT[1]).abs_diff(RR_RECOVERY_HEADROOM) < 96 * MIB);
    }

    #[test]
    fn missing_budget_neither_starts_a_pause_nor_clears_one() {
        let mut p = Pressure::new(true);
        assert!(!p.update(0, true, true, 0, || panic!("no budget")));
        assert!(!p.update(NEEDS_CARD, true, true, 1, || panic!("large card")));
        assert!(!p.update(ROOM, false, true, 2, short));
        assert!(!p.update(0, false, false, 3, short));
        assert!(!p.update(ROOM, false, true, 500, short));
        assert!(p.update(ROOM, true, false, 501, short));
        assert!(p.update(0, false, false, 502 + STAYS_AWAY_MS, short));
        assert!(!p.update(ROOM, false, false, 503 + STAYS_AWAY_MS, short));
    }
}

#[cfg(test)]
mod retirement {
    use super::*;
    use crate::render::mapper::Mapper;
    use crate::render::submit::{Order, Submission, Word};
    use crate::render::testgpu::Gpu;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    #[test]
    fn pruning_checks_completion_only_once_per_sixty_frames() {
        let mut calls = 0;
        for frame in 1..=180 {
            assert!(!prune_due(frame, false, |_| panic!("disabled")));
            let due = prune_due(frame, true, |at| {
                calls += 1;
                assert!(at.elapsed() >= super::super::dlss::GONE);
                frame != 120
            });
            assert_eq!(due, frame == 60 || frame == 180);
        }
        assert_eq!(calls, 3);
    }

    struct Resource<'a>(&'a AtomicUsize);

    #[test]
    fn leaving_dlss_detaches_guides_even_when_roomy_but_respects_leases_and_fences() {
        assert!(!detach_guides(true, true, true, true));
        assert!(!detach_guides(true, false, false, true));
        assert!(!detach_guides(false, true, false, false));
        assert!(detach_guides(true, false, true, false));
        let mut cache = Cache::new();
        let lease = cache.install(1080, 1);
        let detach = detach_guides(false, true, false, true);
        assert!(cache.poll(true, detach, |_| panic!("still recording")).is_empty());
        assert!(cache.current.is_none());
        drop(lease);
        assert!(cache.poll(true, false, |_| false).is_empty());
        assert_eq!(cache.poll(true, false, |_| true), [Arc::new(1)]);
    }

    impl Drop for Resource<'_> {
        fn drop(&mut self) {
            self.0.fetch_add(1, Relaxed);
        }
    }

    #[test]
    fn disable_then_grace_then_all_five_are_released_after_completion() {
        let drops = AtomicUsize::new(0);
        let mut cache = Cache::new();
        drop(cache.install([3840, 2160], [(); 5].map(|_| Resource(&drops))));
        for _ in 1..WARM {
            assert!(cache.poll(true, false, |_| true).is_empty());
            assert!(cache.current.is_some());
        }
        assert!(cache.poll(true, false, |_| false).is_empty());
        assert!(cache.current.is_none());
        let cutoff = cache.left[0].0.unwrap();
        for _ in 0..2 * WARM {
            assert!(cache.poll(true, false, |when| when < cutoff).is_empty());
        }
        let done = cache.poll(true, false, |when| when == cutoff);
        assert!(cache.left.is_empty());
        assert_eq!(drops.load(Relaxed), 0, "the caller must be free to unlock first");
        drop(done);
        assert_eq!(drops.load(Relaxed), 5);
    }

    #[test]
    fn toggling_back_during_grace_reuses_the_same_generation() {
        let mut cache = Cache::new();
        let first = cache.install(1080, 1);
        for _ in 0..3 {
            for _ in 1..WARM {
                assert!(cache.poll(true, false, |_| true).is_empty());
            }
            assert!(Arc::ptr_eq(&first, &cache.acquire(|&size| size == 1080).unwrap()));
        }
        drop(first);
        assert!(cache.poll(false, true, |_| true).is_empty());
        assert_eq!(cache.poll(true, true, |_| true), [Arc::new(1)]);
    }

    #[test]
    fn resize_waits_for_the_overlapping_evaluation_and_keeps_the_new_size() {
        let mut cache = Cache::new();
        let old = cache.install(1080, 1);
        assert!(cache.acquire(|&size| size == 2160).is_none());
        drop(cache.install(2160, 2));
        assert!(cache.poll(false, false, |_| panic!("a second list can still open")).is_empty());
        let opened = Instant::now();
        drop(old);
        assert!(cache.poll(false, false, |when| when < opened).is_empty());
        assert_eq!(cache.poll(false, false, |_| true), [Arc::new(1)]);
        assert_eq!(*cache.acquire(|&size| size == 2160).unwrap(), 2);
    }

    #[test]
    fn glass_rays_opt_out_and_displacement_patching() {
        assert!(!keep_glass_rays_from(None, None));
        assert!(!keep_glass_rays_from(Some("screen,earlier"), Some("1")));
        assert!(keep_glass_rays_from(Some(" Screen , glass "), None));
        assert!(keep_glass_rays_from(None, Some("0")));
        assert!(keep_glass_rays_from(None, Some(" off ")));
        let expect = [0xc5, 0xfa, 0x10, 0x15, 0, 0, 0, 0];
        let patched = aimed_patch(&expect, 4, 0x1_4000_1000, 0x1_4000_1108).unwrap();
        assert_eq!(&patched[..4], &expect[..4]);
        assert_eq!(i32::from_le_bytes(patched[4..8].try_into().unwrap()), 0x100);
        assert!(aimed_patch(&expect, 5, 0x1_4000_1000, 0x1_4000_1108).is_none());
        assert!(aimed_patch(&expect, 4, 0x1_4000_1000, 0x2_5000_0000).is_none());
    }

    #[test]
    fn submission_protects_a_late_list_until_it_lands_or_is_discarded() {
        let Some(gpu) = Gpu::get() else { return };
        let lists = Submission::new(&gpu.device, gpu.queue.clone(), Mapper::new(&gpu.device).unwrap()).unwrap();
        let through = |when| lists.through(when);
        let submit = |which, open| {
            let word = Arc::new(Word::default());
            lists.go(which, vec![Order::Run(open)]);
            lists.signal(which, &word, 1);
            let began = Instant::now();
            while word.now() == 0 {
                assert!(began.elapsed() < Duration::from_secs(5), "queue {which} did not complete");
                lists.land();
                std::thread::yield_now();
            }
        };
        for discard in [false, true] {
            let mut cache = Cache::new();
            let size = [32, 16];
            let source = texture(&gpu.device, size, FORMATS[3]).unwrap();
            let lease = cache.install((), texture(&gpu.device, size, FORMATS[3]).unwrap());
            let graphics = lists.open(false).unwrap();
            assert!(cache.poll(true, true, through).is_empty());
            let compute = lists.open(true).unwrap();
            // SAFETY: the cache owns the distance texture, source is live for both
            // lists, and the graphics write completes before the compute read.
            unsafe {
                crate::render::rr_hit::copy(&graphics.list, &source, &lease, size);
                graphics.list.Close().unwrap();
                crate::render::rr_hit::copy(&compute.list, &lease, &source, size);
                compute.list.Close().unwrap();
            }
            drop(lease);
            assert!(cache.poll(true, false, through).is_empty());
            submit(0, graphics);
            assert!(cache.poll(true, false, through).is_empty(), "compute is still unsubmitted");
            if discard {
                lists.forgotten(vec![Order::Run(compute)]);
            } else {
                submit(1, compute);
            }
            assert_eq!(cache.poll(true, false, through).len(), 1);
        }
        let complaints = gpu.complaints();
        assert!(complaints.is_empty(), "{complaints:#?}");
    }
}
