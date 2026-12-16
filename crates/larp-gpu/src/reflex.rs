//! Reflex (NVIDIA's low latency mode): the driver holds the title's update
//! thread at the start of a game tick until the card can take the frame that
//! tick makes, so the frame's input is read as late as it can be and no
//! frame waits in the queue behind another.
//!
//! The driver needs two things from an application: a call in which it may
//! sleep, just before a frame's simulation reads its input, and markers that
//! say where a frame's simulation, its submission and its present begin and
//! end, each with the frame's number. The title has neither (a console has
//! no such driver), so the layer gives both from what it knows of the
//! title's frame:
//!
//! - The sleep and the simulation's markers stand around the title's
//!   in-game tick (`larp_game::hooks::Hooks::ingame_tick`), on its update
//!   thread: the tick runs the job graph that reads the pads, updates the
//!   game, then waits for the render thread and builds the frame's draws.
//! - The submit thread takes the frame at the origin event
//!   ([`crate::frame`]), but its submission is marked as beginning only when
//!   the blocking wait for the flip before its present has returned
//!   ([`submit_begin`]): the frame pacer's sleep there is the layer's, not
//!   the title's work, and counted as submission it would have the driver's
//!   predictor sleep the next tick for it as well. Where no such wait comes,
//!   the submission is marked as beginning at the present. It ends at its
//!   present; the present's markers stand around the layer's present of it.
//!   The driver's sleep is also given the frame pacer's interval as its
//!   shortest frame ([`frame_limit`]), so the two pace to the same rate. With
//!   frame
//!   generation that is where the frame is handed over: the driver puts the
//!   number on the swap chain's next present, whichever picture that shows.
//!
//! A frame's number is given at its tick and has to stand on its present,
//! which another thread makes a tick or two later. It goes there with the
//! frame, by the three places where the title hands a frame on:
//!
//! - The update thread flips the frame heaps once in the tick, when the
//!   render thread has finished the frame before and before it is let into
//!   this one ([`frame_built`]): the tick's number waits there for the
//!   render thread. A number still waiting from an earlier flip is of a
//!   frame the render thread never began.
//! - The render thread begins a frame by posting its token item to the
//!   submit thread ([`frame_posted`], `Hooks::post_frame_token`): the
//!   number joins a queue in the items' order, or with no number waiting
//!   (a frame no tick built: the loading screen) a new one does.
//! - The submit thread runs that item as the origin event and takes the
//!   queue's oldest number; the present that follows carries it.
//!
//! A tick that builds no frame (a change of the game's state) marks a
//! simulation whose number no present takes. A present of a frame no tick
//! simulated (the loading screen) has its simulation marked, empty, just
//! before its submission, so no number carries submission and present
//! markers without a simulation before them.
//!
//! The calls are NVAPI's (`nvapi64.dll`): the driver's own on Windows, and
//! under Proton dxvk-nvapi's, which hands them to vkd3d-proton's low latency
//! device (`VK_NV_low_latency2`). dxvk-nvapi numbers the frames anew in the
//! order it first sees each; vkd3d-proton takes the number 0 as none,
//! expects the presents' numbers to rise, and gives each submission the
//! lowest number of a simulation start above the last present's end. Numbers
//! from one counter, first marked at their ticks and presented in the ticks'
//! order, meet all of it; where frames of ticks and frames of none mix (into
//! and out of the loading screen) a present can come out of order, and
//! vkd3d-proton then leaves it without a number.
//!
//! The mode is asked for ([`set`]: off, on, or on with boost, which also
//! holds the card at its highest clock whatever the load) by the layer's
//! settings, at the start and from its menu while the title runs. What is
//! asked for is given to the driver by the title's thread that next comes
//! to a tick, an origin event or a present, so these calls are first made
//! where the host device is sure to be there. Under Proton NVAPI is not
//! loaded at all while the mode stays off; on Windows the driver profile
//! has loaded it before the device (`crate::nvprofile`).

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::core::Interface;

/// NVAPI's functions, by their numbers for `nvapi_QueryInterface`.
const INITIALIZE: u32 = 0x0150_E828;
const SET_SLEEP_MODE: u32 = 0xAC1C_A9E0;
const SLEEP: u32 = 0x852C_D1D2;
const SET_LATENCY_MARKER: u32 = 0xD998_4C05;

/// `NV_SET_SLEEP_MODE_PARAMS_V1`.
#[repr(C)]
struct SleepMode {
    version: u32,
    low_latency: u8,
    boost: u8,
    /// The shortest frame the driver's sleep allows, 0 for no limit.
    minimum_interval_us: u32,
    use_markers: u8,
    use_min_queue_time: u8,
    reserved: [u8; 30],
}

/// `NV_LATENCY_MARKER_PARAMS_V1`.
#[repr(C)]
struct Marker {
    version: u32,
    frame: u64,
    kind: u32,
    reserved0: u64,
    reserved: [u8; 56],
}

const _: () = assert!(size_of::<SleepMode>() == 44 && size_of::<Marker>() == 88);

/// A structure's version word: its size, and version 1 above it.
pub(crate) const fn version<T>() -> u32 {
    size_of::<T>() as u32 | 1 << 16
}

/// `NV_LATENCY_MARKER_TYPE`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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
    /// The host device (it lives as long as the process), as NVAPI takes it.
    device: usize,
    set_sleep_mode: unsafe extern "C" fn(*mut c_void, *mut SleepMode) -> i32,
    sleep: unsafe extern "C" fn(*mut c_void) -> i32,
    marker: unsafe extern "C" fn(*mut c_void, *mut Marker) -> i32,
}

/// What the driver's low latency mode is asked to be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Mode {
    Off = 0,
    On = 1,
    /// On, and the card held at its highest clock.
    Boost = 2,
}

/// NVAPI's calls, or why there are none; looked for when the mode is first
/// asked to be on.
static API: OnceLock<Result<Api, String>> = OnceLock::new();
/// The mode asked for, the one last given to the driver (`NONE` before the
/// first), and whether the driver has the mode on.
static WANTED: AtomicU8 = AtomicU8::new(Mode::On as u8);
static GIVEN: AtomicU8 = AtomicU8::new(NONE);
static ACTIVE: AtomicBool = AtomicBool::new(false);
const NONE: u8 = u8::MAX;
/// The shortest frame the driver's sleep is to allow (microseconds, 0: no
/// limit): the frame pacer's interval ([`frame_limit`]); and the one last
/// given with the mode on.
static LIMIT_US: AtomicU32 = AtomicU32::new(0);
static GIVEN_LIMIT_US: AtomicU32 = AtomicU32::new(0);

/// The frame pacer's interval (`crate::frame`: the title's, or the
/// `frame_rate` cap) changed: the driver's sleep is given it as its shortest
/// frame at the next call, so Reflex and the flip clock pace the same rate
/// instead of one holding the update thread for a frame the other then
/// delays again. `LARP_REFLEX_FRAME_LIMIT=0` gives no limit (the driver's
/// sleep then only keeps the queue empty). Streamline's options take no
/// limit from here.
pub(crate) fn frame_limit(interval: Duration) {
    LIMIT_US.store(limit_us(interval, limit_switch()), Relaxed);
}

/// `LARP_REFLEX_FRAME_LIMIT`: on unless `0|off|false|no`.
fn limit_switch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| default_on(std::env::var("LARP_REFLEX_FRAME_LIMIT").ok().as_deref()))
}

fn default_on(asked: Option<&str>) -> bool {
    !asked
        .map(str::trim)
        .is_some_and(|v| ["0", "off", "false", "no"].iter().any(|k| v.eq_ignore_ascii_case(k)))
}

/// The limit to give now: none while DLSS frame generation goes through
/// Streamline, whose Reflex limit caps the frames *presented*, generated ones
/// included. Given the title's 60 Hz interval it held the output at 60 (X4:
/// 15 rendered, X3: 20); the flip clock (`crate::frame`) already paces the
/// title's own frames. Turning generation on or off changes it, so the
/// options are given again ([`stale`]).
fn limit_now() -> u32 {
    let limit = LIMIT_US.load(Relaxed);
    if limit != 0 && fg_now() { 0 } else { limit }
}

/// DLSS frame generation through Streamline: given with the options, which
/// then also leave out the marker optimization (`crate::streamline`).
fn fg_now() -> bool {
    crate::streamline::active() && crate::dlssfg::dlss_wanted()
}

/// [`fg_now`] as last given to Streamline.
static GIVEN_FG: AtomicBool = AtomicBool::new(false);

/// Whether the frame generation given differs from now while on.
fn fg_stale(wanted: u8) -> bool {
    wanted != Mode::Off as u8 && crate::streamline::active() && GIVEN_FG.load(Relaxed) != fg_now()
}

/// The driver's `minimum_interval_us` for a pacer interval.
fn limit_us(interval: Duration, on: bool) -> u32 {
    if on { u32::try_from(interval.as_micros()).unwrap_or(u32::MAX) } else { 0 }
}

/// Whether the mode as given leaves anything to do: the driver's sleep and
/// the markers only while the mode is on and the backend took it. Off is off
/// through Streamline too (DLSS frame generation, which needs the markers,
/// asks for on: [`wanted_now`]); `reflex = off` must not leave
/// `slReflexSleep` called before every tick.
fn active_after(wanted: u8, given: bool) -> bool {
    given && wanted != Mode::Off as u8
}

/// Whether the mode has to be given again: what is asked for changed, or,
/// with the mode on, the frame limit did.
fn stale(given: u8, wanted: u8, given_limit: u32, limit: u32) -> bool {
    given != wanted || (wanted != Mode::Off as u8 && given_limit != limit)
}

/// Asks for `mode`, from any thread at any time.
pub fn set(mode: Mode) {
    WANTED.store(mode as u8, Relaxed);
}

/// For the settings menu: how the mode stands now.
pub fn status() -> String {
    let wanted = WANTED.load(Relaxed);
    if crate::xefg::on() && !reflex_with_xefg() {
        return if wanted != Mode::Off as u8 {
            "Paused while XeSS frame generation uses Intel XeLL.".to_owned()
        } else {
            String::new()
        };
    }
    if GIVEN.load(Relaxed) != wanted {
        return "Given to the driver at the title's next frame.".to_owned();
    }
    match API.get() {
        Some(Err(why)) if wanted != Mode::Off as u8 => format!("Not there: {why}."),
        _ if wanted != Mode::Off as u8 && !ACTIVE.load(Relaxed) => "The driver refused the mode.".to_owned(),
        _ => String::new(),
    }
}

/// `LARP_REFLEX_WITH_XEFG=1` overrides the automatic pause of NVAPI Reflex while
/// Intel XeSS Frame Generation (which runs its own XeLL pacer and doubles DXGI
/// presents) is active.
fn reflex_with_xefg() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_REFLEX_WITH_XEFG").is_some_and(|v| v == "1"))
}

/// Where the calls go: Streamline's where it is set up
/// (`crate::streamline`: DLSS frame generation needs Reflex to go through
/// it), else NVAPI's.
#[derive(Clone, Copy)]
enum Backend {
    Nvapi(&'static Api),
    Streamline,
}

/// Effective Reflex mode:
/// - While Intel XeSS FG is active (running its own XeLL pacer on a proxy swap
///   chain), pause raw NVAPI Reflex so the two sleepers do not fight over
///   mismatched DXGI present counts (#224).
/// - While NVIDIA DLSS Frame Generation through Streamline is enabled, promote
///   `Off` to `On` because DLSS-G requires Reflex.
fn wanted_now() -> u8 {
    let wanted = WANTED.load(Relaxed);
    if crate::xefg::on() && !reflex_with_xefg() {
        if wanted != Mode::Off as u8 {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::info!(
                    "Reflex: paused while XeSS frame generation uses Intel XeLL (set LARP_REFLEX_WITH_XEFG=1 to force both)"
                );
            }
        }
        return Mode::Off as u8;
    }
    if wanted == Mode::Off as u8 && crate::streamline::active() && crate::dlssfg::dlss_wanted() {
        Mode::On as u8
    } else {
        wanted
    }
}

/// The calls while the mode is on. A change of what is asked for is given
/// to the driver first.
fn api() -> Option<Backend> {
    let wanted = wanted_now();
    if stale(GIVEN.load(Relaxed), wanted, GIVEN_LIMIT_US.load(Relaxed), limit_now()) || fg_stale(wanted) {
        give(wanted);
    }
    if !ACTIVE.load(Relaxed) {
        return None;
    }
    if crate::streamline::active() {
        return Some(Backend::Streamline);
    }
    API.get()?.as_ref().ok().map(Backend::Nvapi)
}

/// The frame the present being made carries (0: none), for its constants
/// (`crate::dlssfg`, with Streamline).
static PRESENTING: AtomicU64 = AtomicU64::new(0);

pub(crate) fn presenting_frame() -> u64 {
    PRESENTING.load(Relaxed)
}

/// Gives the mode asked for to the driver: one thread at a time.
#[cold]
fn give(wanted: u8) {
    static GIVING: Mutex<()> = Mutex::new(());
    let _one = GIVING.lock().unwrap_or_else(PoisonError::into_inner);
    let limit = limit_now();
    let given_before = GIVEN.load(Relaxed);
    if !stale(given_before, wanted, GIVEN_LIMIT_US.load(Relaxed), limit) && !fg_stale(wanted) {
        return;
    }
    let on = wanted != Mode::Off as u8;
    if crate::streamline::active() {
        // Off is given to Streamline once, and then nothing: no sleep and
        // no markers (DLSS-G, which needs them, asks for on). When on, also
        // push live frame-rate cap changes (`limit`) to Streamline Reflex.
        if given_before != wanted || on {
            GIVEN_FG.store(fg_now(), Relaxed);
            let given = crate::streamline::reflex_mode_with_limit(u32::from(wanted), limit);
            if !given {
                tracing::warn!("Reflex: Streamline refused the mode; no sleep and no markers");
            } else if given_before != wanted {
                if on {
                    tracing::info!(
                        mode = ?[Mode::Off, Mode::On, Mode::Boost][usize::from(wanted.min(2))],
                        limit_us = limit,
                        "Reflex: through Streamline; the update thread sleeps before each game tick as it says"
                    );
                } else {
                    tracing::info!("Reflex: off through Streamline; no sleep and no markers");
                }
            }
            ACTIVE.store(active_after(wanted, given), Relaxed);
        }
        GIVEN_LIMIT_US.store(limit, Relaxed);
        GIVEN.store(wanted, Relaxed);
        return;
    }
    // Off with NVAPI never loaded: nothing to tell the driver.
    let api = if on { Some(API.get_or_init(load)) } else { API.get() };
    let active = match api {
        None => false,
        Some(Err(why)) => {
            if on {
                tracing::info!("Reflex: not available: {why}");
            }
            false
        }
        Some(Ok(api)) => {
            let boost = wanted == Mode::Boost as u8;
            let mut mode = SleepMode {
                version: version::<SleepMode>(),
                low_latency: u8::from(on),
                boost: u8::from(boost),
                minimum_interval_us: if on { limit } else { 0 },
                use_markers: 1,
                use_min_queue_time: 0,
                reserved: [0; 30],
            };
            // SAFETY: the host device and a structure of the version it
            // names. The mode is the device's: a swap chain made later
            // takes it.
            let status = unsafe { (api.set_sleep_mode)(api.device as *mut c_void, &mut mode) };
            if status != 0 {
                tracing::warn!(status, "Reflex: NvAPI_D3D_SetSleepMode refused the low latency mode (status -3: the driver has none)");
                false
            } else if on {
                tracing::info!(
                    boost,
                    minimum_interval_us = limit,
                    "Reflex: low latency mode on; the update thread sleeps before each game tick for as long as the driver says"
                );
                true
            } else {
                tracing::info!("Reflex: low latency mode off");
                false
            }
        }
    };
    ACTIVE.store(active, Relaxed);
    GIVEN_LIMIT_US.store(limit, Relaxed);
    GIVEN.store(wanted, Relaxed);
}

/// NVAPI's one export, which takes a function's number and returns the
/// function or null.
pub(crate) type Query = unsafe extern "C" fn(u32) -> *mut c_void;

/// NVAPI (`nvapi64.dll`), loaded and initialised: its export, for this
/// module's calls and the driver profile's (`crate::nvprofile`). `Err`
/// where the library or its driver is not there.
pub(crate) fn interface() -> Result<Query, String> {
    static QUERY: OnceLock<Result<Query, String>> = OnceLock::new();
    QUERY
        .get_or_init(|| {
            use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
            let name: Vec<u16> = "nvapi64.dll\0".encode_utf16().collect();
            // SAFETY: a terminated name.
            let module = unsafe { LoadLibraryW(name.as_ptr()) };
            if module.is_null() {
                return Err("no nvapi64.dll: the card's driver is not NVIDIA's".into());
            }
            // SAFETY: a loaded module and a terminated name.
            let query = unsafe { GetProcAddress(module, c"nvapi_QueryInterface".as_ptr().cast()) }
                .ok_or("nvapi64.dll has no nvapi_QueryInterface")?;
            // SAFETY: the export is of that signature.
            let query: Query = unsafe { std::mem::transmute(query) };
            // SAFETY: as above.
            let initialize = unsafe { query(INITIALIZE) };
            if initialize.is_null() {
                return Err("NVAPI has no NvAPI_Initialize".into());
            }
            // SAFETY: NVAPI's initialisation, which takes nothing.
            let status = unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> i32>(initialize)() };
            if status != 0 {
                return Err(format!("NvAPI_Initialize: status {status}"));
            }
            Ok(query)
        })
        .clone()
}

fn load() -> Result<Api, String> {
    let host = crate::host::host().ok_or("no host device")?;
    if !larp_shader::emit::host_nvidia() {
        return Err("Reflex requires an NVIDIA adapter".to_owned());
    }
    let query = interface()?;
    let find = |id: u32, name: &str| {
        // SAFETY: NVAPI's export ([`Query`]).
        let f = unsafe { query(id) };
        if f.is_null() { Err(format!("NVAPI has no {name}")) } else { Ok(f) }
    };
    // SAFETY: each is NVAPI's function of that number, with its signature
    // from NVAPI's header.
    let (set_sleep_mode, sleep, marker) = unsafe {
        (
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *mut SleepMode) -> i32>(find(
                SET_SLEEP_MODE,
                "NvAPI_D3D_SetSleepMode",
            )?),
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void) -> i32>(find(SLEEP, "NvAPI_D3D_Sleep")?),
            std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *mut Marker) -> i32>(find(
                SET_LATENCY_MARKER,
                "NvAPI_D3D_SetLatencyMarker",
            )?),
        )
    };
    Ok(Api { device: host.device.as_raw() as usize, set_sleep_mode, sleep, marker })
}

/// The counter the frames' numbers come from (the first is 1).
static LAST: AtomicU64 = AtomicU64::new(0);

fn number() -> u64 {
    LAST.fetch_add(1, Relaxed) + 1
}

/// The frame of the tick being run (only the update thread ticks), and the
/// last one whose heaps flipped.
static TICK: AtomicU64 = AtomicU64::new(0);
static FLIPPED: AtomicU64 = AtomicU64::new(0);

/// The frame the update thread has built and the render thread has not
/// begun, 0 for none.
static BUILT: AtomicU64 = AtomicU64::new(0);

/// A frame's number, and whether a tick gave it.
type Frame = (u64, bool);

/// Frames whose token item the render thread has posted and the submit
/// thread has not run, oldest first, and the frame the submit thread is in
/// with whether its submission's start has been marked.
#[derive(Default)]
struct Submitting {
    posted: VecDeque<Frame>,
    current: Option<(Frame, bool)>,
}

impl Submitting {
    /// The origin event: the submit thread is in the oldest posted frame,
    /// or with none posted one of its own. Nothing is marked yet.
    fn origin(&mut self, number: impl FnOnce() -> u64) {
        let frame = self.posted.pop_front().unwrap_or_else(|| (number(), false));
        self.current = Some((frame, false));
    }

    /// The submission of the frame the submit thread is in begins (once).
    /// Outside a frame (a wait after a present, before the next origin
    /// event), nothing: no number is made that no present would end.
    fn submit_start(&mut self, marks: &mut Marks) {
        if let Some((frame, started)) = &mut self.current
            && !*started
        {
            *started = true;
            begin(*frame, marks);
        }
    }

    /// The present: the frame it ends, with its submission begun first if
    /// nothing began it, or with no frame at all one of the present's own.
    fn present(&mut self, number: impl FnOnce() -> u64, marks: &mut Marks) -> Frame {
        let (frame, started) = self.current.take().unwrap_or_else(|| ((number(), false), false));
        if !started {
            begin(frame, marks);
        }
        marks.push(frame.0, Kind::SubmitEnd);
        marks.push(frame.0, Kind::PresentStart);
        frame
    }
}

/// The markers one call gives (at most five: an empty simulation, the
/// submission's start and end, the present's start), collected under the
/// lock of [`submitting`] and given after it is let go.
struct Marks {
    list: [(u64, Kind); 5],
    len: usize,
}

impl Marks {
    const fn new() -> Self {
        Self { list: [(0, Kind::SimulationStart); 5], len: 0 }
    }

    fn push(&mut self, frame: u64, kind: Kind) {
        self.list[self.len] = (frame, kind);
        self.len += 1;
    }

    fn as_slice(&self) -> &[(u64, Kind)] {
        &self.list[..self.len]
    }
}

/// A frame's submission begins. One no tick simulated first has its
/// simulation, empty, so that its number never carries submission and
/// present markers without a simulation's before them.
fn begin((frame, ticked): Frame, marks: &mut Marks) {
    if !ticked {
        marks.push(frame, Kind::SimulationStart);
        marks.push(frame, Kind::SimulationEnd);
    }
    marks.push(frame, Kind::SubmitStart);
}

/// The render thread ends a frame only when the submit thread has made the
/// present before last (one present is in flight), so more posted frames
/// than this are of items that did not come to the origin event.
const POSTED: usize = 4;

fn submitting() -> std::sync::MutexGuard<'static, Submitting> {
    static SUBMITTING: OnceLock<Mutex<Submitting>> = OnceLock::new();
    SUBMITTING.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner)
}

/// Since the last line: sleeps, their microseconds and the longest; presents
/// that carried a tick's number and those that carried their own; built
/// frames the render thread did not begin and posted ones the submit thread
/// did not; calls NVAPI refused.
static SLEEPS: AtomicU64 = AtomicU64::new(0);
static SLEPT_US: AtomicU64 = AtomicU64::new(0);
static LONGEST_US: AtomicU64 = AtomicU64::new(0);
static OF_A_TICK: AtomicU64 = AtomicU64::new(0);
static OF_THEIR_OWN: AtomicU64 = AtomicU64::new(0);
static NOT_BEGUN: AtomicU64 = AtomicU64::new(0);
static NOT_RUN: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);

fn mark(api: Backend, frame: u64, kind: Kind) {
    let given = match api {
        Backend::Streamline => crate::streamline::marker(kind as u32, frame),
        Backend::Nvapi(api) => {
            let mut marker = Marker { version: version::<Marker>(), frame, kind: kind as u32, reserved0: 0, reserved: [0; 56] };
            // SAFETY: the host device and a structure of the version it names.
            unsafe { (api.marker)(api.device as *mut c_void, &mut marker) == 0 }
        }
    };
    if !given {
        REFUSED.fetch_add(1, Relaxed);
    }
}

/// The title's update thread is about to run a game tick: the driver's
/// sleep, then the simulation of a new frame begins.
pub fn tick_begin() {
    let Some(api) = api() else { return };
    // Numbered first: Streamline's sleep is for the frame about to begin.
    let frame = number();
    {
        let _zone = larp_tracy::zone!("Reflex: the driver's sleep before the game tick");
        let before = Instant::now();
        let slept_ok = match api {
            Backend::Streamline => crate::streamline::reflex_sleep(frame),
            // SAFETY: the host device.
            Backend::Nvapi(api) => unsafe { (api.sleep)(api.device as *mut c_void) == 0 },
        };
        if !slept_ok {
            REFUSED.fetch_add(1, Relaxed);
        }
        let slept = before.elapsed().as_micros() as u64;
        crate::host::note_hitch_us(crate::host::HITCH_REFLEX, slept);
        SLEEPS.fetch_add(1, Relaxed);
        SLEPT_US.fetch_add(slept, Relaxed);
        LONGEST_US.fetch_max(slept, Relaxed);
    }
    TICK.store(frame, Relaxed);
    mark(api, frame, Kind::SimulationStart);
}

/// The game tick [`tick_begin`] opened has returned.
pub fn tick_end() {
    let frame = TICK.swap(0, Relaxed);
    if frame != 0
        && let Some(api) = api()
    {
        mark(api, frame, Kind::SimulationEnd);
    }
}

/// The update thread flips the frame heaps: the tick it is in has a frame
/// for the render thread. Outside a tick (the title's start and end) and at
/// a tick's second flip, nothing.
pub fn frame_built() {
    let frame = TICK.load(Relaxed);
    if frame != 0 {
        if FLIPPED.swap(frame, Relaxed) != frame && BUILT.swap(frame, Relaxed) != 0 {
            NOT_BEGUN.fetch_add(1, Relaxed);
        }
    }
}

/// The render thread posts a frame's token item, with the token the frame's
/// record has: 0 for a new frame, whose item the submit thread runs as the
/// origin event. A record that has its token is shown again with no origin
/// event; its present takes a number of its own.
pub fn frame_posted(token: u64) {
    let built = BUILT.swap(0, Relaxed);
    if token != 0 {
        NOT_BEGUN.fetch_add(u64::from(built != 0), Relaxed);
        return;
    }
    if !ACTIVE.load(Relaxed) {
        return;
    }
    let frame = if built != 0 { (built, true) } else { (number(), false) };
    let mut submitting = submitting();
    submitting.posted.push_back(frame);
    while submitting.posted.len() > POSTED {
        submitting.posted.pop_front();
        NOT_RUN.fetch_add(1, Relaxed);
    }
}

/// The title's submit thread begins a frame at the origin event: the oldest
/// posted one, or with none posted one of its own. Its submission is marked
/// later ([`submit_begin`], [`present_begin`]).
pub(crate) fn frame_origin() {
    if api().is_none() {
        return;
    }
    submitting().origin(number);
}

/// The blocking wait before the present (the flip) has returned: the
/// submission of the frame begun at the origin event begins here, after the
/// frame pacer's sleep, which is not the title's to count.
pub(crate) fn submit_begin() {
    let Some(api) = api() else { return };
    let mut marks = Marks::new();
    submitting().submit_start(&mut marks);
    for &(frame, kind) in marks.as_slice() {
        mark(api, frame, kind);
    }
}

/// The title presents: the frame its submission ends and its present
/// begins with, for [`present_end`]; 0 without the mode.
pub(crate) fn present_begin() -> u64 {
    let Some(api) = api() else { return 0 };
    let mut marks = Marks::new();
    let (frame, ticked) = submitting().present(number, &mut marks);
    for &(frame, kind) in marks.as_slice() {
        mark(api, frame, kind);
    }
    if ticked { &OF_A_TICK } else { &OF_THEIR_OWN }.fetch_add(1, Relaxed);
    PRESENTING.store(frame, Relaxed);
    frame
}

/// The present [`present_begin`] opened has been made.
pub(crate) fn present_end(frame: u64) {
    PRESENTING.store(0, Relaxed);
    if frame != 0
        && let Some(api) = api()
    {
        mark(api, frame, Kind::PresentEnd);
    }
}

/// The log's line of what was counted since the last, while the mode is on.
pub(crate) fn line() {
    if !ACTIVE.load(Relaxed) {
        return;
    }
    let sleeps = SLEEPS.swap(0, Relaxed);
    let slept = SLEPT_US.swap(0, Relaxed);
    tracing::debug!(
        "Reflex since the last line: {} sleeps before a game tick, {:.1} ms on average, the longest {:.1} ms; presents with a tick's frame number {} and with one of their own {}; built frames the render thread did not begin {} and posted ones the submit thread did not {}; calls refused {}",
        sleeps,
        slept as f64 / 1e3 / sleeps.max(1) as f64,
        LONGEST_US.swap(0, Relaxed) as f64 / 1e3,
        OF_A_TICK.swap(0, Relaxed),
        OF_THEIR_OWN.swap(0, Relaxed),
        NOT_BEGUN.swap(0, Relaxed),
        NOT_RUN.swap(0, Relaxed),
        REFUSED.swap(0, Relaxed),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every number's markers, in the order given.
    fn script(steps: &[&str]) -> Vec<(u64, Kind)> {
        let mut s = Submitting::default();
        let mut next = 100;
        let mut out = Vec::new();
        let mut new = || {
            next += 1;
            next
        };
        for step in steps {
            let mut marks = Marks::new();
            match *step {
                "tick" => {
                    let f = new();
                    out.push((f, Kind::SimulationStart));
                    out.push((f, Kind::SimulationEnd));
                    s.posted.push_back((f, true));
                }
                "own" => s.posted.push_back((new(), false)),
                "origin" => s.origin(&mut new),
                "flip" => s.submit_start(&mut marks),
                "present" => {
                    let (f, _) = s.present(&mut new, &mut marks);
                    out.extend_from_slice(marks.as_slice());
                    out.push((f, Kind::PresentEnd));
                    continue;
                }
                other => panic!("{other}"),
            }
            out.extend_from_slice(marks.as_slice());
        }
        out
    }

    /// Each number that reaches a present has its six markers once, in
    /// order; one that does not has only a simulation.
    fn balanced(marks: &[(u64, Kind)]) {
        use Kind::*;
        let mut frames: Vec<u64> = marks.iter().map(|m| m.0).collect();
        frames.dedup();
        frames.sort_unstable();
        frames.dedup();
        for f in frames {
            let kinds: Vec<Kind> = marks.iter().filter(|m| m.0 == f).map(|m| m.1).collect();
            let full = [SimulationStart, SimulationEnd, SubmitStart, SubmitEnd, PresentStart, PresentEnd];
            assert!(
                kinds == full || kinds == [SimulationStart, SimulationEnd],
                "frame {f}: {kinds:?}"
            );
        }
    }

    #[test]
    fn the_submission_begins_after_the_flip_wait_not_at_the_origin() {
        use Kind::*;
        let marks = script(&["tick", "origin", "flip", "present"]);
        assert_eq!(
            marks,
            [
                (101, SimulationStart),
                (101, SimulationEnd),
                (101, SubmitStart),
                (101, SubmitEnd),
                (101, PresentStart),
                (101, PresentEnd)
            ]
        );
        // Nothing is marked at the origin event itself.
        assert_eq!(script(&["tick", "origin"]).len(), 2);
        // The flip's sleep falls between the origin and the flip's return,
        // outside the submission.
        let at_origin = script(&["tick", "origin"]);
        let at_flip = script(&["tick", "origin", "flip"]);
        assert_eq!(at_flip[at_origin.len()..], [(101, SubmitStart)]);
    }

    #[test]
    fn a_second_flip_wait_or_one_outside_a_frame_marks_nothing() {
        let marks = script(&["tick", "origin", "flip", "flip", "present", "flip", "flip"]);
        assert_eq!(marks.iter().filter(|m| m.1 == Kind::SubmitStart).count(), 1);
        balanced(&marks);
        // A flip wait before any origin event makes no number.
        assert!(script(&["flip"]).is_empty());
    }

    #[test]
    fn without_a_flip_wait_the_submission_begins_at_the_present() {
        let marks = script(&["tick", "origin", "present", "tick", "origin", "present"]);
        balanced(&marks);
        assert_eq!(marks.len(), 12);
    }

    #[test]
    fn frames_no_tick_simulated_carry_a_whole_sequence() {
        // The loading screen (posted with no tick), an origin with nothing
        // posted, a present with no origin, and ticks around them.
        for steps in [
            &["own", "origin", "flip", "present"][..],
            &["origin", "flip", "present"],
            &["origin", "present"],
            &["present"],
            &["tick", "origin", "flip", "present", "own", "origin", "flip", "present", "tick", "origin", "present"],
            &["tick", "tick", "origin", "flip", "present", "present"],
        ] {
            let marks = script(steps);
            balanced(&marks);
            let presents = steps.iter().filter(|s| **s == "present").count();
            assert_eq!(marks.iter().filter(|m| m.1 == Kind::PresentStart).count(), presents, "{steps:?}");
            for &(f, kind) in &marks {
                if matches!(kind, Kind::SubmitStart | Kind::PresentStart) {
                    let sim = marks.iter().position(|&m| m == (f, Kind::SimulationStart));
                    let at = marks.iter().position(|&m| m == (f, kind));
                    assert!(sim < at, "{steps:?}: frame {f} {kind:?} before its simulation");
                }
            }
        }
    }

    #[test]
    fn a_tick_that_builds_no_frame_has_only_its_simulation() {
        let marks = script(&["tick", "tick", "origin", "flip", "present"]);
        balanced(&marks);
        // The first tick's number reached the present: posted frames are
        // taken oldest first.
        assert!(marks.contains(&(101, Kind::PresentStart)));
        assert!(!marks.contains(&(102, Kind::SubmitStart)));
    }

    #[test]
    fn reflex_off_under_streamline_neither_sleeps_nor_marks() {
        let (off, on, boost) = (Mode::Off as u8, Mode::On as u8, Mode::Boost as u8);
        // Streamline (or NVAPI) took the mode: only on and boost leave
        // anything to do.
        assert!(!active_after(off, true));
        assert!(active_after(on, true));
        assert!(active_after(boost, true));
        // Refused: nothing, whatever was asked.
        for wanted in [off, on, boost] {
            assert!(!active_after(wanted, false));
        }
    }

    #[test]
    fn the_mode_is_given_again_for_a_new_limit_only_while_on() {
        let (off, on) = (Mode::Off as u8, Mode::On as u8);
        assert!(stale(NONE, off, 0, 0));
        assert!(stale(off, on, 0, 0));
        assert!(!stale(on, on, 16_667, 16_667));
        assert!(stale(on, on, 16_667, 8_333));
        assert!(!stale(off, off, 16_667, 8_333));
    }

    #[test]
    fn the_frame_limit_is_the_pacers_interval_unless_switched_off() {
        assert_eq!(limit_us(Duration::from_micros(16_667), true), 16_667);
        assert_eq!(limit_us(Duration::from_micros(25_000), true), 25_000);
        assert_eq!(limit_us(Duration::from_micros(16_667), false), 0);
        assert_eq!(limit_us(Duration::from_secs(1 << 40), true), u32::MAX);
        for asked in [None, Some(""), Some("1"), Some("on")] {
            assert!(default_on(asked));
        }
        for asked in ["0", "off", "FALSE", " no "] {
            assert!(!default_on(Some(asked)));
        }
    }
}
