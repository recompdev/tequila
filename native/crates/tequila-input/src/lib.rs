//! Controllers, keyboard and mouse of a PC, for the game's own engine.
//!
//! The engine read its pads and its keyboard through the console's library. Here the engine's functions that did so are ours ([`engine`]): they
//! give it one pad, which all pads, keys and mouse are together, and the keyboard's keys, all read once as a frame begins ([`frame`]). Pads
//! are read through SDL or XInput ([`pads`]) or, Sony's, directly ([`playstation`]); keys and mouse become a pad by the player's `bindings.ini`
//! ([`mnk`]), and where the game can take them as they are it gets them so: the camera ([`mouselook`]), the menus and the map
//! ([`menumouse`]), driving ([`vehicle`]), and actions that no pad has a button for ([`native_actions`]).
//!
//! No reading waits: whatever can take time (a pad that has gone, motors, looking for new pads) is a thread's of its own.

pub mod actions;
pub mod aim;
mod band;
mod chord_gate;
mod controls_ini;
mod engine;
mod feedback;
mod feel;
pub mod flight;
mod frame;
mod generic;
pub mod gyro;
mod gyro_math;
mod haptics;
pub mod hotkeys;
pub mod impulse;
mod joined;
mod keys;
pub mod layouts;
mod linearlook;
mod menumouse;
pub mod mnk;
mod mouselook;
mod native_actions;
pub mod pad;
pub mod pads;
pub mod pad_bindings;
mod padlights;
mod playstation;
#[cfg(test)]
mod program_tests;
mod prompts;
mod ps5_trigger;
mod rumble;
mod script;
mod sdl;
mod stadia;
pub mod strength;
mod taps;
mod touchpad;
mod vehicle;
pub mod vibration;
pub mod ways;
mod xbox_led;
mod xinput;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Once, OnceLock};

use larp_loader::LoadedImage;

use feedback::Feedback;
// For a panel that shows and changes the settings in `bindings.ini`, as the rest of [`mnk`]'s public half is.
pub use controls_ini::{keep as keep_in_controls_ini, kept as kept_in_controls_ini, screenshot_keys, screenshot_keys_changed, take_over};
pub use haptics::{DUALSENSE_MOD, defer_to_mod as defer_haptics_to_mod, set_gain_db as set_haptics_gain_db, set_speaker_gain_db};
pub use playstation::{TriggerRow, set_lightbar, set_trigger_strength};
pub use xbox_led::set_other_light;
pub use vehicle::{AutoCenterMode, auto_center_hook_active};

/// The one build of the game that this is made for (BLAKE3).
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// What the player asks of the program around the game with a pad or a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// The menu opens or closes.
    Menu,
    /// The figures of how the game runs come or go.
    Figures,
    /// First or third person.
    FirstPerson,
    Screenshot,
    /// One of the trainer's options, by its name.
    Trainer(&'static str),
}

/// What the input needs from the program around it.
pub struct Host {
    /// The game's program as it is mapped: the pictures of the prompts are changed through it.
    pub image: LoadedImage,
    /// The number of the frame being made: a script of inputs can wait for one.
    pub frame: fn() -> u64,
    /// The world has been drawn: such a script leaves out what was meant for the menus before it.
    pub world_drawn: fn() -> bool,
    /// Pads, keys and mouse are kept from the game: a panel of ours has them. Nothing else may ever do that, no test either: whoever sits there can
    /// always take over. Asked once a frame and for every message.
    pub held_out: fn() -> bool,
    /// Does what the player asked. On the thread that makes the frame, which it must not hold up.
    pub ask: fn(Asked),
    /// Shows for a moment what a key just did. From any thread; it must not wait.
    pub tell: fn(&str),
    /// Asked once a frame, before the game has any of it: whether something is pressed that confirms in its menus, and whether that or any key
    /// is held down.
    pub first_look: fn(bool, bool) -> Look,
    /// Whether the game's own controls can be held, and holds these (hashes of their names) from now on. Said again every frame; no list for a moment is an
    /// empty one.
    pub controls_ready: fn() -> bool,
    pub hold: fn(&[u32]),
}

/// Whose a frame's input is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Games,
    /// The game gets nothing.
    Ours,
    /// The game gets a press of Menu as well.
    Menu,
}

fn first_look(confirms: bool, held: bool) -> Look {
    HOST.get().map_or(Look::Games, |host| (host.first_look)(confirms, held))
}

/// Whether the player used a pad last, and if so whether it is a PlayStation's.
pub fn last_pad_used() -> Option<bool> {
    match pad::last_input() {
        Some(pad::LastInput::PlayStationPad) => Some(true),
        Some(pad::LastInput::Pad) => Some(false),
        _ => None,
    }
}

static HOST: OnceLock<Host> = OnceLock::new();

fn controls_ready() -> bool {
    HOST.get().is_some_and(|host| (host.controls_ready)())
}

fn hold(controls: &[u32]) {
    if let Some(host) = HOST.get() {
        (host.hold)(controls);
    }
}

fn held_out() -> bool {
    HOST.get().is_some_and(|host| (host.held_out)())
}

fn ask(what: Asked) {
    tracing::debug!("input: the pad asks for {what:?}");
    if let Some(host) = HOST.get() {
        (host.ask)(what);
    }
}

/// Lets the player see what a key just did.
fn tell(what: &str) {
    if let Some(host) = HOST.get() {
        (host.tell)(what);
    }
}

/// The number of the frame being made, and whether the world has been drawn.
fn progress() -> (u64, bool) {
    HOST.get().map_or((0, false), |host| ((host.frame)(), (host.world_drawn)()))
}

/// Puts ours in the place of the engine's functions that asked the console's library, and begins looking for pads. An error means that nothing
/// was changed. What is only more than the console had (the mouse's camera, the prompts, a pad's haptics) says for itself in the log if it
/// cannot be there.
///
/// # Safety
/// `base` is where the program of this build is mapped, and nothing of it runs yet.
pub unsafe fn install(base: usize, host: Host) -> Result<(), String> {
    let image = host.image.clone();
    if image.base() != base {
        return Err(format!("the program is mapped at {:#x}, not at {base:#x}", image.base()));
    }
    // SAFETY: the caller's promise.
    unsafe { engine::install(base) }?;
    // The engine's functions being ours now, this is the first time.
    let _ = HOST.set(host);
    frame::begin(script::load());
    // Load gyro preferences before input or camera threads have started.
    let _ = gyro::settings();
    let darners = controls_ini::all();
    vibration::sync(|key| darners.get(key).cloned());
    strength::sync(|key| darners.get(key).cloned());
    strength::bind(|key| darners.get(key).cloned());
    ways::sync(|key| darners.get(key).cloned());
    actions::bind(|key| darners.get(key).cloned());
    pads::start(darners.get("pad_buttons").map(String::as_str));
    impulse::start();
    rumble::start();
    xbox_led::start();
    frame::watch();
    // SAFETY: the caller's promise; each compares the program's code before it changes any.
    unsafe {
        prompts::install(&image);
        playstation::install_hook(base, image.info().size_of_image as usize);
        haptics::install(base, image.info().size_of_image as usize);
        mouselook::install_asked(base, image.info().size_of_image as usize);
        linearlook::install(base, image.info().size_of_image as usize);
        vehicle::install(base);
        native_actions::install(base);
    }
    tracing::info!("input: pads, keyboard and mouse are ours");
    Ok(())
}

/// Says `what` once; for a panic that must not get into the engine or into Windows.
fn survived<T>(once: &'static Once, what: &str, work: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(work)).map_err(|_| once.call_once(|| tracing::error!("input: {what}"))).ok()
}

/// The window's messages (raw input, keys, wheel, focus): an answer when the message is ours.
pub fn window_message(window: isize, message: u32, wparam: usize, lparam: isize) -> Option<isize> {
    static ONCE: Once = Once::new();
    survived(&ONCE, "a message of the window's was not understood", || {
        ways::window_message(message, wparam);
        keys::window_message(message, wparam, lparam);
        mnk::window_message(window as _, message, wparam, lparam)
    })?
}

/// What all pads together read in this frame, also while [`Host::held_out`] keeps them from the game: for a panel of ours, since nobody else
/// reads the pads.
pub fn pads_now() -> pad::PadState {
    frame::pads_now()
}

/// The pad as the game has it in this frame, with what the keyboard and mouse press on it; at rest while [`Host::held_out`] keeps the input from
/// the game.
pub fn shown_now() -> pad::PadState {
    frame::shown().pad
}

/// How long ago the player last did something in the game's window with a pad, a key or the mouse, in a panel of ours too; `None`: nothing yet. What a script of inputs or a scene presses is nobody's hand.
pub fn untouched_for() -> Option<std::time::Duration> {
    frame::untouched_for()
}

/// Where the interface lies in the game's window: left, top, width and height, of 1. (The mouse points at places of it.)
pub fn interface_at(place: [f32; 4]) {
    menumouse::interface_at(place);
}

/// The start screen is answered for the player, until the world is there.
pub fn answer_start_screen(on: bool) {
    frame::answer_start_screen(on);
}

/// The game stands still: its pause menu or its map is open.
pub fn paused() -> bool {
    // SAFETY: the program this library was installed in.
    HOST.get().is_some_and(|host| unsafe { mouselook::paused(host.image.base()) })
}

/// Whether somebody presses something this very moment, whatever the frames do. (While they go on, [`untouched_for`] says it.)
pub fn stirs() -> bool {
    frame::stirs()
}

/// What stands in the game's address slot for the library's one function. Nothing of the engine's calls it any more. If something does, the log
/// says so, and the engine stops at once: it has no way to go on without the library.
pub fn imports() -> Vec<(&'static str, &'static str, usize)> {
    vec![("gameinput.dll", "#1", no_library as *const () as usize)]
}

extern "system" fn no_library(library: *mut usize) -> i32 {
    const NOT_THERE: i32 = 0x8000_4001_u32 as i32;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| tracing::error!("input: the engine asked for the console's controller library, which is not here"));
    if !library.is_null() {
        // SAFETY: the caller's place for the library's object.
        unsafe { library.write(0) };
    }
    NOT_THERE
}

/// The end: motors off, the pads' light as it was, triggers released, and nothing turns them on again, whatever the game still asks for. For every
/// way out of the program, while its threads still run; more than once does no harm. A pad that does not answer is waited for a quarter of a
/// second.
pub fn shut_down() {
    haptics::stop();
    rumble::stop();
    impulse::stop();
    playstation::stop_rumble();
    xbox_led::shutdown();
}

/// Whether this is the process of its own that `test` (by its path) wants, because it changes for good what other tests need as it was. Anywhere
/// else this makes one for it, with `variables` set, and requires that the test ran there and passed.
#[cfg(test)]
pub(crate) fn alone(test: &str, variables: &[(&str, &dyn AsRef<std::ffi::OsStr>)]) -> bool {
    const ALONE: &str = "TEQUILA_TEST_ALONE";
    if std::env::var(ALONE).is_ok_and(|alone| alone == test) {
        return true;
    }
    let (_, name) = test.split_once("::").unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child.args(["--exact", name, "--nocapture", "--include-ignored"]).env(ALONE, test);
    for (variable, value) in variables {
        child.env(variable, value);
    }
    let child = child.output().unwrap();
    let said = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success() && said.contains("1 passed;"), "{said}{}", String::from_utf8_lossy(&child.stderr));
    print!("{said}");
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_is_not_there() {
        let [(library, function, address)] = imports()[..] else { panic!("one function") };
        assert_eq!((library, function), ("gameinput.dll", "#1"));
        assert_ne!(address, 0);
        let mut object = 5;
        assert!(no_library(&mut object) < 0);
        assert_eq!(object, 0);
        assert!(no_library(std::ptr::null_mut()) < 0);
    }

    #[test]
    fn a_panic_stays_here_and_is_said_once() {
        static ONCE: Once = Once::new();
        assert_eq!(survived(&ONCE, "test", || 5), Some(5));
        assert_eq!(survived(&ONCE, "test", || -> i32 { panic!("expected by a test") }), None);
        assert!(ONCE.is_completed());
    }
}
