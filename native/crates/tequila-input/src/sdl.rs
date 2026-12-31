//! All pads through SDL3's gamepad API, if there is an `SDL3.dll`: Xbox pads, Switch, 8BitDo, Stadia and generic ones, with their motors and the
//! buttons no Xbox pad has. Looked for in `LARP_SDL_PATH`'s folder, beside the program and in the folder above. Without it the pads come from
//! [`crate::xinput`], [`crate::generic`] and [`crate::stadia`]. (Darner's `gameinput/sdl.rs`, GPL-3.0-or-later.)
//!
//! One thread owns SDL: every [`TICK`] (more seldom while it has no pad: [`pads::period`]) it updates the pads, opens those that came and closes those that went, writes what each reads into a
//! snapshot, and turns the motors. The game's thread only reads the snapshot. SDL's video part is not started, so it shows no window.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::{Acquire, Release}};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
};

use crate::feedback::Motors;
use crate::pad_camera::{self, Bind, PadConnection};
use crate::pad::{
    A, B, CREATE, DOWN, GUIDE, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, MISC, PADDLE_L1, PADDLE_L2, PADDLE_R1, PADDLE_R2, PADS, PadState, RIGHT,
    RIGHT_SHOULDER, RIGHT_STICK, TOUCHPAD, UP, VIEW, X, Y,
};
use crate::pads;
use crate::playstation;
use crate::xbox_led::{self, Rgb};

/// `SDL_GamepadType`s of the PlayStation pads whose Back is Create/Share
/// (PS4, PS5): [`CREATE`] there, the touchpad is Select.
const SDL_GAMEPAD_TYPE_PS4: c_int = 5;
const SDL_GAMEPAD_TYPE_PS5: c_int = 6;

fn create_back(kind: c_int) -> bool {
    matches!(kind, SDL_GAMEPAD_TYPE_PS4 | SDL_GAMEPAD_TYPE_PS5)
}

/// The bits of one reading: on PlayStation pads Back is Create, which
/// `crate::create_tap` makes a View when pressed alone, or this at once with
/// `LARP_PS_CREATE_SELECT=1`; the touchpad click also sets its bit.
fn pad_bits(buttons: u32, back: bool, touchpad: bool, sony: bool) -> u32 {
    let mut bits = buttons;
    if touchpad {
        bits |= VIEW | TOUCHPAD;
    }
    if back {
        if sony {
            bits |= CREATE;
            if create_is_select() {
                bits |= VIEW;
            }
        } else {
            bits |= VIEW;
        }
    }
    bits
}

/// Whether Create gives the game's View at once (`LARP_PS_CREATE_SELECT=1`).
fn create_is_select() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("LARP_PS_CREATE_SELECT").is_ok_and(|v| v.trim() == "1"));
    *ON
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The thread's period while it has a pad: a snapshot is at most this much older than SDL's state.
const TICK: Duration = Duration::from_millis(1);
/// SDL runs a rumble for a duration; the title, as XInput, sets a speed
/// that holds until the next. A speed is sent for this long and sent again
/// after [`RUMBLE_RESEND`] (SDL then only moves its end), so it holds until
/// the title changes it, and ends by itself should this thread stop.
const RUMBLE_HOLD_MS: u32 = 2000;
const RUMBLE_RESEND: Duration = Duration::from_secs(1);
const SDL_INIT_GAMEPAD: u32 = 0x2000;

/// `SDL_GamepadButton` by position (south: Xbox A, PlayStation cross), and
/// our bit for it. Touchpad click (20) maps to `VIEW` alongside Back (4),
/// matching native PlayStation HID ([`playstation`]). Guide, misc and
/// the four paddles are read as ours ([`crate::pad::EXTRA`]), for the
/// controller bindings only: never given to the title.
const BUTTONS: [(c_int, u32); 19] = [
    (0, A), // south
    (1, B), // east
    (2, X), // west
    (3, Y), // north
    (6, MENU), // start
    (7, LEFT_STICK),
    (8, RIGHT_STICK),
    (9, LEFT_SHOULDER),
    (10, RIGHT_SHOULDER),
    (11, UP),
    (12, DOWN),
    (13, LEFT),
    (14, RIGHT),
    (5, GUIDE),
    // SDL_GAMEPAD_BUTTON_MISC1: Xbox Series Share, DualSense mute, Switch capture.
    (15, MISC),
    // SDL_GAMEPAD_BUTTON_RIGHT_PADDLE1, LEFT_PADDLE1, RIGHT_PADDLE2, LEFT_PADDLE2.
    (16, PADDLE_R1),
    (17, PADDLE_L1),
    (18, PADDLE_R2),
    (19, PADDLE_L2),
];
/// Back (Xbox View, PlayStation Create) and the touchpad click: [`pad_bits`].
const BACK: c_int = 4;
const TOUCHPAD_CLICK: c_int = 20;
/// `SDL_GamepadAxis`: left x and y, right x and y, left and right trigger.
const AXES: usize = 6;

/// SDL's hints for a process that is not SDL's app, set before it starts
/// (`SDL_hints.h`).
const HINTS: [(&CStr, &CStr); 3] = [
    // SDL would set the system timer to 1 ms for the process: the title's
    // timing would then differ with SDL3.dll there or not.
    (c"SDL_TIMER_RESOLUTION", c"0"),
    // SDL would turn SIGINT and SIGTERM into a quit event nobody here reads
    // (documented for POSIX; set wherever).
    (c"SDL_NO_SIGNAL_HANDLERS", c"1"),
    // The pads are read whatever window has focus, as XInput reads them;
    // focus is the layer's to judge (the keyboard's).
    (c"SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", c"1"),
];

/// With our own PlayStation reader on: SDL's own drivers for the DualShock 4
/// and DualSense stay off and SDL ignores official Sony VID/PIDs so it does not
/// fall back to rumble-less DirectInput/Windows Joystick enumeration on Windows
/// (matching Classic `gameinput/sdl.rs`). Our own HID reader keeps their
/// rumble, adaptive triggers, light bar and haptics.
const PLAYSTATION_HINTS: [(&CStr, &CStr); 3] = [
    (c"SDL_JOYSTICK_HIDAPI_PS4", c"0"),
    (c"SDL_JOYSTICK_HIDAPI_PS5", c"0"),
    (
        c"SDL_GAMECONTROLLER_IGNORE_DEVICES",
        c"0x054C/0x05C4,0x054C/0x09CC,0x054C/0x0BA0,0x054C/0x0CE6,0x054C/0x0DF2",
    ),
];

// LMB v0.9.0 gameinput/sdl.rs (GPL-3.0-or-later). Steam Input's virtual
// Xbox pad cannot report the grips. Ask SDL for its native drivers only
// while the Steam Grip shortcut is selected.
const STEAM_HINTS: [&CStr; 3] = [
    c"SDL_JOYSTICK_HIDAPI_STEAM",
    c"SDL_JOYSTICK_HIDAPI_STEAMDECK",
    c"SDL_JOYSTICK_HIDAPI_STEAM_HORI",
];

fn steam_pad(vendor: u16, kind: c_int) -> bool {
    const SDL_GAMEPAD_TYPE_STEAM: c_int = 12;
    vendor == 0x28de || kind == SDL_GAMEPAD_TYPE_STEAM
}

/// Whether we read the DualSense and DualShock 4 ourselves ([`playstation`]): then SDL leaves them out. `LARP_DS_SDL=1` leaves them to SDL,
/// without what only we give them (adaptive triggers, haptics); `LARP_DUALSENSE=native` wins over it.
fn native_playstation() -> bool {
    static OURS: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| prefer_hid(playstation::mode(), std::env::var("LARP_DS_SDL").is_ok_and(|v| v.trim() == "1")));
    *OURS
}

/// An explicit Native preference takes precedence over an inherited
/// LARP_DS_SDL=1. Otherwise keep SDL and disabled-reader overrides.
fn prefer_hid(mode: playstation::Mode, sdl_requested: bool) -> bool {
    use playstation::Mode;
    match mode {
        Mode::Native => true,
        Mode::Off => false,
        Mode::Auto | Mode::Both => !sdl_requested,
    }
}


type Gamepad = *mut c_void;
type SetLed = unsafe extern "C" fn(Gamepad, u8, u8, u8) -> bool;
type Properties = unsafe extern "C" fn(Gamepad) -> u32;
type BooleanProperty = unsafe extern "C" fn(u32, *const c_char, bool) -> bool;
type Export = unsafe extern "system" fn() -> isize;

/// `SDL_GUID`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Guid([u8; 16]);

/// The vendor and product of the device itself, as SDL writes them in its GUID (little-endian, at bytes 4 and 8).
fn device_ids(guid: Guid) -> (u16, u16) {
    let word = |at: usize| u16::from_le_bytes([guid.0[at], guid.0[at + 1]]);
    (word(4), word(8))
}

/// Steam Input's virtual pad (28DE:11FF). For it `SDL_GetGamepad{Vendor,Product,Type}ForID` answer with the pad behind it (054C for a
/// DualShock 4), which our own reader cannot open: Steam hides it, or with Steam Link it is not on this PC at all.
fn steam_virtual((vendor, product): (u16, u16)) -> bool {
    vendor == 0x28de && product == 0x11ff
}

/// The SDL functions used, with their signatures from SDL 3.4's headers.
macro_rules! api {
    ($($field:ident: $name:literal => $ty:ty,)*) => {
        struct Api {
            sensor: Option<SensorApi>,
            set_led: Option<SetLed>,
            properties: Option<Properties>,
            boolean: Option<BooleanProperty>,
            $($field: $ty,)*
        }

        impl Api {
            fn bind(find: impl Fn(&CStr) -> Result<Export, String>) -> Result<Api, String> {
                Ok(Api {
                    sensor: SensorApi::bind(&find),
                    // SAFETY: optional SDL3 exports, with SDL_gamepad.h and SDL_properties.h signatures.
                    set_led: find(c"SDL_SetGamepadLED").ok().map(|f| unsafe { std::mem::transmute::<Export, SetLed>(f) }),
                    properties: find(c"SDL_GetGamepadProperties").ok().map(|f| unsafe { std::mem::transmute::<Export, Properties>(f) }),
                    boolean: find(c"SDL_GetBooleanProperty").ok().map(|f| unsafe { std::mem::transmute::<Export, BooleanProperty>(f) }),
                    $($field: {
                        let f = find($name)?;
                        // SAFETY: SDL's export of that name, of that signature.
                        unsafe { std::mem::transmute::<Export, $ty>(f) }
                    },)*
                })
            }
        }
    };
}

api! {
    get_version: c"SDL_GetVersion" => unsafe extern "C" fn() -> c_int,
    set_main_ready: c"SDL_SetMainReady" => unsafe extern "C" fn(),
    set_hint: c"SDL_SetHint" => unsafe extern "C" fn(*const c_char, *const c_char) -> bool,
    reset_hint: c"SDL_ResetHint" => unsafe extern "C" fn(*const c_char) -> bool,
    init: c"SDL_Init" => unsafe extern "C" fn(u32) -> bool,
    quit: c"SDL_Quit" => unsafe extern "C" fn(),
    get_error: c"SDL_GetError" => unsafe extern "C" fn() -> *const c_char,
    free: c"SDL_free" => unsafe extern "C" fn(*mut c_void),
    set_joystick_events_enabled: c"SDL_SetJoystickEventsEnabled" => unsafe extern "C" fn(bool),
    set_gamepad_events_enabled: c"SDL_SetGamepadEventsEnabled" => unsafe extern "C" fn(bool),
    update_gamepads: c"SDL_UpdateGamepads" => unsafe extern "C" fn(),
    get_gamepads: c"SDL_GetGamepads" => unsafe extern "C" fn(*mut c_int) -> *mut u32,
    open_gamepad: c"SDL_OpenGamepad" => unsafe extern "C" fn(u32) -> Gamepad,
    close_gamepad: c"SDL_CloseGamepad" => unsafe extern "C" fn(Gamepad),
    gamepad_connected: c"SDL_GamepadConnected" => unsafe extern "C" fn(Gamepad) -> bool,
    get_gamepad_name: c"SDL_GetGamepadName" => unsafe extern "C" fn(Gamepad) -> *const c_char,
    get_gamepad_button: c"SDL_GetGamepadButton" => unsafe extern "C" fn(Gamepad, c_int) -> bool,
    get_gamepad_axis: c"SDL_GetGamepadAxis" => unsafe extern "C" fn(Gamepad, c_int) -> i16,
    rumble_gamepad: c"SDL_RumbleGamepad" => unsafe extern "C" fn(Gamepad, u16, u16, u32) -> bool,
    get_gamepad_type_for_id: c"SDL_GetGamepadTypeForID" => unsafe extern "C" fn(u32) -> c_int,
    get_gamepad_vendor_for_id: c"SDL_GetGamepadVendorForID" => unsafe extern "C" fn(u32) -> u16,
    get_gamepad_product_for_id: c"SDL_GetGamepadProductForID" => unsafe extern "C" fn(u32) -> u16,
    get_gamepad_guid_for_id: c"SDL_GetGamepadGUIDForID" => unsafe extern "C" fn(u32) -> Guid,
}

/// Why a pad SDL lists is left out, if it is: F1 > Controls' STADIA
/// CONTROLLER (`LARP_HID_PADS=0`) and OTHER CONTROLLERS
/// (`LARP_GENERIC_PADS=0`), as where XInput reads the pads
/// ([`crate::stadia`], [`crate::generic`]). `kind` is SDL's `SDL_GamepadType`:
/// 2 and 3 the Xbox pads, 4 to 6 the PlayStation ones; any other is an
/// other controller. A PlayStation pad without a vendor can be the one that our own
/// reader has open (`sony_open`). A paired pad that sleeps is listed by Windows too, but not
/// open: nobody else reads this one then.
#[cfg(test)]
fn left_out(kind: c_int, vendor: u16, product: u16, generic: bool, stadia: bool, playstation: bool) -> Option<&'static str> {
    left_out_with(kind, vendor, product, generic, stadia, playstation, false)
}

fn left_out_with(
    kind: c_int,
    vendor: u16,
    product: u16,
    generic: bool,
    stadia: bool,
    playstation: bool,
    sony_open: bool,
) -> Option<&'static str> {
    if playstation
        && (playstation::Sony::of(vendor, product).is_some()
            || (vendor == 0 && create_back(kind) && sony_open))
    {
        return Some("read by our own PlayStation reader");
    }
    if crate::stadia::is_stadia_ids(vendor, product) {
        return (!stadia).then_some("LARP_HID_PADS=0");
    }
    (!generic && !(2..=6).contains(&kind)).then_some("LARP_GENERIC_PADS=0")
}

impl Api {
    /// The first `SDL3.dll` there is ([`self`]), and its path.
    fn load() -> Result<(Api, PathBuf), String> {
        let named = std::env::var_os("LARP_SDL_PATH").filter(|p| !p.is_empty()).map(PathBuf::from);
        let exe = std::env::current_exe().unwrap_or_default();
        let beside = exe.ancestors().skip(1).take(2).map(PathBuf::from);
        let path = named.into_iter().chain(beside).map(|folder| folder.join("SDL3.dll")).find(|path| path.is_file());
        let path = path.ok_or("there is no SDL3.dll beside the program")?;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: a terminated path.
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        if module.is_null() {
            return Err(format!("{} was not loaded: {}", path.display(), std::io::Error::last_os_error()));
        }
        let api = Api::bind(|name| {
            // SAFETY: a loaded module and a terminated name.
            unsafe { GetProcAddress(module, name.as_ptr().cast()) }
                .ok_or_else(|| format!("{} has no {}", path.display(), name.to_string_lossy()))
        })?;
        Ok((api, path))
    }

    fn led(&self, pad: Gamepad) -> Option<SetLed> {
        let set = self.set_led?;
        if let (Some(properties), Some(get)) = (self.properties, self.boolean) {
            // SAFETY: pad is open on the owning SDL thread.
            unsafe {
                let props = properties(pad);
                if props != 0
                    && !get(props, c"SDL.joystick.cap.rgb_led".as_ptr(), false)
                    && !get(props, c"SDL.joystick.cap.mono_led".as_ptr(), false)
                {
                    return None;
                }
            }
        }
        Some(set)
    }


    /// SDL's message for the last error on this thread.
    fn error(&self) -> String {
        // SAFETY: SDL's own string, valid until its next call on this thread.
        unsafe { text((self.get_error)()) }
    }

    /// The pads SDL lists now, in the order they connected; `None` when SDL
    /// fails to say.
    fn gamepads(&self) -> Option<Vec<u32>> {
        let mut count = 0;
        // SAFETY: room for the count.
        let list = unsafe { (self.get_gamepads)(&mut count) };
        if list.is_null() {
            return None;
        }
        // SAFETY: SDL's array of `count` ids, freed with SDL_free.
        let ids = unsafe { std::slice::from_raw_parts(list, count.max(0) as usize) }.to_vec();
        // SAFETY: as above.
        unsafe { (self.free)(list.cast()) };
        Some(ids)
    }
}

/// A C string of SDL's, or "" for none.
///
/// # Safety
/// `s` is null or a terminated string.
unsafe fn text(s: *const c_char) -> String {
    if s.is_null() {
        String::new()
    } else {
        // SAFETY: the caller's.
        unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned()
    }
}

// SDL 3.2+ public ABI. Optional as a group: an older/incomplete library
// must never knock out buttons, sticks or rumble just because gyro is absent.
#[derive(Clone, Copy)]
struct SensorApi {
    set: unsafe extern "C" fn(Gamepad, c_int, bool) -> bool,
    event: unsafe extern "C" fn(u32, bool),
    peep: unsafe extern "C" fn(*mut Event, c_int, c_int, u32, u32) -> c_int,
    ticks: unsafe extern "C" fn() -> u64,
    touch: Option<unsafe extern "C" fn(Gamepad,c_int,c_int,*mut bool,*mut f32,*mut f32,*mut f32)->bool>,
}

impl SensorApi {
    fn bind(find: &impl Fn(&CStr) -> Result<Export, String>) -> Option<Self> {
        // SAFETY: these are the signatures of the named SDL exports.
        unsafe { Some(Self {
            set: std::mem::transmute::<Export, unsafe extern "C" fn(Gamepad,c_int,bool)->bool>(find(c"SDL_SetGamepadSensorEnabled").ok()?),
            event: std::mem::transmute::<Export, unsafe extern "C" fn(u32,bool)>(find(c"SDL_SetEventEnabled").ok()?),
            peep: std::mem::transmute::<Export, unsafe extern "C" fn(*mut Event,c_int,c_int,u32,u32)->c_int>(find(c"SDL_PeepEvents").ok()?),
            ticks: std::mem::transmute::<Export, unsafe extern "C" fn()->u64>(find(c"SDL_GetTicksNS").ok()?),
            touch: find(c"SDL_GetGamepadTouchpadFinger").ok().map(|f| std::mem::transmute::<Export, unsafe extern "C" fn(Gamepad,c_int,c_int,*mut bool,*mut f32,*mut f32,*mut f32)->bool>(f)),
        }) }
    }
}

const SENSOR_EVENT: u32 = 0x659;
const ACCEL: c_int = 1;
const GYRO: c_int = 2;
#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct Event([u8; 128]); // SDL_Event, not merely SDL_GamepadSensorEvent

impl Event {
    fn parse(&self, now: Instant, ticks: u64) -> Option<(u32, c_int, Instant, [f32;3])> {
        let u32_at = |i| u32::from_ne_bytes(self.0[i..i+4].try_into().unwrap());
        let timestamp = u64::from_ne_bytes(self.0[8..16].try_into().unwrap());
        if u32_at(0) != SENSOR_EVENT || timestamp == 0 { return None; }
        let age = Duration::from_nanos(ticks.checked_sub(timestamp)?);
        if age > Duration::from_millis(50) { return None; }
        Some((u32_at(16), u32_at(20) as c_int, now.checked_sub(age)?,
            std::array::from_fn(|i| f32::from_bits(u32_at(24 + 4*i)))))
    }
}

/// Between SDL's thread and the others.
struct Shared {
    pads: Mutex<[Option<(PadState, PadConnection)>; PADS]>,
    sensor: Mutex<Option<(u64, Option<crate::gyro::Sample>)>>,
    /// The motors asked for last, by place, until the thread has told the pad.
    rumble: Mutex<[Option<Motors>; PADS]>,
    /// SDL runs: the pads are its.
    active: AtomicBool,
}

static SHARED: Shared = Shared { sensor: Mutex::new(None), pads: Mutex::new([None; PADS]), rumble: Mutex::new([None; PADS]), active: AtomicBool::new(false) };

/// Whether the pads are read here.
pub(crate) fn active() -> bool {
    SHARED.active.load(Acquire)
}

/// What the pads read now, by their places.
pub(crate) fn pads() -> [Option<(PadState, PadConnection)>; PADS] {
    *lock(&SHARED.pads)
}

/// This identity comes from the running SDL pad connection, not its slot number.
pub(crate) fn motion() -> Option<(u64, Option<crate::gyro::Sample>)> {
    *lock(&SHARED.sensor)
}

/// Leaves the motors of a place for the thread, which owns SDL.
pub(crate) fn rumble(place: usize, motors: Motors) {
    lock(&SHARED.rumble)[place] = Some(motors);
}

/// Waits a quarter of a second at most until the pads were told what [`rumble`] left.
pub(crate) fn told() {
    let until = Instant::now() + Duration::from_millis(250);
    while active() && lock(&SHARED.rumble).iter().any(Option::is_some) && Instant::now() < until {
        std::thread::sleep(TICK);
    }
}

/// SDL loaded, its hints set and its gamepads started.
fn sdl(steam: bool) -> Result<(Api, String), String> {
    let (api, path) = Api::load()?;
    // SAFETY: SDL's functions, called on the one thread that calls SDL, with
    // terminated strings.
    unsafe {
        // SDL_Init refuses a process whose entry point is not SDL's without it.
        (api.set_main_ready)();
        for (name, value) in HINTS {
            (api.set_hint)(name.as_ptr(), value.as_ptr());
        }
        if steam {
            api.steam_grips(true);
        }
        if native_playstation() {
            for (name, value) in PLAYSTATION_HINTS {
                (api.set_hint)(name.as_ptr(), value.as_ptr());
            }
        }
        if !(api.init)(SDL_INIT_GAMEPAD) {
            let why = api.error();
            (api.quit)();
            return Err(format!("SDL's gamepads did not start: {why}"));
        }
        // Nothing reads SDL's events here: the state is read from the pads.
        (api.set_joystick_events_enabled)(false);
        (api.set_gamepad_events_enabled)(false);
    }
    // SAFETY: as above.
    let version = unsafe { (api.get_version)() };
    let what = format!(
        "SDL {}.{}.{} ({})",
        version / 1_000_000,
        version / 1000 % 1000,
        version % 1000,
        path.display()
    );
    Ok((api, what))
}

impl Api {
    fn steam_grips(&self, enabled: bool) {
        for name in STEAM_HINTS {
            // SAFETY: SDL's owning thread, static terminated strings. Normal
            // hint priority leaves the player's environment overrides intact.
            let changed = unsafe {
                if enabled {
                    (self.set_hint)(name.as_ptr(), c"1".as_ptr())
                } else {
                    (self.reset_hint)(name.as_ptr())
                }
            };
            if !changed {
                tracing::warn!(?name, enabled, "pads: SDL refused the Steam Grip hint");
            }
        }
    }
}

/// A pad SDL opened, in a slot.
struct Pad {
    id: u32,
    gamepad: Gamepad,
    name: String,
    /// A PlayStation pad: its Back is Create ([`create_back`]).
    sony: bool,
    /// An official Sony VID/PID pad handled by SDL (`LARP_DS_SDL=1` or `LARP_DUALSENSE=0`);
    /// third-party PS4-layout pads must not silence our native Sony HID reader.
    native_sony: bool,
    connection: PadConnection,
    raw: Raw,
    /// How its light is set, if it has one that can be.
    led: Option<SetLed>,
    sent_led: Option<(Rgb, Instant)>,
    focus_resync: xbox_led::FocusResync,
    /// The speeds being held, and when they were last sent.
    rumble: Option<((u16, u16), Instant)>,
}

fn led_due(last: Option<(Rgb, Instant)>, rgb: Rgb, now: Instant) -> bool {
    last.is_none_or(|(old, sent)| old != rgb && now.duration_since(sent) >= xbox_led::PERIOD)
}

impl Pad {
    fn update_led(&mut self) {
        let Some(set) = self.led else { return };
        let Some(rgb @ [r, g, b]) = xbox_led::desired_color(self.sony) else {
            return;
        };
        let now = Instant::now();
        let force = self
            .focus_resync
            .take_due(xbox_led::focus_resync_gen(), now);
        if !force {
            if self.sent_led.is_some_and(|(old, _)| old == rgb) {
                return;
            }
            if !led_due(self.sent_led, rgb, now) {
                return;
            }
        }
        // SAFETY: SDL owns this open pad until close on this same thread.
        if unsafe { set(self.gamepad, r, g, b) } {
            self.sent_led = Some((rgb, now));
        } else {
            // Unsupported firmware: retry only on a new connection.
            self.led = None;
        }
    }

    fn close(&self, api: &Api) {
        // SAFETY: the slot is removed immediately after this call.
        unsafe {
            if self.sent_led.is_some()
                && let Some(set) = api.set_led
            {
                let [r, g, b] = xbox_led::WHITE;
                set(self.gamepad, r, g, b);
            }
            (api.close_gamepad)(self.gamepad);
        }
    }
}

/// A pad's state as SDL gives it: our button bits, the axes.
#[derive(Clone, Copy, Default, PartialEq)]
struct Raw {
    buttons: u32,
    axes: [i16; AXES],
}

fn buttons_from(mut pressed: impl FnMut(c_int) -> bool) -> u32 {
    BUTTONS
        .iter()
        .filter(|&&(button, _)| pressed(button))
        .fold(0, |all, (_, bit)| all | bit)
}

impl Raw {
    fn read(api: &Api, gamepad: Gamepad, sony: bool) -> Raw {
        // SAFETY: an open gamepad and SDL's button and axis numbers.
        unsafe {
            let down = |button| (api.get_gamepad_button)(gamepad, button);
            Raw {
                buttons: pad_bits(buttons_from(down), down(BACK), down(TOUCHPAD_CLICK), sony),
                axes: std::array::from_fn(|axis| (api.get_gamepad_axis)(gamepad, axis as c_int)),
            }
        }
    }

    /// Raw values, no dead zone, as XInput's: sticks -1
    /// to 1 with up positive (SDL's y is positive down), triggers 0 to 1.
    fn state(&self) -> PadState {
        let [
            left_x,
            left_y,
            right_x,
            right_y,
            left_trigger,
            right_trigger,
        ] = self.axes.map(f32::from);
        let stick = |v: f32| (v / 32767.0).clamp(-1.0, 1.0);
        let trigger = |v: f32| (v / 32767.0).clamp(0.0, 1.0);
        PadState {
            buttons: self.buttons,
            left_trigger: trigger(left_trigger),
            right_trigger: trigger(right_trigger),
            left_x: stick(left_x),
            left_y: stick(-left_y),
            right_x: stick(right_x),
            right_y: stick(-right_y),
        }
    }
}

/// What it goes by which pads are left out. They are decided anew when it changes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Decided {
    /// [`pads::generation`]: F1's OTHER CONTROLLERS and STADIA CONTROLLER.
    generation: u64,
    /// Our own reader has a PlayStation pad open.
    sony_open: bool,
}

impl Decided {
    fn now() -> Self {
        Self { generation: pads::generation(), sony_open: playstation::connected() }
    }
}

/// What the thread keeps across ticks.
struct Thread {
    api: Api,
    steam: bool,
    shared: &'static Shared,
    pads: [Option<Pad>; PADS],
    /// Pads SDL did not open, not tried again while it lists them.
    refused: Vec<u32>,
    /// What `refused` was decided by.
    decided: Decided,
    /// SDL refused a rumble (said once).
    rumble_refused: bool,
    sensor_owner: Option<(u32,bool)>,
    accel: Option<(Instant, [f32; 3])>,
}

/// Starts SDL and, if that goes well, serves its pads on this thread for as long as the program runs. Else why not.
pub(crate) fn run() -> String {
    let steam = pad_camera::binding() == Bind::SteamGrip;
    let (api, what) = match sdl(steam) {
        Ok(started) => started,
        Err(why) => return why,
    };
    let mut thread = Thread {
        api,
        steam,
        shared: &SHARED,
        pads: [const { None }; PADS],
        refused: Vec::new(),
        decided: Decided::now(),
        rumble_refused: false,
        sensor_owner: None,
        accel: None,
    };
    // The first frame that asks sees the pads there are.
    thread.tick();
    SHARED.active.store(true, Release);
    tracing::info!("pads: read by {what}");
    loop {
        std::thread::sleep(pads::period(TICK, thread.pads.iter().any(Option::is_some)));
        thread.tick();
    }
}

impl Thread {
    fn tick(&mut self) {
        pump();
        let steam = pad_camera::binding() == Bind::SteamGrip;
        if steam != self.steam {
            self.api.steam_grips(steam);
            self.steam = steam;
        }
        // SAFETY: SDL's call, on its thread.
        unsafe { (self.api.update_gamepads)() };
        self.plug();
        self.read();
        self.motion();
        self.rumble();
        for pad in self.pads.iter_mut().flatten() {
            pad.update_led();
        }
    }

    /// Closes the pads that went, opens those that came.
    fn plug(&mut self) {
        let Some(listed) = self.api.gamepads() else {
            return;
        };
        let now = Decided::now();
        let redecide = now != self.decided;
        if redecide {
            self.decided = now;
            self.refused.clear();
        }
        for slot in 0..PADS {
            let Some(pad) = &self.pads[slot] else {
                continue;
            };
            // SAFETY: an open gamepad.
            let connected = listed.contains(&pad.id) && unsafe { (self.api.gamepad_connected)(pad.gamepad) };
            let dropped = if redecide && connected {
                let id = pad.id;
                // SAFETY: an id SDL listed; plain queries.
                let (kind, vendor, product) = unsafe {
                    (
                        (self.api.get_gamepad_type_for_id)(id),
                        (self.api.get_gamepad_vendor_for_id)(id),
                        (self.api.get_gamepad_product_for_id)(id),
                    )
                };
                // SAFETY: as above.
                let device = device_ids(unsafe { (self.api.get_gamepad_guid_for_id)(id) });
                left_out_with(
                    kind,
                    vendor,
                    product,
                    pads::generic(),
                    pads::stadia(),
                    native_playstation() && !steam_virtual(device),
                    self.decided.sony_open,
                )
            } else {
                None
            };
            if connected && dropped.is_none() {
                continue;
            }
            match dropped {
                Some(why) => {
                    tracing::info!(slot, "pads: let go ({why}): {}", pad.name);
                    self.refused.push(pad.id);
                }
                None => tracing::info!(slot, "pads: disconnected: {}", pad.name),
            }
            pad.close(&self.api);
            self.pads[slot] = None;
            xbox_led::note_sdl_pads(self.pads.iter().flatten().any(|pad| pad.native_sony));
            lock(&self.shared.pads)[slot] = None;
        }
        self.refused.retain(|id| listed.contains(id));
        for id in listed {
            if self.refused.contains(&id) || self.pads.iter().flatten().any(|p| p.id == id) {
                continue;
            }
            let Some(slot) = self.pads.iter().position(Option::is_none) else {
                return;
            };
            // SAFETY: an id SDL listed; plain queries.
            let (kind, vendor, product) = unsafe {
                (
                    (self.api.get_gamepad_type_for_id)(id),
                    (self.api.get_gamepad_vendor_for_id)(id),
                    (self.api.get_gamepad_product_for_id)(id),
                )
            };
            // SAFETY: an id SDL listed.
            let device = device_ids(unsafe { (self.api.get_gamepad_guid_for_id)(id) });
            if let Some(why) = left_out_with(
                kind,
                vendor,
                product,
                pads::generic(),
                pads::stadia(),
                native_playstation() && !steam_virtual(device),
                self.decided.sony_open,
            ) {
                tracing::info!(id, "pads: {vendor:04X}:{product:04X} left out ({why})");
                self.refused.push(id);
                continue;
            }
            // SAFETY: an id SDL listed.
            let gamepad = unsafe { (self.api.open_gamepad)(id) };
            if gamepad.is_null() {
                tracing::warn!(
                    id,
                    "pads: SDL did not open a pad, it is left out: {}",
                    self.api.error()
                );
                self.refused.push(id);
                continue;
            }
            // SAFETY: an open gamepad; its name or null.
            let name = unsafe { text((self.api.get_gamepad_name)(gamepad)) };
            tracing::info!(slot, "pads: connected: {name}");
            let sony = create_back(kind);
            let native_sony = !steam_virtual(device) && playstation::Sony::of(vendor, product).is_some();
            let raw = Raw::read(&self.api, gamepad, sony);
            let connection = PadConnection::Sdl { id, steam: steam_pad(vendor, kind) };
            self.pads[slot] = Some(Pad {
                connection,
                id,
                gamepad,
                name,
                sony,
                native_sony,
                raw,
                led: self.api.led(gamepad),
                sent_led: None,
                focus_resync: xbox_led::FocusResync::new(),
                rumble: None,
            });
            xbox_led::note_sdl_pads(self.pads.iter().flatten().any(|pad| pad.native_sony));
            lock(&self.shared.pads)[slot] = Some((raw.state(), connection));
        }
    }

    /// The open pads' states into the snapshot.
    fn read(&mut self) {
        let mut snapshot = lock(&self.shared.pads);
        for (pad, shown) in self.pads.iter_mut().zip(snapshot.iter_mut()) {
            let Some(pad) = pad else {
                continue;
            };
            let raw = Raw::read(&self.api, pad.gamepad, pad.sony);
            if raw != pad.raw {
                pad.raw = raw;
                *shown = Some((raw.state(), pad.connection));
            }
        }
    }

    // Only the first occupied SDL slot is the owner. Native HID selection in
    // frame.rs takes precedence and never reuses the SDL device's samples.
    fn motion(&mut self) {
        let want = crate::gyro::sensor_wanted();
        if !want && self.sensor_owner.is_none() { return; }
        let primary = self.pads.iter().flatten().next();
        let identity = primary.map(|pad| pad.id);
        let next = identity.filter(|_| want);
        let Some(api) = self.api.sensor else {
            *lock(&self.shared.sensor) = identity.map(|id| (u64::from(id), None));
            return;
        };
        if self.sensor_owner.map(|(id,_)|id) != next {
            if let Some((old,true)) = self.sensor_owner
                && let Some(p) = self.pads.iter().flatten().find(|p|p.id==old) {
                unsafe { (api.set)(p.gamepad,GYRO,false); (api.set)(p.gamepad,ACCEL,false); }
            }
            // Disabling this event flushes queued events of this type.
            unsafe { (api.event)(SENSOR_EVENT,false); }
            self.accel = None;
            *lock(&self.shared.sensor) = identity.map(|id| (u64::from(id), None));
            self.sensor_owner = primary.filter(|_| want).map(|p| {
                let on = unsafe {
                    let a = (api.set)(p.gamepad,ACCEL,true);
                    let g = a && (api.set)(p.gamepad,GYRO,true);
                    if a && !g { (api.set)(p.gamepad,ACCEL,false); }
                    if g { (api.event)(SENSOR_EVENT,true); }
                    g
                };
                (p.id,on)
            });
        }
        let Some((id, true)) = self.sensor_owner else {
            *lock(&self.shared.sensor) = identity.map(|id| (u64::from(id), None));
            return;
        };
        let Some(pad) = primary else { return; };
        // SDL's state includes capacitive pause, independent of clicked button.
        let touched = api.touch.is_some_and(|touch| (0..2).any(|finger| {
            let mut down = false;
            unsafe { touch(pad.gamepad,0,finger,&mut down,std::ptr::null_mut(),std::ptr::null_mut(),std::ptr::null_mut()) && down }
        }));
        let mut events = [Event([0;128]); 32];
        let mut latest = None;
        for _ in 0..8 {
            let n = unsafe { (api.peep)(events.as_mut_ptr(), 32, 2, SENSOR_EVENT, SENSOR_EVENT) }.clamp(0,32) as usize;
            let ticks = unsafe { (api.ticks)() };
            let now = Instant::now();
            for e in &events[..n] {
                let Some((which, kind, at, data)) = e.parse(now,ticks) else { continue };
                if which != id || !data.iter().all(|x|x.is_finite()) { continue; }
                if kind == ACCEL { self.accel = Some((at,data)); }
                if kind == GYRO && let Some((age,a)) = self.accel
                    && now.saturating_duration_since(age) < Duration::from_millis(50) {
                    latest = Some((at,data,a,touched));
                }
            }
            if n < events.len() { break; }
        }
        if let Some(sample) = latest {
            *lock(&self.shared.sensor) = Some((u64::from(id),Some(sample)));
        } else {
            // Allow a touch update to revoke accumulated motion even before
            // another gyroscope event arrives; it does not advance the timestamp.
            if let Some((_, Some(sample))) = lock(&self.shared.sensor).as_mut() {
                sample.3 = touched;
            }
        }
    }

    /// Sends the speeds the title asked for, and again those held (a request
    /// for an empty slot is dropped, as XInput's fails); 0, 0 stops.
    fn rumble(&mut self) {
        let asked = *lock(&self.shared.rumble);
        for (slot, pad) in self.pads.iter_mut().enumerate() {
            let Some(pad) = pad else {
                continue;
            };
            let held = pad
                .rumble
                .filter(|(_, sent)| sent.elapsed() >= RUMBLE_RESEND)
                .map(|(speeds, _)| speeds);
            let Some(speeds @ (low, high)) = asked[slot].map(Motors::speeds).or(held) else {
                continue;
            };
            let stop = speeds == (0, 0);
            // SAFETY: an open gamepad.
            let sent = unsafe {
                (self.api.rumble_gamepad)(
                    pad.gamepad,
                    low,
                    high,
                    if stop { 0 } else { RUMBLE_HOLD_MS },
                )
            };
            if !sent && !self.rumble_refused {
                self.rumble_refused = true;
                tracing::warn!(
                    slot,
                    "pads: SDL refused a rumble, the pad stays still: {}",
                    self.api.error()
                );
            }
            pad.rumble = (!stop).then(|| (speeds, Instant::now()));
        }
        for (left, told) in lock(&self.shared.rumble).iter_mut().zip(asked) {
            // (What was asked for meanwhile stays for the next time.)
            if *left == told {
                *left = None;
            }
        }
    }

}

/// The messages of this thread's windows: any window SDL made on it gets
/// them here, as an app's event loop would give them.
fn pump() {
    // SAFETY: room for a message; a message taken is handed on as is.
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queued_sensor_event_preserves_arrival_time_and_drops_old_motion() {
        let now=Instant::now();
        let mut e=Event([0;128]);
        e.0[..4].copy_from_slice(&SENSOR_EVENT.to_ne_bytes());
        e.0[8..16].copy_from_slice(&1_000_000_000u64.to_ne_bytes());
        e.0[16..20].copy_from_slice(&42u32.to_ne_bytes());
        e.0[20..24].copy_from_slice(&GYRO.to_ne_bytes());
        e.0[24..28].copy_from_slice(&0.75f32.to_ne_bytes());
        let (id,kind,t,v)=e.parse(now,1_020_000_000).unwrap();
        assert_eq!((id,kind,v),(42,GYRO,[0.75,0.,0.]));
        assert_eq!(now-t,Duration::from_millis(20));
        assert!(e.parse(now,1_070_000_000).is_none());
        assert!(e.parse(now,0).is_none());
    }



    #[test]
    fn f1_leaves_out_other_controllers_and_the_stadia_controller() {
        // Xbox 360, Xbox One, PS3, PS4, PS5: never left out.
        for kind in 2..=6 {
            assert_eq!(left_out(kind, 0x045E, 0x0B13, false, false, false), None);
        }
        // Unknown, standard, Switch Pro: other controllers.
        for kind in [0, 1, 7] {
            assert_eq!(left_out(kind, 0x057E, 0x2009, true, false, false), None);
            assert_eq!(left_out(kind, 0x057E, 0x2009, false, true, false), Some("LARP_GENERIC_PADS=0"));
        }
        // The Stadia controller follows its own row, whatever the other.
        assert_eq!(left_out(1, 0x18D1, 0x9400, false, true, false), None);
        assert_eq!(left_out(1, 0x18D1, 0x9400, true, false, false), Some("LARP_HID_PADS=0"));
    }

    #[test]
    fn steam_inputs_virtual_pad_is_known_by_its_own_ids() {
        let guid = |vendor: u16, product: u16| {
            let mut bytes = [0; 16];
            bytes[4..6].copy_from_slice(&vendor.to_le_bytes());
            bytes[8..10].copy_from_slice(&product.to_le_bytes());
            Guid(bytes)
        };
        assert!(steam_virtual(device_ids(guid(0x28de, 0x11ff))));
        assert!(!steam_virtual(device_ids(guid(0x054c, 0x09cc))));
        assert!(!steam_virtual(device_ids(guid(0x28de, 0x1205))), "the Steam Deck's own pad");
        // SDL reports the DualShock 4 behind it, and it stays with SDL all the same.
        let playstation = !steam_virtual(device_ids(guid(0x28de, 0x11ff)));
        assert_eq!(left_out(5, 0x054C, 0x09CC, true, true, playstation), None);
    }

    #[test]
    fn sony_pads_are_left_to_our_own_reader_when_it_is_on() {
        // DualSense and DualShock 4: Darner's reader, unless LARP_DUALSENSE=0.
        for (product, kind) in [(0x0CE6, 6), (0x0DF2, 6), (0x09CC, 5)] {
            assert_eq!(left_out(kind, 0x054C, product, true, true, true), Some("read by our own PlayStation reader"));
            assert_eq!(left_out(kind, 0x054C, product, true, true, false), None);
        }
        // A PS-type pad of another maker, or a DualShock 3, stays with SDL.
        assert_eq!(left_out(5, 0x0F0D, 0x00EE, true, true, true), None);
        assert_eq!(left_out(4, 0x054C, 0x0268, true, true, true), None);
    }

    #[test]
    fn steam_grip_uses_the_right_primary_paddle_of_a_valve_or_sdl_steam_pad() {
        assert!(steam_pad(0x28de, 0));
        assert!(steam_pad(0x0f0d, 12));
        assert!(!steam_pad(0x0f0d, 11));
        assert!(!steam_pad(0x054c, SDL_GAMEPAD_TYPE_PS5));
        assert!(!steam_pad(0x045e, 3));
        assert_eq!(buttons_from(|button| button == 16), PADDLE_R1);
    }

    #[test]
    fn guide_misc_and_the_paddles_are_read_as_ours_and_leave_no_xinput_bits() {
        // SDL_GamepadButton: guide 5, misc1 15, right/left paddle1 16/17, right/left paddle2 18/19.
        let bits = buttons_from(|b| matches!(b, 5 | 15 | 16 | 17 | 18 | 19));
        assert_eq!(bits, GUIDE | MISC | PADDLE_R1 | PADDLE_L1 | PADDLE_R2 | PADDLE_L2);
        assert_eq!(bits & !crate::pad::OURS, 0, "none reaches the title");
    }

    #[test]
    fn xbox_back_is_view_playstation_back_is_create_and_the_touchpad_is_select() {
        // Xbox (not Sony): Back is View; the touchpad never comes.
        assert_eq!(pad_bits(0, true, false, false), VIEW);
        // PlayStation: Create is ours, not the title's View.
        assert_eq!(pad_bits(0, true, false, true), CREATE);
        // The touchpad click is Select, with its own bit for hotkeys.
        assert_eq!(pad_bits(0, false, true, true), VIEW | TOUCHPAD);
        assert_eq!(pad_bits(A, true, true, true), A | CREATE | VIEW | TOUCHPAD);
        assert!(create_back(SDL_GAMEPAD_TYPE_PS5) && create_back(SDL_GAMEPAD_TYPE_PS4));
        assert!(!create_back(2) && !create_back(3), "Xbox 360 and Xbox One");

        let raw = Raw { buttons: pad_bits(0, false, true, true), axes: [0; AXES] };
        assert_eq!(raw.state().buttons & VIEW, VIEW);
    }

    #[test]
    fn unmapped_sdl_buttons_do_not_leak_bits() {
        // Misc2+ (21..=25) are not read; Guide (5), Misc1 (15) and the paddles
        // (16..=19) only as ours (`hotkeys::EXTRA`), never as the title's.
        assert_eq!(buttons_from(|b| matches!(b, 21..=25)), 0);
        assert_eq!(buttons_from(|b| matches!(b, 5 | 15..=19)) & !crate::pad::OURS, 0);
        assert_eq!(buttons_from(|b| b == 0 || b == 6 || b == 4 || b == 20), A | MENU, "Back and the touchpad: pad_bits");
    }

    /// With `LARP_SDL_PATH` naming the folder of an `SDL3.dll`. Turns no motor.
    #[test]
    #[ignore = "needs SDL3.dll"]
    fn sdl_starts_and_lists_the_pads() {
        std::thread::spawn(|| println!("SDL does not run: {}", run()));
        let until = Instant::now() + Duration::from_secs(10);
        while !active() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(active());
        std::thread::sleep(Duration::from_secs(2));
        println!("{:?}", pads());
        // The same SDL thread must keep serving the player across both live
        // driver hint changes. An empty rumble request doubles as a tick barrier.
        for bind in [Bind::SteamGrip, Bind::Off] {
            pad_camera::set_binding(bind.choice());
            rumble(3, Motors::NONE);
            told();
            assert!(lock(&SHARED.rumble).iter().all(Option::is_none), "the thread took it");
        }
    }

    #[test]
    fn optional_led_exports_and_per_connection_throttle() {
        unsafe extern "system" fn stub() -> isize {
            0
        }
        let api = Api::bind(|name| match name.to_bytes() {
            b"SDL_SetGamepadLED" | b"SDL_GetGamepadProperties" | b"SDL_GetBooleanProperty" => {
                Err("absent".into())
            }
            _ => Ok(stub),
        })
        .unwrap();
        assert!(api.set_led.is_none());
        let now = Instant::now();
        let red = [255, 0, 0];
        let last = Some((red, now));
        assert!(led_due(None, red, now));
        assert!(!led_due(last, red, now + Duration::from_secs(1)));
        assert!(!led_due(last, [0; 3], now + Duration::from_millis(16)));
        assert!(led_due(last, [0; 3], now + xbox_led::PERIOD));
    }


    #[test]
    fn explicit_native_wins_over_sdl_without_changing_other_modes() {
        use crate::playstation::Mode;
        for sdl in [false, true] {
            assert!(prefer_hid(Mode::Native, sdl));
            assert!(!prefer_hid(Mode::Off, sdl));
            assert_eq!(prefer_hid(Mode::Auto, sdl), !sdl);
            assert_eq!(prefer_hid(Mode::Both, sdl), !sdl);
        }
    }

    #[test]
    fn playstation_hints_ignore_sony_devices_and_directinput_zero_vid_yields_to_hid() {
        let ignore = PLAYSTATION_HINTS
            .iter()
            .find(|(k, _)| *k == c"SDL_GAMECONTROLLER_IGNORE_DEVICES")
            .map(|(_, v)| v.to_str().unwrap())
            .expect("SDL_GAMECONTROLLER_IGNORE_DEVICES hint must be present");
        for pair in ["0x054C/0x05C4", "0x054C/0x09CC", "0x054C/0x0BA0", "0x054C/0x0CE6", "0x054C/0x0DF2"] {
            assert!(ignore.contains(pair), "missing {pair} in {ignore}");
        }
        // Official DS4 VID/PID yields when native HID is active, allowed when LARP_DS_SDL=1 (playstation=false).
        assert!(left_out_with(SDL_GAMEPAD_TYPE_PS4, 0x054C, 0x09CC, true, true, true, false).is_some());
        assert!(left_out_with(SDL_GAMEPAD_TYPE_PS4, 0x054C, 0x09CC, true, true, false, true).is_none());
        // DirectInput-stripped vendor=0 PS4 pad yields when our reader has a Sony pad open,
        // while a third-party PS4 pad with its own VID stays available in SDL.
        assert!(left_out_with(SDL_GAMEPAD_TYPE_PS4, 0, 0, true, true, true, true).is_some());
        assert!(left_out_with(SDL_GAMEPAD_TYPE_PS4, 0, 0, true, true, true, false).is_none());
        assert!(left_out_with(SDL_GAMEPAD_TYPE_PS4, 0x1532, 0x1007, true, true, true, true).is_none());
        // Whether one is open can change while the program runs, and then it is decided again.
        let asleep = Decided { generation: 3, sony_open: false };
        assert_ne!(asleep, Decided { sony_open: true, ..asleep });
        assert_ne!(asleep, Decided { generation: 4, ..asleep });
    }

}
