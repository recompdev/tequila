//! NVIDIA's low latency mode, "Reflex" (`docs/PC_RENDER.md`, "Reflex").
//!
//! The driver holds the engine's thread at the start of a tick of the game until the card can take the frame that tick makes, so what the player
//! does is read as late as it can be. For that it is called there, and it is told where a frame's simulation, its lists and its present begin and end,
//! each time with the frame's number. The number is given at the tick and goes along with the frame:
//!
//! * the tick's thread turns the frame heaps once the frame is built ([`frame_built`]);
//! * the engine's thread that draws takes it from there as it begins ([`posting`]), and puts it into a queue;
//! * the thread that feeds the card takes the oldest as its frame begins ([`submit_begin`]), and the present after that carries it.
//!
//! With the mode on the tick is held by us as a rule and not by the driver ([`super::tickhold`]), whose own mode is off then: its sleep has no margin,
//! and with it on a present stands until the card is nearly done. The markers go on. The driver has the ticks where the screen's refresh holds the
//! presents and leaves no room beside the pictures ([`super::tickhold::roomy_for`]; `LARP_PC_REFLEX_VSYNC_HOLD=0`: with V-Sync and DLSS's pictures always), where more pictures are generated to a frame than the card makes by itself (but on an RTX 40 with its gate opened, unless the INT8 proxy
//! makes them: [`paced_as`]; and but for ANR's: [`shown_by_us`]), and where the hold gave up ([`own_hold`]). `LARP_SL_REFLEX_SLEEP`: `1` the driver always, `hold` always the hold, `0` nobody. The rules are those of Tequila's `crates/larp-gpu/src/reflex.rs`.
//!
//! Where NVIDIA's Streamline is set up ([`super::streamline`]) the mode, the sleeps and the markers go through it, which passes them on to the driver: its
//! frame generation goes by them. At native DLSS 2x the hold can feed the card earlier, as in Classic, and so it can in the 3x and more that an RTX 50
//! makes by itself (`LARP_PC_REFLEX_MFG_HOLD=0` leaves those to the driver). When the flip clock regularly holds frames
//! the driver paces the ticks instead (`LARP_PC_REFLEX_FG_CAP=0` restores the old hold), and for the rest of the session once held ticks have left the
//! title at half its own 30 frames a second ([`halved`]), also in 3x and 4x where they are held like 2x ([`held_like_2x`]). Where the screen holds the
//! presents and they stand again and again under our hold, the driver gets the ticks for a while ([`Stalls`]). `LARP_PC_REFLEX_FG_FIX=0` leaves the ticks of all of DLSS's pictures to the
//! driver in auto mode. Where MFG Unlocker makes the pictures with Intel's XeSS the ticks stay ours whatever their number and however the presents
//! stand ([`xemfg`]). The driver itself is asked for nothing but what Streamline has no word for
//! (the card's clocks without the mode; the mode left off behind Streamline while we hold the ticks of a game with generated pictures), and need not be
//! there.
//!
//! Where the driver has them and generates nothing, `LARP_REFLEX_CPU_SLEEP` says whether it holds them while the processor is the limit
//! ([`super::cpubound`]): `auto` (without it) not, `always`, `never` at any time.
//!
//! Ticks that are not ours are held for the limit of the frame rate before all that, and before the input is read ([`super::pace::before_input`]). One it
//! held does not sleep for the driver too ([`held_once`]).
//!
//! A frame no tick built (the loading screen) gets a number of its own. The driver is not loaded before the mode is on, and on a card that is not
//! NVIDIA's nothing happens but one line in the log. From Darner's `reflex.rs` (GPL-3.0-or-later).
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use larp_game::hooks::Hooks;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4};
use windows::core::Interface;

use super::cpubound;
use super::driver_profile::{Driver, NVIDIA};

const SET_SLEEP_MODE: u32 = 0xac1c_a9e0;
const SLEEP: u32 = 0x852c_d1d2;
const SET_LATENCY_MARKER: u32 = 0xd998_4c05;
const GET_LATENCY: u32 = 0x1a58_7f9c;

/// `NV_SET_SLEEP_MODE_PARAMS_V1`.
#[repr(C)]
struct SleepMode {
    version: u32,
    low_latency: u8,
    boost: u8,
    /// The shortest frame it allows; 0: no limit.
    least_us: u32,
    markers: u8,
    least_queue_time: u8,
    rest: [u8; 30],
}

/// `NV_LATENCY_MARKER_PARAMS_V1`.
#[repr(C)]
struct Marker {
    version: u32,
    frame: u64,
    kind: u32,
    rest: [u64; 8],
}

const _: () = assert!(size_of::<SleepMode>() == 44 && size_of::<Marker>() == 88);

const fn version<T>() -> u32 {
    size_of::<T>() as u32 | 1 << 16
}

/// `NV_LATENCY_MARKER_TYPE`.
#[derive(Clone, Copy)]
#[repr(u32)]
enum Kind {
    SimulationStart = 0,
    SimulationEnd = 1,
    SubmitStart = 2,
    SubmitEnd = 3,
    PresentStart = 4,
    PresentEnd = 5,
}

struct Api {
    /// (It lives as long as the process.)
    device: usize,
    set_sleep_mode: unsafe extern "C" fn(*mut c_void, *mut SleepMode) -> i32,
    sleep: unsafe extern "C" fn(*mut c_void) -> i32,
    marker: unsafe extern "C" fn(*mut c_void, *mut Marker) -> i32,
    /// (Older drivers have none.)
    reports: Option<cpubound::Ask>,
}

const OFF: u8 = 0;
const ON: u8 = 1;
const BOOST: u8 = 2;
/// Beside the mode in [`GIVEN`]: we hold the ticks, and the clocks are kept up.
const OWN: u8 = 4;
const LIFTED: u8 = 8;
/// The driver would hold them, but the processor is the limit.
const PAUSED: u8 = 16;
/// It goes through Streamline, and that makes pictures between the engine's.
const STREAMLINE: u8 = 32;
const GENERATES: u8 = 64;
/// The driver has not been told anything yet.
const NOTHING: u8 = u8::MAX;

/// Looked for when the mode is first to be on.
static API: OnceLock<Result<Api, String>> = OnceLock::new();
static WANTED: AtomicU8 = AtomicU8::new(ON);
static GIVEN: AtomicU8 = AtomicU8::new(NOTHING);
/// The shortest frame it was last told, in microseconds.
static LEAST: AtomicU32 = AtomicU32::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static LIFT: AtomicBool = AtomicBool::new(false);

/// The card is to stay at its highest clocks whatever it has to do, or no longer ([`super::cardawake`]). The driver hears of it at the engine's next
/// tick or frame.
pub(super) fn lift(awake: bool) {
    LIFT.store(awake, Relaxed);
}

/// Who holds the ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holder {
    Auto,
    Driver,
    Nobody,
    Hold,
}

fn holder() -> Holder {
    static HOLDER: OnceLock<Holder> = OnceLock::new();
    *HOLDER.get_or_init(|| held_by(&std::env::var("LARP_SL_REFLEX_SLEEP").unwrap_or_default()))
}

fn held_by(value: &str) -> Holder {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "always" => Holder::Driver,
        "0" | "off" | "false" => Holder::Nobody,
        "hold" => Holder::Hold,
        _ => Holder::Auto,
    }
}

/// Streamline must keep Reflex on for DLSS-G. If the driver won't separately turn its own hold off, leave the ticks to it for this session.
static FG_REFUSED: AtomicBool = AtomicBool::new(false);

/// Held ticks left DLSS at half the title's frame rate ([`super::tickhold`]): the driver paces it for the rest of the session.
static HALVED: AtomicBool = AtomicBool::new(false);

pub(super) fn halved() {
    let dlss = super::generate::asked().1 == super::generate::Generator::Dlss && super::streamline::active();
    if dlss && holder() == Holder::Auto && !xemfg() && !HALVED.swap(true, Relaxed) {
        tracing::warn!("Reflex: held ticks left DLSS frame generation at half the title's frame rate, leaving its pacing to the driver");
    }
}

/// A present that stood this long, in microseconds, is a stall. (A frame at the title's own 30 a second takes 33 ms.)
const STALL_US: u64 = 40_000;
/// So many of them within [`WITHIN`] give the driver the ticks.
const STALLS: usize = 3;
const WITHIN: Duration = Duration::from_secs(1);
/// How long the driver has them the first time; each time after that twice as long, up to [`LONGEST`].
const FIRST: Duration = Duration::from_secs(30);
const LONGEST: Duration = Duration::from_secs(480);
/// After they are back, stalls of the change itself do not count.
const SETTLES: Duration = Duration::from_secs(2);
/// Held this long without another handback, the next is as short as the first.
const FORGOTTEN: Duration = Duration::from_secs(600);

/// Presents that stand under our hold with DLSS's pictures, on a screen that holds them: runs of 50 ms and more that leave the rate far above half,
/// which [`halved`] does not see. They give the driver the ticks for a while, not for the session, as its sleep costs frames.
struct Stalls {
    recent: VecDeque<Instant>,
    /// Until when the driver has the ticks, or had them last.
    over: Option<Instant>,
    handed: bool,
    /// Handbacks without a long rest between them.
    times: u32,
}

impl Stalls {
    const fn new() -> Stalls {
        Stalls { recent: VecDeque::new(), over: None, handed: false, times: 0 }
    }

    /// A present took `took` microseconds; `counts`: one that stalls now speaks against our hold ([`speaks`]). For how long the driver is to have the
    /// ticks from here on, where this one decides that.
    fn present(&mut self, now: Instant, took: u64, counts: bool) -> Option<Duration> {
        if !counts || took < STALL_US || self.over.is_some_and(|over| now < over + SETTLES) {
            return None;
        }
        self.recent.retain(|&at| now.saturating_duration_since(at) <= WITHIN);
        self.recent.push_back(now);
        if self.recent.len() < STALLS {
            return None;
        }
        self.recent.clear();
        if self.over.is_some_and(|over| now.saturating_duration_since(over) >= FORGOTTEN) {
            self.times = 0;
        }
        let long = (FIRST * (1 << self.times.min(4))).min(LONGEST);
        self.times = self.times.saturating_add(1);
        self.over = Some(now + long);
        self.handed = true;
        Some(long)
    }

    /// Whether the driver has the ticks for stalls, and whether that just ended.
    fn handed(&mut self, now: Instant) -> (bool, bool) {
        let ended = self.handed && self.over.is_none_or(|over| now >= over);
        self.handed &= !ended;
        (self.handed, ended)
    }
}

static STALLED: Mutex<Stalls> = Mutex::new(Stalls::new());

fn stalls() -> MutexGuard<'static, Stalls> {
    STALLED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether a stall counts: we hold the ticks of a game with DLSS's pictures by our own choice (`LARP_SL_REFLEX_SLEEP` not set), the screen holds the
/// presents, and they are not XeMFG's ([`xemfg`]: the driver would do far worse there).
fn speaks(given: u8, policy: Holder, xemfg: bool, refresh: bool) -> bool {
    given != NOTHING && given & (OWN | GENERATES) == OWN | GENERATES && policy == Holder::Auto && !xemfg && refresh
}

fn presented(took: u64) {
    if took < STALL_US || !speaks(GIVEN.load(Relaxed), holder(), xemfg(), super::refresh::holds()) {
        return;
    }
    let long = stalls().present(Instant::now(), took, true);
    if let Some(long) = long {
        tracing::warn!(
            "Reflex: {STALLS} presents within a second stood {} ms or more on a screen that holds them, leaving the ticks to the driver for {} s",
            STALL_US / 1000,
            long.as_secs()
        );
    }
}

/// Whether ticks with `each` pictures to a frame are held as in 2x, so that they too can be left at half the title's rate ([`halved`]).
pub(super) fn held_like_2x(each: u32) -> bool {
    like_2x(each, super::dlss::on_ada(), super::unlock::proxy(), mfg_hold() && by_the_card(each))
}

const fn like_2x(each: u32, ada: bool, proxy: bool, own: bool) -> bool {
    paced_as(each, ada, proxy, own) == 1
}

/// The ticks are held as in 2x where an RTX 50 makes more pictures by itself too. An RTX 5090 had 34.2 fps in 3x and 32.5 in 4x with the driver's sleep,
/// at 73 % of its work, and 45.6 and 43.4 at 97 % with the hold (issue 479, one run each). `LARP_PC_REFLEX_MFG_HOLD=0`: the driver's sleep.
fn mfg_hold() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_REFLEX_MFG_HOLD"))
}

/// `each` pictures to a frame are more than one and the card's own work.
fn by_the_card(each: u32) -> bool {
    let itself = super::generate::by_itself();
    // (Streamline may learn of more after its first present, as for `generate::unlocked`.)
    own_mfg(each, itself, super::streamline::most(itself), super::unlock::proxy())
}

const fn own_mfg(each: u32, itself: u32, most: u32, proxy: bool) -> bool {
    each > 1 && itself > 1 && each <= most && !proxy
}

fn fg_fix() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_PC_REFLEX_FG_FIX").ok().as_deref().and_then(shared_by) != Some(false))
}

fn cap_holds() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_REFLEX_FG_CAP") && !super::tickhold::by_clock()) && super::pace::capped()
}

/// With a binding flip cap, an idle GPU can coexist with several queued ticks where the hold does not go by the cap's clock ([`super::tickhold::by_clock`]).
/// Keep slReflexSleep before input instead of disabling low latency behind Streamline.
fn driver_paces(each: u32, fix: bool, refused: bool, capped: bool, unlocked: impl FnOnce() -> bool) -> bool {
    each != 1 || !fix || refused || capped || unlocked()
}

/// DLSS's pictures go through Streamline and are made by MFG Unlocker with Intel's XeSS. The driver's sleep then holds all that is shown to 60 a
/// second: an RTX 4080 SUPER with three pictures to a frame had 34 to 40 fps with our hold and 19.7 with the driver's, 33 ms of sleep before each tick,
/// the card without work for 27 of 51 ms. Presents also stand there as soon as the pictures reach the frame limit (40 fps, 120 shown), which must not
/// make the hold give up. `LARP_PC_REFLEX_FG_FIX=0` leaves the ticks to the driver all the same, as does `1` for `LARP_SL_REFLEX_SLEEP`.
pub(super) fn xemfg() -> bool {
    fg_fix() && !FG_REFUSED.load(Relaxed) && super::generate::by_xemfg() && super::streamline::active()
}

/// What [`own_hold`] and [`driver_paces`] go by with [`xemfg`]: more pictures to a frame count as one, the hold neither lends the ticks nor rests, and a
/// flip cap (`capped`) does not take them.
fn kept(xemfg: bool, each: u32, useful: bool, given_up: bool, blind: bool, capped: bool) -> (u32, bool, bool, bool) {
    if xemfg { (each.min(1), true, blind, false) } else { (each, useful, given_up, capped) }
}

/// How the ticks are held with `each` pictures to a frame. An RTX 40 (`ada`) with its gate opened is held in 3x and 4x like in its own 2x (from
/// Tequila's `crates/larp-gpu/src/reflex.rs`), and so is an RTX 50 in those it makes by itself (`own`: [`own_mfg`], unless [`mfg_hold`] says no).
/// What the INT8 proxy makes stays the driver's to pace.
const fn paced_as(each: u32, ada: bool, proxy: bool, own: bool) -> u32 {
    if own || ada && each > 1 && !proxy { 1 } else { each }
}

/// With V-Sync on and DLSS's pictures the ticks are ours too while the screen takes more pictures than come, as in Tequila's classic version
/// (`own_hold_now`). `LARP_PC_REFLEX_VSYNC_HOLD=0`: they are always the driver's then.
pub(super) fn vsync_hold() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_REFLEX_VSYNC_HOLD"))
}

/// Whether the refresh holds DLSS's pictures. `vsync`: it is waited for; `hold`: [`vsync_hold`]; `roomy`: it leaves room beside all of them.
const fn refresh_binds(vsync: bool, hold: bool, roomy: bool) -> bool {
    vsync && !(hold && roomy)
}

/// The same for the others. ANR's pictures are shown by us at any number ([`super::generate::Pace`]), and the driver's sleep knows nothing of them: at 6x it
/// held no tick at all (0.0 ms), each frame waited behind another one, its pictures were there more than a frame late, and about half were left out. So they
/// are held as in 2x.
const fn shown_by_us(anr: bool, each: u32) -> u32 {
    if anr && each > 1 { 1 } else { each }
}

/// Whether we hold the ticks. `each`: pictures generated to a frame; `useful`: what the hold says of itself with those; `refresh`: the screen holds the
/// presents; `paced`: Streamline needs the driver's sleep.
fn own_hold(holder: Holder, each: u32, useful: bool, refresh: bool, given_up: bool, paced: bool) -> bool {
    let wanted = match holder {
        Holder::Auto => each == 0 || each == 1 && useful && !paced,
        Holder::Hold => true,
        Holder::Driver | Holder::Nobody => false,
    };
    wanted && !refresh && !given_up
}

/// `LARP_REFLEX_CPU_SLEEP`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sleeps {
    Auto,
    Always,
    Never,
}

fn sleeps() -> Sleeps {
    static SLEEPS: OnceLock<Sleeps> = OnceLock::new();
    *SLEEPS.get_or_init(|| {
        let value = std::env::var("LARP_REFLEX_CPU_SLEEP").unwrap_or_default();
        slept_by(&value).unwrap_or_else(|| {
            tracing::warn!("Reflex: LARP_REFLEX_CPU_SLEEP={value} is none of auto, always and never; auto it is");
            Sleeps::Auto
        })
    })
}

fn slept_by(value: &str) -> Option<Sleeps> {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => Some(Sleeps::Auto),
        "always" => Some(Sleeps::Always),
        "never" => Some(Sleeps::Never),
        _ => None,
    }
}

/// Whether the driver's sleep is left out although it has the ticks. (With pictures generated it paces them.)
fn pauses(sleeps: Sleeps, limited: bool, each: u32) -> bool {
    each == 0
        && match sleeps {
            Sleeps::Auto => limited,
            Sleeps::Always => false,
            Sleeps::Never => true,
        }
}

/// The processor is the limit, says [`cpubound`].
static LIMITED: AtomicBool = AtomicBool::new(false);

// Tequila's larp-gpu/src/reflex.rs::effective: DLSS generation needs Reflex,
// but the player's Off must still count when generation stops.
fn effective(wanted: u8, intel: bool, dlss: bool) -> u8 {
    if intel { OFF } else if dlss && wanted == OFF { ON } else { wanted }
}

/// `LARP_SL_REFLEX_LIMIT`: what the driver is to hold the frames to, whatever is generated between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Limit {
    None,
    /// The engine's frames, or all the pictures that are shown.
    Frames,
    Pictures,
    Fixed(u32),
}

fn limit_by(value: &str) -> Limit {
    match value.trim() {
        "" | "0" | "off" => Limit::None,
        "base" => Limit::Frames,
        "output" => Limit::Pictures,
        other => other.parse().ok().filter(|us| (1_000..=200_000).contains(us)).map_or_else(
            || {
                tracing::warn!("Reflex: LARP_SL_REFLEX_LIMIT={value} is none of base, output and 1000 to 200000 microseconds; the driver limits nothing");
                Limit::None
            },
            Limit::Fixed,
        ),
    }
}

/// The shortest frame the driver's sleep lets through, in microseconds, 0 for any. By itself the limit is [`super::pace`]'s alone: two clocks for one
/// rate beat against each other. `LARP_REFLEX_FRAME_LIMIT=1` gives it to the driver too, but not with pictures generated, which it would count; 0 takes
/// [`Limit`] away as well. From Tequila's `crates/larp-gpu/src/reflex.rs` (GPL-3.0-or-later).
fn least(on: bool, each: u32, dlss: bool) -> u32 {
    static ASKED: OnceLock<(Option<bool>, Limit)> = OnceLock::new();
    let asked = *ASKED.get_or_init(|| {
        let of = |name| std::env::var(name).unwrap_or_default();
        (shared_by(&of("LARP_REFLEX_FRAME_LIMIT")), limit_by(&of("LARP_SL_REFLEX_LIMIT")))
    });
    if on { least_of(asked, super::vblanks::frame_us(), each, dlss) } else { 0 }
}

fn shared_by(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

fn least_of((shared, limit): (Option<bool>, Limit), frame: u32, each: u32, dlss: bool) -> u32 {
    let limit = if shared == Some(false) || frame == 0 { Limit::None } else { limit };
    match limit {
        Limit::Frames => frame,
        Limit::Pictures => frame.div_ceil(if dlss { each + 1 } else { 1 }),
        Limit::Fixed(us) => us,
        Limit::None if shared == Some(true) && each == 0 => frame,
        Limit::None => 0,
    }
}

/// What the driver should have been told: the mode, and the shortest frame.
fn meant() -> (u8, u32) {
    // (Intel's generated pictures come with a latency library of their own. `LARP_REFLEX_WITH_XEFG=1`: both.)
    static BOTH: OnceLock<bool> = OnceLock::new();
    let intel = super::generate::by_intel() && !*BOTH.get_or_init(|| std::env::var("LARP_REFLEX_WITH_XEFG").is_ok_and(|v| v.trim() == "1"));
    let asked = super::generate::asked();
    let each = super::generate::wanted_by(asked).unwrap_or(0);
    let dlss = each > 0 && asked.1 == super::generate::Generator::Dlss;
    let mode = effective(WANTED.load(Relaxed), intel, dlss);
    let least = least(mode != OFF, each, dlss);
    let streamline = super::streamline::active();
    let policy = holder();
    let xemfg = dlss && xemfg();
    let anr = asked.1 == super::generate::Generator::Anr;
    let alike = if streamline && dlss { paced_as(each, super::dlss::on_ada(), super::unlock::proxy(), mfg_hold() && by_the_card(each)) } else { shown_by_us(anr, each) };
    let (useful, given_up, blind) = (super::tickhold::useful(), super::tickhold::given_up(), super::tickhold::blind());
    let (counted, useful, given_up, capped) = kept(xemfg, alike, useful, given_up, blind, cap_holds());
    let left = FG_REFUSED.load(Relaxed) || HALVED.load(Relaxed);
    let paced = streamline && dlss && driver_paces(counted, fg_fix(), left, capped, || !xemfg && alike == each && super::generate::unlocked());
    // Streamline does not report refresh headroom for generated pictures: it is told from how fast the frames come, and never from those with fewer pictures.
    let refresh = if each == 0 {
        super::refresh::holds()
    } else {
        // (A `pace` does not count by itself: with 2x generation the hold of our own is as good as without one, and the driver's sleep leaves the card
        // without work. It counts for a while once presents have stalled: [`Stalls`].)
        let (stalled, ended) = stalls().handed(Instant::now());
        if ended {
            tracing::info!("Reflex: the time the driver had the ticks for stalled presents is over");
        }
        policy == Holder::Auto && streamline && dlss && !paced
            && (refresh_binds(super::refresh::interval() != 0, vsync_hold(), super::tickhold::roomy_for(each)) || stalled && !xemfg)
    };
    let who = if mode == OFF {
        0
    } else if least == 0 && own_hold(policy, counted, useful, refresh, given_up, paced) {
        OWN
    } else if pauses(sleeps(), LIMITED.load(Relaxed), each) {
        PAUSED
    } else {
        0
    };
    let through = match (streamline, dlss) {
        (false, _) => 0,
        (true, false) => STREAMLINE,
        (true, true) => STREAMLINE | GENERATES,
    };
    (mode | who | through | if LIFT.load(Relaxed) { LIFTED } else { 0 }, least)
}

/// What the setting says: 0 off, 1 on, 2 on with the card at its highest clock; none: on. Any thread, any time: the engine's next thread that comes by
/// tells the driver.
pub(crate) fn set(value: Option<f64>) {
    WANTED.store(mode(value), Relaxed);
}

/// The mode the driver is in, by the same numbers.
pub(super) fn now() -> u8 {
    if ACTIVE.load(Relaxed) { GIVEN.load(Relaxed) & (ON | BOOST) } else { OFF }
}

fn mode(value: Option<f64>) -> u8 {
    match value {
        None => ON,
        Some(v) if v >= 1.5 => BOOST,
        Some(v) if v >= 0.5 => ON,
        Some(_) => OFF,
    }
}

/// Who hears of the ticks and the frames.
#[derive(Clone, Copy)]
enum To {
    Driver(&'static Api),
    Streamline,
}

/// The same, once what is meant was given. None: the mode is off, or not there.
fn api() -> Option<To> {
    let (wanted, least) = meant();
    if GIVEN.load(Acquire) != wanted || LEAST.load(Relaxed) != least {
        give();
    }
    told()
}

fn told() -> Option<To> {
    match ACTIVE.load(Relaxed) {
        false => None,
        true if GIVEN.load(Relaxed) & STREAMLINE != 0 => Some(To::Streamline),
        true => API.get()?.as_ref().ok().map(To::Driver),
    }
}

/// The driver's mode as it is from here on.
fn tell(api: &Api, low_latency: bool, boost: bool, least_us: u32) -> Result<(), i32> {
    let mut mode = SleepMode { version: version::<SleepMode>(), low_latency: low_latency.into(), boost: boost.into(), least_us, markers: 1, least_queue_time: 0, rest: [0; 30] };
    // SAFETY: the renderer's device, and a structure of the version it names.
    let answer = unsafe { (api.set_sleep_mode)(api.device as *mut c_void, &mut mode) };
    if answer == 0 { Ok(()) } else { Err(answer) }
}

/// What Streamline is told where the driver is to be in `wanted`: the mode (as [`super::streamline::reflex_mode_with_limit`] has them), and whether the
/// driver has to hear the rest behind it, its low latency mode being off then.
fn through_streamline(wanted: u8) -> (u32, bool) {
    let has = |bit| wanted & bit != 0;
    let (held, clocks) = (has(OWN | PAUSED), has(BOOST | LIFTED));
    // (Its frame generation wants the mode on, whoever holds the ticks.)
    match has(ON | BOOST) && (has(GENERATES) || !held) {
        true => (1 + u32::from(clocks), held),
        false => (0, clocks),
    }
}

#[cold]
fn give() {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    // A marker on another thread may already have applied a newer choice while we waited.
    let (mut wanted, least) = meant();
    if GIVEN.load(Relaxed) == wanted && LEAST.load(Relaxed) == least {
        return;
    }
    let on = wanted & (ON | BOOST) != OFF;
    let (lifted, paused) = (wanted & LIFTED != 0, wanted & PAUSED != 0);
    let boost = wanted & BOOST != 0;
    let taken = if wanted & STREAMLINE != 0 {
        let (mode, behind) = through_streamline(wanted);
        let taken = super::streamline::reflex_mode_with_limit(mode, least, wanted & GENERATES != 0);
        if taken && behind {
            let changed = match API.get_or_init(load) {
                Ok(api) => tell(api, false, boost || lifted, 0).inspect_err(|answer| tracing::warn!("Reflex: the driver refuses what it hears behind Streamline: {answer}")).is_ok(),
                Err(_) => false,
            };
            if !changed && wanted & GENERATES != 0 && holder() == Holder::Auto {
                tracing::warn!("Reflex: cannot turn off the driver's hold behind Streamline, leaving the pacing of generated pictures to the driver");
                FG_REFUSED.store(true, Relaxed);
                wanted &= !OWN;
            }
        }
        if !taken {
            // (The next who comes by tells the driver.)
            super::streamline::leave("it does not take Reflex's mode");
        }
        taken
    } else {
        // (The clocks do not ask for the low latency mode.)
        match if on || lifted { Some(API.get_or_init(load)) } else { API.get() } {
            None => false,
            Some(Err(why)) => {
                if on {
                    tracing::info!("Reflex: not there: {why}");
                }
                false
            }
            Some(Ok(api)) => tell(api, on && wanted & OWN == 0 && !paused, boost || lifted, least).inspect_err(|answer| tracing::warn!("Reflex: the driver refuses the low latency mode: {answer}")).is_ok(),
        }
    };
    if taken {
        let holds = match (on, wanted & OWN != 0, paused) {
            (false, ..) => "",
            (_, true, _) => "; we hold the ticks",
            (.., true) => "; nobody holds the ticks, the processor is the limit (LARP_REFLEX_CPU_SLEEP)",
            _ if holder() == Holder::Nobody => "; nobody holds the ticks (LARP_SL_REFLEX_SLEEP)",
            _ => "; the driver holds the ticks",
        };
        let through = match wanted & (STREAMLINE | GENERATES) {
            0 => "",
            STREAMLINE => ", through Streamline",
            _ => ", through Streamline, for the pictures it makes",
        };
        let clocks = if lifted { "; the card's clocks are kept up while next to nothing is drawn" } else { "" };
        let limit = if least == 0 { String::new() } else { format!(", no frame shorter than {least} microseconds") };
        tracing::info!("Reflex: low latency mode {}{through}{holds}{limit}{clocks}", if boost { "on, with boost" } else if on { "on" } else { "off" });
    }
    let active = on && taken;
    if GIVEN.load(Relaxed) & !PAUSED != wanted & !PAUSED {
        // What was reported in another mode does not count in this one.
        SINCE.store(LAST.load(Relaxed), Relaxed);
        EPOCH.fetch_add(1, Release);
        LIMITED.store(false, Relaxed);
    }
    if !active {
        // (Numbers of before are not to come up when it is on again.)
        BUILT.store(0, Relaxed);
        FRAME.store(0, Relaxed);
        *submitting() = Submitting::new();
    }
    ACTIVE.store(active, Relaxed);
    LEAST.store(least, Relaxed);
    GIVEN.store(wanted, Release);
}

fn load() -> Result<Api, String> {
    let device = &super::card::get().ok_or("there is no device")?.device;
    // SAFETY: plain queries about the card the device is of.
    let vendor = unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).map_err(|e| format!("which card it is: {e}"))?;
        let card: IDXGIAdapter1 = factory.EnumAdapterByLuid(device.GetAdapterLuid()).map_err(|e| format!("which card it is: {e}"))?;
        card.GetDesc1().map_err(|e| format!("which card it is: {e}"))?.VendorId
    };
    if vendor != NVIDIA {
        return Err("the card is not NVIDIA's".into());
    }
    let driver = Driver::load().map_err(|why| why.0)?;
    // SAFETY: the driver's functions of these numbers, with their signatures from `nvapi.h`.
    unsafe {
        Ok(Api {
            device: device.as_raw() as usize,
            set_sleep_mode: driver.get(SET_SLEEP_MODE).map_err(|why| why.0)?,
            sleep: driver.get(SLEEP).map_err(|why| why.0)?,
            marker: driver.get(SET_LATENCY_MARKER).map_err(|why| why.0)?,
            reports: driver.get(GET_LATENCY).ok(),
        })
    }
}

// ---- The frames' numbers ------------------------------------------------------------------------------------------------------------------

/// The last number given; the first is 1.
static LAST: AtomicU64 = AtomicU64::new(0);

fn number() -> u64 {
    LAST.fetch_add(1, Relaxed) + 1
}

/// The tick that runs, the last one that turned the heaps, and the frame that is built and that nobody draws yet (0: none).
static TICK: AtomicU64 = AtomicU64::new(0);
static TURNED: AtomicU64 = AtomicU64::new(0);
static BUILT: AtomicU64 = AtomicU64::new(0);
/// The frame whose simulation the driver was told is over.
static ENDED: AtomicU64 = AtomicU64::new(0);
/// See [`frame`].
static FRAME: AtomicU64 = AtomicU64::new(0);

/// The number of the frame the card is being fed with now, which is the one in the markers of its present; it stays until the next frame begins.
/// 0: the mode is off, or not there.
#[allow(dead_code)]
pub(crate) fn frame() -> u64 {
    if ACTIVE.load(Relaxed) { FRAME.load(Relaxed) } else { 0 }
}

/// So many frames wait at the most; more are of items that never came.
const POSTED: usize = 4;

/// Numbers, and whether a tick gave them.
struct Submitting {
    posted: VecDeque<(u64, bool)>,
    current: Option<(u64, bool)>,
}

impl Submitting {
    const fn new() -> Submitting {
        Submitting { posted: VecDeque::new(), current: None }
    }

    /// The frame with number `built` is drawn from here on (0: nobody built it).
    fn post(&mut self, built: u64) {
        self.posted.push_back(if built != 0 { (built, true) } else { (number(), false) });
        while self.posted.len() > POSTED {
            self.posted.pop_front();
        }
    }

    fn begin(&mut self) -> u64 {
        let next = self.posted.pop_front().unwrap_or_else(|| (number(), false));
        self.current = Some(next);
        next.0
    }

    fn present(&mut self) -> (u64, bool) {
        self.current.take().unwrap_or_else(|| (number(), false))
    }
}

static SUBMITTING: Mutex<Submitting> = Mutex::new(Submitting::new());

fn submitting() -> MutexGuard<'static, Submitting> {
    SUBMITTING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Since the last line: sleeps, their microseconds, the longest; presents with a tick's number, and with one of their own; calls refused.
static COUNTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

fn mark(to: To, frame: u64, kind: Kind) {
    let taken = match to {
        To::Driver(api) => {
            let mut marker = Marker { version: version::<Marker>(), frame, kind: kind as u32, rest: [0; 8] };
            // SAFETY: the renderer's device, and a structure of the version it names.
            unsafe { (api.marker)(api.device as *mut c_void, &mut marker) == 0 }
        }
        // (Its markers have the driver's numbers.)
        To::Streamline => super::streamline::marker(kind as u32, frame),
    };
    COUNTS[5].fetch_add((!taken).into(), Relaxed);
}

fn driver_sleeps(given: u8, policy: Holder) -> bool {
    given & (OWN | PAUSED) == 0 && policy != Holder::Nobody
}

/// Whether the limit's clock held this tick (`capped`) and the driver is not asked to hold it once more: the card was ready before the limit was. Where
/// pictures are generated, or somebody named the driver's sleep, it stays.
fn held_once(capped: bool, each: u32, policy: Holder, sleeps: Sleeps) -> bool {
    capped && each == 0 && policy == Holder::Auto && sleeps == Sleeps::Auto
}

/// Whether somebody else has the ticks for the limit too, so that its clock does not hold them before the input: our hold goes by it itself, the driver
/// was given a limit (`least`), or Intel's latency library sleeps.
const fn limited_elsewhere(given: u8, active: bool, least: u32, intel: bool) -> bool {
    active && (given & OWN != 0 || least != 0) || intel
}

fn tick_begins() {
    let active = api().is_some();
    let capped = super::pace::before_input(limited_elsewhere(GIVEN.load(Relaxed), active, LEAST.load(Relaxed), super::generate::by_intel()));
    // (After the wait: the mode may be another one.)
    let Some(to) = told() else { return };
    let given = GIVEN.load(Relaxed);
    let own = given & OWN != 0;
    // (Before the sleep: Streamline's is that of the frame the tick makes.)
    let frame = number();
    let mut slept = 0;
    if driver_sleeps(given, holder()) && !held_once(!capped.is_zero(), super::generate::wanted().unwrap_or(0), holder(), sleeps()) {
        let began = Instant::now();
        let taken = match to {
            // SAFETY: the renderer's device.
            To::Driver(api) => unsafe { (api.sleep)(api.device as *mut c_void) == 0 },
            To::Streamline => super::streamline::reflex_sleep(frame),
        };
        slept = began.elapsed().as_micros() as u64;
        COUNTS[0].fetch_add(1, Relaxed);
        COUNTS[1].fetch_add(slept, Relaxed);
        COUNTS[2].fetch_max(slept, Relaxed);
        COUNTS[5].fetch_add((!taken).into(), Relaxed);
    }
    super::tickhold::tick(frame, own, slept + capped.as_micros() as u64);
    TICK.store(frame, Relaxed);
    mark(to, frame, Kind::SimulationStart);
}

fn tick_ends() {
    let frame = TICK.swap(0, Relaxed);
    if let Some(to) = api().filter(|_| frame != 0 && ENDED.load(Relaxed) != frame) {
        mark(to, frame, Kind::SimulationEnd);
    }
}

/// `LARP_REFLEX_SIM_END=flip` (the default) or `tick`: a frame's simulation ends for the driver as it is built, not as its tick returns, which first
/// waits for the thread that draws to take the frame.
fn ends_built() -> bool {
    static BUILT: OnceLock<bool> = OnceLock::new();
    *BUILT.get_or_init(|| !std::env::var("LARP_REFLEX_SIM_END").is_ok_and(|v| v.trim().eq_ignore_ascii_case("tick")))
}

/// The frame heaps turn: the tick has built its frame. (Outside of a tick, and at its second turn, nothing.)
pub(super) fn frame_built() {
    super::input_wait::frame_built();
    let frame = TICK.load(Relaxed);
    if frame != 0 && TURNED.swap(frame, Relaxed) != frame {
        BUILT.store(frame, Relaxed);
        if let Some(to) = told() {
            if ends_built() {
                ENDED.store(frame, Relaxed);
                mark(to, frame, Kind::SimulationEnd);
            }
            super::tickhold::built(frame);
        }
    }
}

/// The thread that feeds the card begins a frame.
pub(super) fn submit_begin() {
    super::input_wait::submit_begin();
    let Some(to) = api() else { return };
    let frame = submitting().begin();
    FRAME.store(frame, Relaxed);
    mark(to, frame, Kind::SubmitStart);
}

/// Right before the window's present: the frame's number for [`present_end`] (0: the mode is off).
pub(super) fn present_begin() -> u64 {
    let frame = submitted();
    present_start(frame);
    frame
}

/// All of a frame was sent, and its present comes later, perhaps by another thread: its number for [`present_start`] (0: the mode is off).
pub(super) fn submitted() -> u64 {
    let Some(to) = api() else { return 0 };
    let (frame, ticked) = submitting().present();
    FRAME.store(frame, Relaxed);
    COUNTS[if ticked { 3 } else { 4 }].fetch_add(1, Relaxed);
    mark(to, frame, Kind::SubmitEnd);
    frame
}

/// The same where Streamline has the window: before the list is recorded that shows the frame, as that tells it of the frame, by this number.
/// [`present_start`] and [`present_end`] have to get the same one.
pub(super) fn present_prepare() -> u64 {
    submitted()
}

pub(super) fn present_start(frame: u64) {
    if let Some(to) = api().filter(|_| frame != 0) {
        mark(to, frame, Kind::PresentStart);
    }
}

/// The present took so many microseconds.
pub(super) fn present_end(frame: u64, took: u64) {
    if let Some(to) = api().filter(|_| frame != 0) {
        mark(to, frame, Kind::PresentEnd);
        presented(took);
        look(frame, took);
    }
}

// ---- Whether the processor is the limit ---------------------------------------------------------------------------------------------------

/// Counts the modes the driver was given, and the last number before the one it is in.
static EPOCH: AtomicU64 = AtomicU64::new(0);
static SINCE: AtomicU64 = AtomicU64::new(0);
static WATCH: Mutex<cpubound::Watch> = Mutex::new(cpubound::Watch::new());

/// Whether anybody has to know: the driver has the ticks, generates nothing, and may leave out its sleep.
fn looks(given: u8) -> bool {
    given != NOTHING && given & (ON | BOOST) != 0 && given & OWN == 0 && holder() != Holder::Nobody && sleeps() == Sleeps::Auto && super::generate::wanted().unwrap_or(0) == 0
}

fn look(frame: u64, took: u64) {
    /// What was slept for frames' turns up to the last one.
    static PACED: AtomicU64 = AtomicU64::new(0);
    let slept = super::pace::slept();
    let paced = slept.saturating_sub(PACED.swap(slept, Relaxed));
    if !looks(GIVEN.load(Relaxed)) {
        return;
    }
    // (The reports are the driver's, whoever gave it the markers.)
    let Some((api, ask)) = API.get_or_init(load).as_ref().ok().and_then(|api| Some((api, api.reports?))) else { return };
    let load = cpubound::Load { present: took, paced };
    let mut watch = WATCH.lock().unwrap_or_else(PoisonError::into_inner);
    let epoch = EPOCH.load(Acquire);
    let changed = watch.frame(load, [epoch, SINCE.load(Relaxed)], [frame, LAST.load(Relaxed)], |results| {
        results.version = version::<cpubound::Results>();
        // SAFETY: the renderer's device, and a structure of the version it names.
        unsafe { ask(api.device as *mut c_void, results) }
    });
    // (Where the mode changed meanwhile, what was found out is of the one before.)
    if let Some(limited) = changed.filter(|_| EPOCH.load(Acquire) == epoch) {
        LIMITED.store(limited, Relaxed);
        tracing::info!("Reflex: {}", watch.line());
    }
}

/// What was counted since the last line; none while the mode is off.
pub(super) fn line() -> Option<String> {
    let [sleeps, slept, longest, ticked, own, refused] = COUNTS.each_ref().map(|c| c.swap(0, Relaxed));
    ACTIVE.load(Relaxed).then(|| {
        let each = slept as f64 / 1000.0 / sleeps.max(1) as f64;
        format!(
            "Reflex: {sleeps} sleeps of the driver's before a tick, {each:.1} ms each, the longest {:.1} ms; {ticked} presents with a tick's number, {own} with one of their own; {refused} calls refused",
            longest as f64 / 1000.0
        )
    })
}

// ---- What the engine calls ----------------------------------------------------------------------------------------------------------------

static TICKING: AtomicUsize = AtomicUsize::new(0);
static POSTING: AtomicUsize = AtomicUsize::new(0);

/// In place of the engine's tick of the game in play, which reads the pads, moves the world and builds the frame.
extern "system" fn ticking(state: usize) -> usize {
    // SAFETY: what the detour left there: the engine's function, with this signature.
    let original: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(TICKING.load(Acquire)) };
    tick_begins();
    super::antilag::input();
    super::input_wait::input();
    let done = original(state);
    super::input_wait::tick_over();
    tick_ends();
    done
}

/// In place of the engine's function by which the thread that draws begins a frame. `token`: 0 for a new one; one that is shown again has its own, and no
/// beginning on the thread that feeds the card. (The upscaler asks for its resets here: a function's place can be taken once.)
extern "system" fn posting(token: u64) -> u64 {
    // SAFETY: as above.
    let original: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(POSTING.load(Acquire)) };
    super::upscaler::frame_begins();
    let built = BUILT.swap(0, Relaxed);
    if token == 0 {
        super::input_wait::drawn();
    }
    if token == 0 && ACTIVE.load(Relaxed) {
        submitting().post(built);
        if built != 0 {
            super::tickhold::taken(built);
        }
    }
    original(token)
}

/// Without the first there is no sleep, without the second frames have numbers of their own: the game runs either way.
///
/// # Safety
/// `base` is where the program of `hooks` is mapped; nothing of it runs yet.
pub unsafe fn install(base: usize, hooks: &'static Hooks) {
    for (f, ours, original, what) in [
        (&hooks.ingame_tick, ticking as *const () as usize, &TICKING, "the tick of the game"),
        (&hooks.post_frame_token, posting as *const () as usize, &POSTING, "the beginning of a frame that is drawn"),
    ] {
        let Some(f) = f else {
            tracing::warn!("Reflex: {what} is not in the table for this build");
            continue;
        };
        // SAFETY: by contract; the bytes are compared.
        if let Err(e) = unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, ours, original) } {
            tracing::warn!("Reflex: {what} at +{:#x}: {e}", f.rva);
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// For whoever tries the window: a tick that builds a frame, up to where the card is fed with it.
    pub(crate) fn a_frame() {
        tick_begins();
        frame_built();
        tick_ends();
        submitting().post(BUILT.swap(0, Relaxed));
        submit_begin();
    }

    #[test]
    fn dlss_generation_promotes_only_off_and_only_while_needed() {
        for wanted in [OFF, ON, BOOST] {
            assert_eq!(effective(wanted, false, true), if wanted == OFF { ON } else { wanted });
            assert_eq!(effective(wanted, false, false), wanted);
            assert_eq!(effective(wanted, true, true), OFF);
        }
    }

    #[test]
    fn the_setting_has_three_values_and_is_on_by_itself() {
        assert_eq!([None, Some(0.0), Some(1.0), Some(2.0)].map(mode), [ON, OFF, ON, BOOST]);
    }

    #[test]
    fn the_ticks_are_ours_but_where_something_else_holds_the_presents() {
        let auto = |each, useful, refresh, given_up| own_hold(Holder::Auto, each, useful, refresh, given_up, false);
        assert!(auto(0, false, false, false) && auto(1, true, false, false));
        // Lent to the driver for a moment; more pictures to a frame; a screen's refresh; it gave up.
        assert!(!auto(1, false, false, false) && !auto(3, true, false, false) && !auto(0, true, true, false) && !auto(0, true, false, true));
        assert_eq!(["", "1", "0", "hold", "what"].map(held_by), [Holder::Auto, Holder::Driver, Holder::Nobody, Holder::Hold, Holder::Auto]);
        assert!(own_hold(Holder::Hold, 3, false, false, false, false) && !own_hold(Holder::Driver, 0, true, false, false, false));
    }

    #[test]
    fn native_streamline_2x_can_use_the_hold_without_a_second_sleep() {
        for mode in [ON, BOOST] {
            for each in 1..=3 {
                for fix in [false, true] {
                    let paced = driver_paces(each, fix, false, false, || false);
                    let own = own_hold(Holder::Auto, each, true, false, false, paced);
                    assert_eq!(own, fix && each == 1);
                    let given = mode | STREAMLINE | GENERATES | if own { OWN } else { 0 };
                    assert_eq!(through_streamline(given), (u32::from(mode), own));
                    assert_eq!(driver_sleeps(given, Holder::Auto), !own);
                }
            }
        }
        assert!(driver_paces(1, true, false, false, || true), "proxy");
        assert!(driver_paces(1, true, true, false, || false), "driver refused the hold");
        assert!(!own_hold(Holder::Auto, 1, true, true, false, false), "refresh holds the pictures");
        assert!(!own_hold(Holder::Auto, 1, true, false, true, false), "the hold gave up");
        assert!(!driver_sleeps(BOOST | STREAMLINE | GENERATES, Holder::Nobody));
        assert!(!driver_sleeps(BOOST | PAUSED, Holder::Driver));
    }

    #[test]
    fn with_vsync_dlss_ticks_are_ours_while_the_screen_has_room() {
        // An RTX 50 in 2x, 3x and 4x; any other card's 3x and 4x are the driver's whatever the screen does.
        let own = |each, by_the_card, vsync, hold, roomy| {
            let alike = paced_as(each, false, false, by_the_card && each > 1);
            let paced = driver_paces(alike, true, false, false, || false);
            own_hold(Holder::Auto, alike, true, !paced && refresh_binds(vsync, hold, roomy), false, paced)
        };
        for each in 1..=3 {
            assert!(own(each, true, true, true, true), "{each}: below the refresh");
            assert!(!own(each, true, true, true, false), "{each}: near it");
            // Without V-Sync neither the room nor the switch counts.
            assert!([(false, false), (false, true), (true, false), (true, true)].into_iter().all(|(hold, roomy)| own(each, true, false, hold, roomy)), "{each}");
            // `LARP_PC_REFLEX_VSYNC_HOLD=0`: as before, room or not.
            assert!([false, true].into_iter().all(|roomy| !own(each, true, true, false, roomy)), "{each}");
            assert_eq!(own(each, false, true, true, true), each == 1);
            for given in [own(each, true, true, true, true), own(each, true, true, true, false)].map(|own| ON | STREAMLINE | GENERATES | if own { OWN } else { 0 }) {
                // Streamline keeps its mode on, and one of the two holds the tick, never both.
                assert_eq!(through_streamline(given), (1, given & OWN != 0));
                assert_eq!(driver_sleeps(given, Holder::Auto), given & OWN == 0);
            }
        }
    }

    #[test]
    fn a_tick_is_held_by_one_limiter() {
        assert!(held_once(true, 0, Holder::Auto, Sleeps::Auto));
        // The card or the processor is the limit: nothing was waited for, and the driver goes on as it did.
        assert!(!held_once(false, 0, Holder::Auto, Sleeps::Auto));
        assert!((1..=3).all(|each| !held_once(true, each, Holder::Auto, Sleeps::Auto)), "generation is paced by it");
        assert!(!held_once(true, 0, Holder::Driver, Sleeps::Auto) && !held_once(true, 0, Holder::Auto, Sleeps::Always));
        // Our hold, a limit of the driver's, and Intel's library. What was given before the mode went off does not count.
        assert!(limited_elsewhere(ON | OWN, true, 0, false) && limited_elsewhere(ON, true, 16_667, false) && limited_elsewhere(OFF, false, 0, true));
        assert!(!limited_elsewhere(ON, true, 0, false) && !limited_elsewhere(ON | PAUSED, true, 0, false) && !limited_elsewhere(ON | OWN, false, 16_667, false));
    }

    #[test]
    fn with_xemfg_the_ticks_stay_ours_whatever_presents_do() {
        let at = |xemfg, each, useful, given_up, blind, capped| {
            let (each, useful, given_up, capped) = kept(xemfg, each, useful, given_up, blind, capped);
            own_hold(Holder::Auto, each, useful, false, given_up, driver_paces(each, true, false, capped, || false))
        };
        let own = |xemfg, each, useful, given_up, blind| at(xemfg, each, useful, given_up, blind, false);
        for each in 1..=3 {
            // Lent, given up, or both: with it neither counts. Without it all of them do.
            assert!([(true, false), (false, false), (true, true), (false, true)].into_iter().all(|(useful, rests)| own(true, each, useful, rests, false)));
            assert!(!own(false, each, false, false, false) && !own(false, each, true, true, false));
            assert_eq!(own(false, each, true, false, false), each == 1);
            // A binding cap.
            assert!(at(true, each, true, false, false, true) && !at(false, each, true, false, false, true));
            // Nothing is known of the card.
            assert!(!own(true, each, true, true, true));
        }
        assert_eq!(kept(true, 0, true, false, false, false).0, 0);
    }

    #[test]
    fn an_unlocked_rtx_40_is_held_in_3x_and_4x_like_in_its_own_2x() {
        // (The driver offers one picture here, so an unlocker makes what is above that, and the proxy all of them.)
        let auto = |each, ada, proxy, fix, capped| {
            let alike = paced_as(each, ada, proxy, false);
            own_hold(Holder::Auto, alike, true, false, false, driver_paces(alike, fix, false, capped, || alike == each && (proxy || each > 1)))
        };
        assert!((1..=3).all(|each| auto(each, true, false, true, false)));
        // The switch, a cap the hold does not go by and the INT8 proxy leave them to the driver, as in 2x.
        assert!((1..=3).all(|each| !auto(each, true, false, false, false) && !auto(each, true, false, true, true) && !auto(each, true, true, true, false)));
        // Any other card's 3x and 4x are the driver's without own MFG hold, whoever makes them.
        assert!((2..=3).all(|each| !auto(each, false, false, true, false)));
        let as_with = |each, ada, proxy| paced_as(each, ada, proxy, false);
        assert_eq!([as_with(0, true, false), as_with(2, true, false), as_with(2, false, false), as_with(2, true, true)], [0, 1, 2, 2]);
    }

    #[test]
    fn an_rtx_50_is_held_in_the_3x_and_4x_it_makes_itself_like_in_2x() {
        // `on`: the switch; `left`: the driver refused the hold, or held ticks halved the rate.
        let auto = |each, most, proxy, on, [fix, left, capped]: [bool; 3], [useful, refresh, given_up]: [bool; 3]| {
            let alike = paced_as(each, false, proxy, on && own_mfg(each, 5, most, proxy));
            let paced = driver_paces(alike, fix, left, capped, || alike == each && (proxy || each > most));
            own_hold(Holder::Auto, alike, useful, refresh, given_up, paced)
        };
        let (usual, fine) = ([true, false, false], [true, false, false]);
        for each in 1..=5 {
            assert!(auto(each, 5, false, true, usual, fine), "{each}");
            // The switch takes back 3x and more only.
            assert_eq!(auto(each, 5, false, false, usual, fine), each == 1);
            // As in 2x: the other switch, a refusal or a halved rate, a binding cap, the proxy, a lent tick, V-Sync, a hold that gave up.
            assert!([[false, false, false], [true, true, false], [true, false, true]].into_iter().all(|paces| !auto(each, 5, false, true, paces, fine)));
            assert!(!auto(each, 5, true, true, usual, fine));
            assert!([[false, false, false], [true, true, false], [true, false, true]].into_iter().all(|hold| !auto(each, 5, false, true, usual, hold)));
        }
        // Past what the card is offered it is an unlocker's work.
        assert!(auto(3, 3, false, true, usual, fine) && !auto(4, 3, false, true, usual, fine));
        // Neither one picture, nor an RTX 40 (with its gate opened or not), nor an older card counts as such.
        assert!(!own_mfg(0, 5, 5, false) && !own_mfg(1, 5, 5, false) && (1..=5).all(|each| !own_mfg(each, 1, 5, false) && !own_mfg(each, 0, 5, false)));
    }

    #[test]
    fn anr_s_pictures_are_held_as_in_2x_whatever_their_number() {
        let auto = |anr, each, given_up| own_hold(Holder::Auto, shown_by_us(anr, each), true, false, given_up, false);
        assert!((0..=5).all(|each| auto(true, each, false) && !auto(true, each, true)));
        // Nothing changes for the others.
        assert_eq!([0, 1, 2, 3].map(|each| auto(false, each, false)), [true, true, false, false]);
    }

    #[test]
    fn what_is_held_like_2x_goes_to_the_driver_too_once_it_is_halved() {
        // (`left`: held ticks left the title at half its rate.)
        let ours = |each, ada, proxy, own, left| {
            let alike = paced_as(each, ada, proxy, own);
            own_hold(Holder::Auto, alike, true, false, false, driver_paces(alike, true, left, false, || proxy))
        };
        for ada in [false, true] {
            for proxy in [false, true] {
                for own in [false, true] {
                    if own && proxy {
                        continue;
                    }
                    for each in 0..=3 {
                        let own = own && each > 1;
                        // Whoever has the ticks with pictures generated is who has to look for the lock.
                        let looks = like_2x(each, ada, proxy, own);
                        assert!(looks || each == 0 || !ours(each, ada, proxy, own, false), "{each}, {ada}, {proxy}, {own}");
                        assert!(!looks || !ours(each, ada, proxy, own, true), "{each}, {ada}, {proxy}, {own}");
                    }
                }
            }
        }
        // An unlocked RTX 40 or native RTX 50 MFG in 2x, 3x and 4x; any other card and the INT8 proxy in 2x only; never without generation.
        assert_eq!([1, 2, 3].map(|each| like_2x(each, true, false, false)), [true; 3]);
        assert_eq!([1, 2, 3].map(|each| like_2x(each, false, false, each > 1)), [true; 3]);
        assert_eq!([1, 2, 3].map(|each| like_2x(each, false, false, false)), [true, false, false]);
        assert_eq!([1, 2, 3].map(|each| like_2x(each, true, true, false)), [true, false, false]);
        assert!(!like_2x(0, true, false, false));
    }

    /// What [`Stalls`] says to presents of `took` microseconds at these milliseconds after `began`.
    fn told_of(stalls: &mut Stalls, began: Instant, took: u64, at: &[u64]) -> Vec<Option<u64>> {
        at.iter().map(|&ms| stalls.present(began + Duration::from_millis(ms), took, true).map(|long| long.as_secs())).collect()
    }

    #[test]
    fn three_stalled_presents_within_a_second_give_the_driver_the_ticks() {
        let (mut s, began) = (Stalls::new(), Instant::now());
        assert_eq!(told_of(&mut s, began, 55_000, &[0, 500, 1000]), [None, None, Some(30)]);
        assert_eq!(s.handed(began + Duration::from_millis(1001)), (true, false));
        // Too far apart: never three within a second.
        let mut s = Stalls::new();
        assert!(told_of(&mut s, began, 55_000, &[0, 600, 1200, 1800, 2400]).iter().all(Option::is_none));
        // The threshold itself counts, a microsecond less does not.
        assert_eq!(told_of(&mut Stalls::new(), began, STALL_US, &[0, 1, 2])[2], Some(30));
        assert!(told_of(&mut Stalls::new(), began, STALL_US - 1, &[0, 1, 2]).iter().all(Option::is_none));
    }

    #[test]
    fn frames_of_30_to_35_ms_are_no_stalls() {
        let (mut s, began) = (Stalls::new(), Instant::now());
        for n in 0..300 {
            let took = 30_000 + n % 6 * 1000;
            assert_eq!(s.present(began + Duration::from_micros(n * took), took, true), None);
        }
        assert_eq!(s.handed(began + Duration::from_secs(20)), (false, false));
    }

    #[test]
    fn the_handback_ends_and_does_not_flap() {
        let (mut s, began) = (Stalls::new(), Instant::now());
        let at = |ms| began + Duration::from_millis(ms);
        assert_eq!(told_of(&mut s, began, 50_000, &[0, 1, 2])[2], Some(30));
        // Stalls meanwhile, and right after it, say nothing.
        assert!(told_of(&mut s, began, 50_000, &[10, 11, 12, 30_003, 30_004, 30_005]).iter().all(Option::is_none));
        assert_eq!([30_001, 30_002, 30_003].map(|ms| s.handed(at(ms))), [(true, false), (false, true), (false, false)]);
        // Then it takes three again, and the driver keeps them twice as long, at most eight minutes.
        assert_eq!(told_of(&mut s, began, 50_000, &[40_000, 40_001, 40_002]), [None, None, Some(60)]);
        let mut from = 110_000;
        for long in [120, 240, 480, 480] {
            assert_eq!(told_of(&mut s, began, 50_000, &[from, from + 1, from + 2])[2], Some(long));
            from += long * 1000 + 10_000;
        }
        // A long rest under our hold, and it is as at first.
        from += 600_000;
        assert_eq!(told_of(&mut s, began, 50_000, &[from, from + 1, from + 2])[2], Some(30));
    }

    #[test]
    fn stalls_count_only_under_our_own_hold_of_dlss_pictures_on_a_screen_that_holds_them() {
        let ours = ON | OWN | STREAMLINE | GENERATES;
        assert!(speaks(ours, Holder::Auto, false, true));
        assert!(!speaks(ours, Holder::Auto, true, true), "XeMFG");
        assert!(!speaks(ours, Holder::Auto, false, false), "the screen holds nothing");
        assert!([Holder::Driver, Holder::Nobody, Holder::Hold].into_iter().all(|p| !speaks(ours, p, false, true)), "forced");
        assert!([ON | STREAMLINE | GENERATES, ON | OWN | STREAMLINE, ON | OWN, NOTHING].into_iter().all(|given| !speaks(given, Holder::Auto, false, true)));
        // What does not count leaves nothing behind.
        let (mut s, now) = (Stalls::new(), Instant::now());
        assert!((0..5).all(|_| s.present(now, 55_000, false).is_none()) && s.recent.is_empty());
    }

    #[test]
    fn a_binding_cap_leaves_2x_ticks_to_reflex_without_an_output_limit() {
        for mode in [ON, BOOST] {
            for policy in [Holder::Auto, Holder::Hold, Holder::Driver, Holder::Nobody] {
                let paced = driver_paces(1, true, false, true, || false);
                let own = own_hold(policy, 1, true, false, false, paced);
                assert_eq!(own, policy == Holder::Hold);
                let given = mode | STREAMLINE | GENERATES | if own { OWN } else { 0 };
                assert_eq!(through_streamline(given), (u32::from(mode), own));
                assert_eq!(driver_sleeps(given, policy), matches!(policy, Holder::Auto | Holder::Driver));
            }
        }
        assert_eq!(least_of((None, Limit::None), 33_333, 1, true), 0);
    }

    #[test]
    fn explicit_sleep_choices_and_driver_paced_generation() {
        let of = |holder, each| own_hold(holder, each, true, false, false, true);
        assert!((1..=3).all(|each| !of(Holder::Auto, each) && !of(Holder::Driver, each) && !of(Holder::Nobody, each) && of(Holder::Hold, each)));
        // (Its sleep is left out by nobody then.)
        assert!([Sleeps::Auto, Sleeps::Always, Sleeps::Never].into_iter().all(|s| !pauses(s, true, 1)));
    }

    #[test]
    fn streamline_has_the_mode_on_while_it_makes_pictures_and_else_as_the_driver_is_to_have_it() {
        let of = |wanted| through_streamline(wanted | STREAMLINE);
        assert_eq!([of(OFF), of(ON), of(BOOST), of(ON | LIFTED)], [(0, false), (1, false), (2, false), (2, false)]);
        // We hold the ticks, or nobody: the driver's mode is off, and the clocks alone it hears of itself.
        assert_eq!([of(ON | OWN), of(ON | PAUSED), of(BOOST | OWN), of(OFF | LIFTED)], [(0, false), (0, false), (0, true), (0, true)]);
        assert_eq!([of(ON | GENERATES), of(BOOST | GENERATES)], [(1, false), (2, false)]);
        // (By `LARP_SL_REFLEX_SLEEP=hold`: it is on for Streamline, and the driver leaves the ticks to us.)
        assert_eq!([of(ON | GENERATES | OWN), of(ON | GENERATES | OWN | LIFTED)], [(1, true), (2, true)]);
        // All of it together is not what stands for nothing.
        assert_ne!(ON | BOOST | OWN | LIFTED | PAUSED | STREAMLINE | GENERATES, NOTHING);
    }

    #[test]
    fn the_driver_does_not_hold_what_the_processor_holds_already() {
        assert_eq!(["", " Always", "never", "x"].map(slept_by), [Some(Sleeps::Auto), Some(Sleeps::Always), Some(Sleeps::Never), None]);
        let of = |limited, each| [Sleeps::Auto, Sleeps::Always, Sleeps::Never].map(|s| pauses(s, limited, each));
        assert_eq!([of(false, 0), of(true, 0), of(true, 1)], [[false, false, true], [true, false, true], [false; 3]]);
    }

    #[test]
    fn the_driver_limits_only_who_asks_for_it() {
        assert_eq!(["", "1", " Yes", "0", "off", "x"].map(shared_by), [None, Some(true), Some(true), Some(false), Some(false), None]);
        assert_eq!(["", "off", "base", "output", "25000", "500", "x"].map(limit_by), [Limit::None, Limit::None, Limit::Frames, Limit::Pictures, Limit::Fixed(25_000), Limit::None, Limit::None]);
        // By itself never, and not with pictures it would count too.
        assert_eq!([None, Some(false), Some(true)].map(|shared| least_of((shared, Limit::None), 16_667, 0, false)), [0, 0, 16_667]);
        assert_eq!([1, 3].map(|each| least_of((Some(true), Limit::None), 16_667, each, true)), [0, 0]);
        // Who names a limit gets that one; 0 takes it away as well.
        let of = |limit, each, dlss| least_of((None, limit), 40_000, each, dlss);
        assert_eq!([of(Limit::Frames, 1, true), of(Limit::Pictures, 1, true), of(Limit::Pictures, 1, false), of(Limit::Fixed(9000), 3, true)], [40_000, 20_000, 40_000, 9000]);
        assert_eq!([least_of((Some(false), Limit::Frames), 40_000, 0, false), least_of((None, Limit::Frames), 0, 0, false)], [0, 0]);
    }

    #[test]
    fn structures_say_their_size_and_lie_as_the_driver_has_them() {
        assert_eq!((version::<SleepMode>(), version::<Marker>()), (0x1_002c, 0x1_0058));
        assert_eq!((std::mem::offset_of!(SleepMode, least_us), std::mem::offset_of!(SleepMode, markers)), (8, 12));
        assert_eq!((std::mem::offset_of!(Marker, frame), std::mem::offset_of!(Marker, kind)), (8, 16));
    }

    #[test]
    fn a_ticks_number_arrives_at_its_present() {
        let mut s = Submitting::new();
        // Two frames on their way: the older one is first.
        s.post(1001);
        s.post(1002);
        assert_eq!((s.begin(), s.present()), (1001, (1001, true)));
        assert_eq!((s.begin(), s.present()), (1002, (1002, true)));
        // Nobody built it, or it never began: a number of its own, each time another.
        s.post(0);
        let own = s.begin();
        assert_eq!(s.present(), (own, false));
        assert!(s.present().0 > own);
        // Items that never came are dropped, the oldest first.
        (1..=6).for_each(|n| s.post(2000 + n));
        assert_eq!((s.posted.len(), s.begin()), (POSTED, 2003));
    }

    #[test]
    fn heaps_that_turn_outside_of_a_tick_build_nothing() {
        frame_built();
        assert_eq!(BUILT.load(Relaxed), 0);
        TICK.store(7, Relaxed);
        frame_built();
        assert_eq!(BUILT.swap(0, Relaxed), 7);
        frame_built();
        assert_eq!(BUILT.load(Relaxed), 0, "its second turn");
        TICK.store(0, Relaxed);
        assert_eq!(frame(), 0, "the mode is off");
    }
}
