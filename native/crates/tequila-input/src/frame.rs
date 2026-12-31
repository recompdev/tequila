//! One frame's input, read as the frame begins.
//!
//! Pads, keys and mouse are read at one moment, on the thread that makes the frame, when the engine asks for the first of them
//! ([`crate::engine`]). Everything it asks afterwards is answered from that, so a press reaches the game in the very frame that reads it.

mod menu_nav;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use crate::joined::{AutoHid, MotorTarget, any_pressed, joined_input, select_host_pads};
use crate::keys::{self, Kept, Keys};
use crate::chord_gate::Gate;
use crate::create_tap::CreateTap;
use crate::hotkeys::{Hotkeys, OURS};
use crate::pad::{A, LastInput, MENU, PADS, PadState, fallback, note_input, merged, stand_in, with_keys};
use crate::pad_bindings::Router;
use crate::pad_camera::{self, Bind, Camera, PadConnection};
use crate::script::Scripted;
use crate::taps::PadTaps;
use crate::{Asked, Look, flight, menumouse, mnk, pads, playstation, rumble, strength};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

/// The game's window is in front. Until a frame has looked it counts as if it were.
static FOCUSED: AtomicBool = AtomicBool::new(true);
/// ... and nothing of ours has the input.
static THE_GAMES: AtomicBool = AtomicBool::new(false);
/// The pads are the game's: its window is in front, or [`background_pads`] is on; and nothing of ours has the input.
static THE_PADS: AtomicBool = AtomicBool::new(false);
/// When the player last did something in the game's window: milliseconds by [`clock`] and one (0: nothing yet).
static TOUCHED: AtomicU64 = AtomicU64::new(0);

/// What the engine is told in this frame.
#[derive(Clone, Copy)]
pub(crate) struct Shown {
    pub(crate) pad: PadState,
    /// The buttons of the pad's last state that was another one than this.
    pub(crate) before: u32,
}

static SHOWN: Mutex<Shown> = Mutex::new(Shown { pad: PadState::REST, before: 0 });
/// What all pads together read, also while something of ours has the input, after the player's bindings of their buttons.
static PADS_NOW: Mutex<PadState> = Mutex::new(PadState::REST);

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn focused() -> bool {
    FOCUSED.load(Relaxed)
}

/// The pads stay the game's while another window is in front (`LARP_PAD_BACKGROUND=1`, off by default; as
/// GIN TONIC AMERICA / VODKA play): the keyboard and the mouse still count only in the game's window.
pub(crate) fn background_pads() -> bool {
    match BACKGROUND.load(Relaxed) {
        2 => {
            let on = parse_background(std::env::var("LARP_PAD_BACKGROUND").ok().as_deref());
            tracing::info!(on, "pads: {} (LARP_PAD_BACKGROUND)", if on { "the game keeps them while another window is in front" } else { "only while the game's window is in front" });
            BACKGROUND.store(u8::from(on), Relaxed);
            on
        }
        on => on == 1,
    }
}

/// 0 off, 1 on, 2 not read yet.
static BACKGROUND: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(2);

fn parse_background(raw: Option<&str>) -> bool {
    raw.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// The pads in the background from now on (the menu's row: `1`/`0`).
pub fn set_background_pads(word: &str) {
    BACKGROUND.store(u8::from(parse_background(Some(word))), Relaxed);
}

/// Whether the pads reach the game now: its window is in front or [`background_pads`].
pub(crate) fn pads_focused() -> bool {
    focused() || background_pads()
}

/// Whether this frame's pad input is the game's.
pub(crate) fn is_the_pads() -> bool {
    THE_PADS.load(Relaxed)
}

/// Whether this frame's input is the game's: its window is in front, and nothing of ours has the input.
pub(crate) fn is_the_games() -> bool {
    THE_GAMES.load(Relaxed)
}

#[cfg(test)]
pub(crate) fn play(on: bool) {
    THE_GAMES.store(on, Relaxed);
}

fn clock() -> u64 {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    BEGAN.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// The player did something just now; it counts if the game's window is in front, for the game or for a panel of ours.
pub(crate) fn touched() {
    if focused() {
        TOUCHED.store(clock() + 1, Relaxed);
    }
}

/// A mouse that is free: on the map, in the game's menus, in a panel of ours. (While it turns the view [`crate::mouselook`] says when it moves; its
/// buttons are among the keys.)
struct FreeMouse {
    /// Where its cursor was when it last counted, or was first seen.
    at: Option<[i32; 2]>,
}

impl FreeMouse {
    /// So many pixels are a hand's. Windows says "moved" of a cursor at rest too, and the desk may be knocked.
    const MOVED: i32 = 4;
    const NEW: Self = Self { at: None };

    /// Whether a message of the window's says that somebody uses it.
    fn is_used(&mut self, message: u32, lparam: isize) -> bool {
        match message {
            wm::WM_MOUSEMOVE => {
                let now = [i32::from(lparam as i16), i32::from((lparam >> 16) as i16)];
                let from = *self.at.get_or_insert(now);
                let dx = i64::from(now[0]) - i64::from(from[0]);
                let dy = i64::from(now[1]) - i64::from(from[1]);
                let moved = dx * dx + dy * dy >= i64::from(Self::MOVED).pow(2);
                if moved {
                    self.at = Some(now);
                }
                moved
            }
            wm::WM_MOUSEWHEEL | wm::WM_MOUSEHWHEEL => true,
            _ => false,
        }
    }
}

/// The window's messages about a free mouse: they come between the frames, however few those are.
pub(crate) fn window_message(message: u32, lparam: isize) {
    static MOUSE: Mutex<FreeMouse> = Mutex::new(FreeMouse::NEW);
    if matches!(message, wm::WM_MOUSEMOVE | wm::WM_MOUSEWHEEL | wm::WM_MOUSEHWHEEL) && lock(&MOUSE).is_used(message, lparam) {
        touched();
    }
}

pub(crate) fn untouched_for() -> Option<Duration> {
    let at = TOUCHED.load(Relaxed);
    (at != 0).then(|| Duration::from_millis((clock() + 1).saturating_sub(at)))
}

/// Something is pressed now: a key or a button of the mouse in the game's window, or an Xbox pad. Then it was touched.
pub(crate) fn stirs() -> bool {
    let stirs = keys::window().is_some() && (!keys::down().is_empty() || crate::xinput::pressed());
    if stirs {
        touched();
    }
    stirs
}

static ANSWERS_START: AtomicBool = AtomicBool::new(false);

pub(crate) fn answer_start_screen(on: bool) {
    ANSWERS_START.store(on, Relaxed);
}

/// Whether A is pressed for the player, so long after the first frame: for the end of every two seconds, so that it was up before.
fn answers(on: bool, since: Duration, world: bool) -> bool {
    const EVERY: u128 = 2000;
    const HELD: u128 = 200;
    on && !world && since.as_millis() % EVERY >= EVERY - HELD
}

pub(crate) fn shown() -> Shown {
    *lock(&SHOWN)
}

pub(crate) fn pads_now() -> PadState {
    *lock(&PADS_NOW)
}

impl Shown {
    fn next(&mut self, pad: PadState) {
        if pad != self.pad {
            *self = Self { pad, before: self.pad.buttons };
        }
    }
}

/// Enter, which the game's menus take from its own keyboard as they take A from a pad, whatever the bindings make of it.
const ENTER: u8 = 0x0D;

/// What of a frame's input confirms in the game's menus, a bit for each way there.
const PAD_A: u8 = 1;
const TYPED_A: u8 = 2;
const RAW_ENTER: u8 = 4;

/// A frame's input on its way to the game.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Given {
    pad: PadState,
    typed: PadState,
    keyboard: Keys,
}

impl Given {
    fn confirms(&self) -> u8 {
        let bit = |on, bit| if on { bit } else { 0 };
        bit(self.pad.buttons & A != 0, PAD_A) | bit(self.typed.buttons & A != 0, TYPED_A) | bit(self.keyboard.has(ENTER), RAW_ENTER)
    }

    /// Of all that confirms the game gets `these`.
    fn confirm_with(&mut self, these: u8) {
        let with = |buttons, bit| if these & bit != 0 { buttons | A } else { buttons & !A };
        self.pad.buttons = with(self.pad.buttons, PAD_A);
        self.typed.buttons = with(self.typed.buttons, TYPED_A);
        if these & RAW_ENTER != 0 {
            self.keyboard.insert(ENTER);
        } else {
            self.keyboard.remove(ENTER);
        }
    }

    /// Takes what a wrapper in the shim's own tables made of `published` (this frame's pad and keys together) and of the keyboard.
    /// What it left as it was stays where it came from, so the keys' pad keeps counting as typed.
    fn take_wrapped(&mut self, published: PadState, (keyboard, pad): (Option<Keys>, Option<PadState>)) {
        // (The shim neither shows a mod our own buttons nor takes them from one.)
        let ours = published.buttons & crate::pad::OURS;
        if let Some(pad) = pad
            && pad != (PadState { buttons: published.buttons & !crate::pad::OURS, ..published })
        {
            self.pad = PadState { buttons: pad.buttons | ours, ..pad };
            self.typed = PadState::REST;
        }
        if let Some(keyboard) = keyboard
            && keyboard != self.keyboard
        {
            self.keyboard = keyboard.without(keys::MOUSE);
        }
    }
}

/// The presses that confirm, from one frame to the next.
#[derive(Default)]
struct Confirms {
    /// What the game had in the frame before.
    before: u8,
    /// Pressed for something of ours: the game's again only once it was let go. (A click's A outlasts the mouse's button.)
    kept: u8,
    /// Pressed in the frame before, and shown to the game in this one.
    late: u8,
    /// Where the mouse's cursor was.
    cursor: [f32; 2],
}

impl Confirms {
    /// What of `raw` the frame shows, and whether a press begins in it.
    ///
    /// The game selects what the cursor moved onto only while it makes the frame, so a click that comes with the move would be judged by what was
    /// selected before. It waits for the next frame, and is in that one even if it is over by then.
    fn step(&mut self, games: bool, raw: u8, cursor: [f32; 2], in_menu: impl FnOnce() -> bool) -> (u8, bool) {
        let moved = std::mem::replace(&mut self.cursor, cursor) != cursor;
        let late = std::mem::take(&mut self.late);
        let late = if games { late } else { 0 };
        self.kept &= raw;
        let mut now = raw & !self.kept | late;
        let mut new = now & !self.before;
        if games && late == 0 && new != 0 && moved && in_menu() {
            self.late = new;
            now &= !new;
            new = 0;
        }
        self.before = now;
        (now, new != 0)
    }
}

/// What is kept from one frame to the next.
struct Reader {
    /// The PlayStation pads' waits are counted from here.
    began: Instant,
    script: Option<Scripted>,
    auto: AutoHid,
    /// What the Xbox pads read last, by their places in Windows.
    xbox: [Option<PadState>; PADS],
    /// What they and those beside them read, by our places.
    pads: [Option<PadState>; PADS],
    /// What the PlayStation pads read, by their numbers.
    reports: Vec<(u64, PadState)>,
    /// The pads whose motors turn.
    motors: Vec<MotorTarget>,
    /// The pads' presses since the last frame.
    taps: PadTaps,
    connections: [PadConnection; PADS],
    camera: Option<(Bind, Camera)>,
    in_play: bool,
    /// Which pad was used between the last frame and this one.
    used: Option<LastInput>,
    /// Physical inputs from the previous frame, by controller family.
    prompt_pads: [PadState; 2],
    /// A pad was used: from then on a keyboard without bindings is a keyboard, and no stand-in for a pad.
    pad_used: bool,
    hotkeys: Hotkeys,
    bound: Router,
    gate: Gate,
    create: CreateTap,
    /// Create pressed alone is the game's View.
    create_is_view: bool,
    /// A combination of the pad opens our menu. (One that is open it always closes.)
    opens: bool,
    /// The menu waits for a combination.
    captures: &'static AtomicBool,
    buttons: Kept,
    keys: Kept,
    /// Something of ours had the input in the frame before.
    out: bool,
    /// The next frame shows every press since this one, not only the last.
    every_press: bool,
    /// The keyboard in the frame before.
    held: Keys,
    confirms: Confirms,
    menu_nav: menu_nav::MenuNav,
}

/// What all pads together read, and which kind of them the player is using.
struct Pads {
    all: PadState,
    used: Option<LastInput>,
    physical: [PadState; 2],
}

/// A pad already held down should not take the prompts back after a key press or mouse movement.
fn new_pad_activity(before: PadState, pad: PadState) -> bool {
    let active = |[before, now]: [f32; 2]| now.abs() > 0.25 && (before.abs() <= 0.25 || (now - before).abs() > 0.10);
    pad.buttons & !before.buttons != 0
        || [
            [before.left_trigger, pad.left_trigger],
            [before.right_trigger, pad.right_trigger],
            [before.left_x, pad.left_x],
            [before.left_y, pad.left_y],
            [before.right_x, pad.right_x],
            [before.right_y, pad.right_y],
        ].into_iter().any(active)
}

fn prompt_pad(before: [PadState; 2], after: [PadState; 2]) -> Option<LastInput> {
    // A native PlayStation report wins if Windows also exposes that input as an Xbox pad.
    [LastInput::PlayStationPad, LastInput::Pad].into_iter().zip([1, 0])
        .find_map(|(kind, i)| new_pad_activity(before[i], after[i]).then_some(kind))
}

impl Reader {
    fn new(script: Option<Scripted>) -> Self {
        Self {
            began: Instant::now(),
            script,
            auto: AutoHid::default(),
            xbox: [None; PADS],
            pads: [None; PADS],
            reports: Vec::new(),
            motors: Vec::new(),
            taps: PadTaps::default(),
            connections: [PadConnection::XInput; PADS],
            camera: None,
            in_play: false,
            used: None,
            prompt_pads: [PadState::REST; 2],
            pad_used: false,
            hotkeys: Hotkeys::from_env(),
            bound: Router::default(),
            gate: Gate::default(),
            create: CreateTap::default(),
            create_is_view: crate::create_tap::wanted(),
            opens: crate::chord_gate::wanted(),
            captures: &crate::hotkeys::CAPTURING,
            buttons: Kept::default(),
            keys: Kept::default(),
            out: false,
            every_press: false,
            held: Keys::default(),
            confirms: Confirms::default(),
            menu_nav: menu_nav::MenuNav::default(),
        }
    }

    /// The game thread checks menus and camera settings. Between-frame samples
    /// use that decision without touching title objects on the polling thread.
    fn camera(&mut self, bind: Bind, in_play: bool) {
        self.in_play = in_play;
        if bind == Bind::Off {
            self.camera = None;
        } else if self.camera.as_ref().is_none_or(|(old, _)| *old != bind) {
            self.camera = Some((bind, Camera::default()));
        }
    }

    /// The pads' part of a frame, after the Xbox pads were read; `read` reads the PlayStation pads.
    fn pads(&mut self, mode: playstation::Mode, focused: bool, now: u64, read: impl FnOnce(&mut Vec<(u64, PadState)>)) -> Pads {
        let mut sony = PadState::REST;
        self.auto.sample(mode, &self.pads, now, &mut self.reports, |reports| {
            read(reports);
            // Auto mode can suppress translated presses for gameplay. The prompt still needs their physical origin.
            if focused && let Some(&(_, pad)) = reports.first() {
                sony = pad;
            }
        });
        self.auto.streams = crate::haptics::streams();
        playstation::beside_remapper(self.auto.twins.any());
        let mut pads = self.pads;
        if focused {
            self.auto.motor_targets(mode, &pads, &self.reports, &mut self.motors);
        } else {
            // Everything is let go, and no motor turns, until the player is back.
            pads.fill(None);
            self.reports.clear();
            self.motors.clear();
        }
        let active = any_pressed(&pads);
        let mut hid = self.reports.first().copied();
        let used = select_host_pads(mode, &mut pads, active, hid.map(|(_, pad)| pad));
        let physical = [merged(&pads), sony];
        if let Some((bind, camera)) = &mut self.camera {
            let consumed = camera.poll(*bind, &self.connections, &mut pads, &mut hid, focused && self.in_play);
            self.taps.consume(consumed);
        }
        // A script is not a physical pad. It cannot complete a camera chord with
        // a player's hand, nor replace the native PlayStation pad.
        if let Some(script) = &self.script && !(mode == playstation::Mode::Native && hid.is_some()) {
            pads[0] = Some(script.over(pads[0].unwrap_or_default()));
        }
        Pads { all: joined_input(mode, &pads, hid.map(|(_, pad)| pad)), used, physical }
    }

    fn gyro(&self, input: bool) {
        if !focused() {
            if crate::gyro::mode() != 0 {
                let s = crate::gyro::settings();
                crate::gyro::poll(&s, None, None, false);
            }
        } else {
            gyro_from_reports(&self.reports, input && self.script.is_none());
        }
    }

    /// Reads the pads between two frames, so that a press that begins and ends there is in the next frame.
    fn between(&mut self) {
        self.pads = pads::read(&mut self.xbox, &mut self.connections);
        let now = self.began.elapsed().as_micros() as u64;
        let Pads { all, used, .. } = self.pads(playstation::mode(), !pads::left_out(), now, playstation_pads);
        self.gyro(crate::gyro::host_allows());
        self.used = used.or(self.used);
        self.taps.poll(all, true, now);
    }

    /// What the pads' buttons do that is not the game's, and what is left of them for it or for a panel of ours (`out`).
    fn asks(&mut self, out: bool, mut pad: PadState, now: Instant) -> (PadState, Vec<Asked>) {
        let mut asked = Vec::new();
        // (The pad goes to our menu as it is; the game has nothing of it while the menu is open.)
        if self.captures.load(Relaxed) {
            self.hotkeys.pass(&pad);
            (self.bound, self.gate) = (Router::default(), Gate::default());
            return (pad, asked);
        }
        let raw = pad.buttons;
        self.hotkeys.step(&mut pad, &mut asked);
        self.bound.turn(&mut pad, out, now, &mut asked);
        if !(self.opens || out) {
            self.gate = Gate::default();
        } else if self.gate.step(&mut pad, now) {
            asked.push(Asked::Menu);
        }
        if self.create_is_view {
            if out || !asked.is_empty() {
                self.create.spend();
            }
            self.create.step(raw, &mut pad, now);
        }
        pad.buttons &= !OURS;
        let shortcut = self.camera.as_mut().is_some_and(|(_, camera)| camera.take());
        if out {
            asked.retain(|asked| *asked != Asked::FirstPerson);
        } else if shortcut && !asked.contains(&Asked::FirstPerson) {
            asked.push(Asked::FirstPersonSession);
        }
        (pad, asked)
    }

    /// The game's part of what the pads read, nothing while something of ours has the input (`out`).
    fn game_pad(&mut self, out: bool, all: PadState) -> PadState {
        let buttons = self.buttons.pass_buttons(out, all.buttons & !OURS);
        if out { PadState::REST } else { PadState { buttons, ..all } }
    }

    /// The pad the keys make: by the bindings, or without them by the fixed table until a pad was used.
    fn typed(&self, bound: Option<PadState>, keyboard: Keys) -> PadState {
        match bound {
            Some(pad) => pad,
            None if self.pad_used => PadState::REST,
            None => fallback(keyboard),
        }
    }

    /// Lets `first_look` see the frame before the game, and leaves in `given` what is the game's. `all` and `down` are what is held by hand.
    fn look(
        &mut self, given: &mut Given, (all, down): (PadState, Keys), games: bool, cursor: [f32; 2], in_menu: impl FnOnce() -> bool,
        first_look: impl FnOnce(bool, bool) -> Look,
    ) -> Look {
        let raw = given.confirms();
        // (A pad's own A goes by what is selected, not by the cursor: a mouse that moves a little meanwhile does not hold it up.)
        let (now, new) = self.confirms.step(games, raw, cursor, || all.buttons & A == 0 && in_menu());
        let look = first_look(new, raw != 0 || all.buttons & A != 0 || !down.is_empty());
        match look {
            Look::Games => given.confirm_with(now),
            Look::Ours => {
                // (What is held now is the game's again only once it was let go.)
                *given = Given { pad: self.game_pad(true, all), typed: PadState::REST, keyboard: self.keys.pass(true, down) };
                self.out = true;
            }
            Look::Menu => {
                given.confirm_with(0);
                given.pad.buttons |= MENU;
            }
        }
        if look != Look::Games {
            self.confirms = Confirms { before: 0, kept: raw, late: 0, ..self.confirms };
        }
        look
    }
}

/// The PlayStation pads that SDL does not read.
fn playstation_pads(out: &mut Vec<(u64, PadState)>) {
    if !crate::xbox_led::sony_in_sdl() {
        playstation::pads_into(out);
    }
}

/// Sample the exact physical owner even while the settings panel has input.
fn gyro_from_reports(reports: &[(u64, PadState)], input: bool) {
    use crate::gyro::{self, PadConnection};
    if gyro::mode() == 0 && !gyro::sensor_wanted() { return; }
    let s = gyro::settings();
    let (owner, sample) = if pads::left_out() {
        (None, None)
    } else if let Some(&(id, _)) = reports.first() {
        (Some(PadConnection::Hid(id)), playstation::motion(id))
    } else if let Some((id, sample)) = crate::sdl::motion() {
        (Some(PadConnection::Sdl(id)), sample)
    } else { (None, None) };
    gyro::poll(&s, owner, sample, input);
}

static READER: Mutex<Option<Reader>> = Mutex::new(None);

/// The script to play, if there is one. Before the first frame.
pub(crate) fn begin(script: Option<Scripted>) {
    *lock(&READER) = Some(Reader::new(script));
}

/// Reads the pads between the frames too, while the game has them: in a busy scene a frame takes longer than a finger.
pub(crate) fn watch() {
    const EVERY: Duration = Duration::from_millis(4);
    let watching = std::thread::Builder::new().name("input: between frames".into()).spawn(|| {
        let mut panel_reports = Vec::new();
        loop {
            // (Without a pad there is no press to miss.)
            std::thread::sleep(pads::period(EVERY, playstation::connected() || pads::connected()));
            // (The frame reads for itself what it needs; it is not waited for.)
            if (is_the_pads() || crate::gyro::mode() != 0)
                && let Ok(mut reader) = READER.try_lock()
                && let Some(reader) = reader.as_mut()
            {
                if is_the_pads() {
                    reader.between();
                } else if crate::gyro::mode() != 0 {
                    // The overlay can pause the engine's input frames. Poll only
                    // controller motion, never buttons, tap buffers or routing.
                    panel_reports.clear();
                    if keys::window().is_some() {
                        if playstation::mode() != playstation::Mode::Off {
                            playstation_pads(&mut panel_reports);
                        }
                        gyro_from_reports(&panel_reports, false);
                    } else {
                        let s = crate::gyro::settings();
                        crate::gyro::poll(&s, None, None, false);
                    }
                }
            }
        }
    });
    if let Err(why) = watching {
        tracing::warn!(%why, "pads: a press shorter than a frame can be missed");
    }
}

/// Reads everything for the frame that begins. The answer is the keyboard's keys.
pub(crate) fn next() -> Keys {
    let window = keys::window();
    let focused = window.is_some();
    let (out, (made, world)) = (crate::held_out(), crate::progress());
    FOCUSED.store(focused, Relaxed);
    if !focused || out { crate::gyro::focus_lost(); }
    THE_GAMES.store(focused && !out, Relaxed);
    let pad_focus = focused || background_pads();
    THE_PADS.store(pad_focus && !out, Relaxed);

    let mut guard = lock(&READER);
    let reader = guard.get_or_insert_with(|| Reader::new(None));
    if let Some(script) = &mut reader.script {
        script.advance(Instant::now(), made, world);
    }
    let bind = pad_camera::binding();
    let playing = bind != Bind::Off && focused && !out && world && crate::playing();
    reader.camera(bind, playing);
    reader.pads = pads::read(&mut reader.xbox, &mut reader.connections);
    let now = reader.began.elapsed().as_micros() as u64;
    let Pads { all, used, physical } = reader.pads(playstation::mode(), pad_focus && !pads::left_out(), now, playstation_pads);
    let before = std::mem::replace(&mut reader.prompt_pads, physical);
    if out && focused && let Some(input) = prompt_pad(before, physical) {
        note_input(input);
    }
    rumble::route(&reader.motors);
    let games = pad_focus && !out;
    reader.gyro(focused && !out);
    let used = used.or(reader.used.take().filter(|_| games));
    let nav = if games { menu_nav::requested() } else { 0 };
    reader.taps.consume(nav);
    let all = reader.taps.poll(all, games, now);
    reader.taps.read(all);
    if !focused {
        // (The pad reads as let go then, which is no press of Create.)
        reader.create.spend();
    }
    let (all, asked) = reader.asks(out, all, Instant::now());
    *lock(&PADS_NOW) = all;
    if let Some(input) = used
        && !out
    {
        note_input(input);
        menumouse::on_pad_activity();
        reader.pad_used = true;
    }
    let mut pad = flight::pad(reader.game_pad(out, all));
    if let Some(told) = crate::aim::told() {
        (told.stick)(pad.right_x, pad.right_y, crate::vehicle::seat() != crate::vehicle::Seat::None);
    }
    if !out && answers(ANSWERS_START.load(Relaxed), reader.began.elapsed(), world) {
        pad.buttons |= A;
    }

    let down = if focused { keys::down() } else { Keys::default() };
    // (Fingers only: the script's presses are not in `used`, and those a scene makes come as messages of the window's.)
    if used.is_some() || !down.is_empty() {
        touched();
    }
    let passed = reader.keys.pass(out, flight::keys(out, down));
    if out || reader.out {
        // What was pressed for something of ours, the key that closed it among them.
        keys::forget_all();
    }
    reader.out = out;
    if focused && !out {
        strength::frame();
    }
    let of_panels = keys::of_panels();
    let reserved = reader.menu_nav.begin(nav, down).or(of_panels);
    let (raw, held) = keys::frame_with_raw(passed, if reader.every_press { keys::ALL } else { keys::LAST }, reserved);
    let refused = mnk::refused();
    if !refused {
        let previous = std::mem::replace(&mut reader.held, held);
        menumouse::on_keys(held, previous, crate::mouselook::ui_mode, mnk::only_button);
    }
    mnk::update_pad_cursor(all.pressed(), !down.is_empty());
    mnk::update_external_cursor_lock(window);
    let typed = mnk::sample(window.filter(|_| !out), keys::was_unfocused(), held, passed.buttons());
    reader.every_press = typed.as_ref().is_some_and(|typed| typed.retain_taps);
    let raw_keyboard = raw.without(keys::MOUSE).without(of_panels);
    let typed = if crate::truekeys() {
        if world || reader.pad_used { PadState::REST } else { stand_in(held.without(keys::MOUSE)) }
    } else {
        reader.typed(typed.map(|typed| typed.pad), held.without(keys::MOUSE))
    };
    let mut given = Given { pad, typed, keyboard: raw_keyboard };
    // A chained factory reads this frame's host state. Put its answers through
    // the same confirmation filter as the built-in devices, only once a frame.
    let hooked = games && crate::gameinput_shim::external_gameinput_hooked();
    if hooked {
        let (keyboard, controller) = through_mod(pad, raw_keyboard);
        if let Some(keys) = keyboard {
            given.keyboard = keys.without(keys::MOUSE);
        }
        if let Some(controller) = controller {
            given.pad = controller;
            given.typed = PadState::REST;
        }
    }
    // A mod that wraps the shim's methods in place changes what is read back from it, or leaves it as it is.
    let wrapped = games && !hooked && crate::gameinput_shim::shim_wrapped();
    if wrapped {
        let published = with_keys(pad, &given.typed);
        given.take_wrapped(published, through_wrapper(published, raw_keyboard));
    }
    reader.menu_nav.filter(&mut given);
    if nav & A != 0 {
        reader.confirms.late = 0;
    }
    let in_menu = || crate::mouselook::ui_mode() == menumouse::UiMode::Menu;
    let look = reader.look(&mut given, (all, down), games, menumouse::cursor_norm(), in_menu, crate::first_look);
    if look == Look::Ours {
        keys::forget_all();
        THE_GAMES.store(false, Relaxed);
    }
    let Given { pad, typed, keyboard } = given;
    // (A mod's reads keep seeing what it was given, not that and its answer by turns.)
    if !(hooked || wrapped) || look != Look::Games {
        crate::gameinput_shim::publish(pad, keyboard);
    }
    if !refused && !pad.pressed() && (!keyboard.is_empty() || typed.pressed()) {
        note_input(LastInput::KeyboardMouse);
    }
    lock(&SHOWN).next(with_keys(pad, &typed));
    drop(guard);
    asked.into_iter().for_each(crate::ask);
    keyboard
}

/// The keys and the pad that an external GameInput hook makes of this frame's; `None` where it has nothing to say. A mod that never reads our pad has
/// one of its own beside the player's controller, which goes on playing then.
pub(crate) fn through_mod(pad: PadState, keyboard: Keys) -> (Option<Keys>, Option<PadState>) {
    crate::gameinput_shim::publish(pad, keyboard);
    let (keys, its) = crate::engine::external_readings().unwrap_or_default();
    let chained = crate::gameinput_shim::pad_is_chained();
    (keys, its.map(|its| if chained { its } else { merged(&[Some(pad), Some(its)]) }))
}

/// What a wrapper in the shim's own tables makes of `pad` and `keyboard`; `None` where it gives no reading.
pub(crate) fn through_wrapper(pad: PadState, keyboard: Keys) -> (Option<Keys>, Option<PadState>) {
    crate::gameinput_shim::publish(pad, keyboard);
    crate::engine::external_readings().unwrap_or_default()
}

/// The frame could not be read: nothing is pressed in it.
pub(crate) fn nothing() -> Keys {
    THE_GAMES.store(false, Relaxed);
    crate::gameinput_shim::publish(PadState::REST, Keys::default());
    lock(&SHOWN).next(PadState::REST);
    Keys::default()
}

#[cfg(test)]
pub(crate) fn show(pad: PadState) {
    lock(&SHOWN).next(pad);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed_frame() -> (Given, PadState) {
        let pad = PadState { buttons: A | crate::pad::CREATE, right_x: 0.5, ..PadState::REST };
        let typed = PadState { buttons: B, left_y: 1.0, ..PadState::REST };
        let given = Given { pad, typed, keyboard: [b'W'].into_iter().collect() };
        (given, with_keys(pad, &typed))
    }

    /// What the shim answers when nothing changes it.
    fn read_back(published: PadState) -> PadState {
        PadState { buttons: published.buttons & !crate::pad::OURS, ..published }
    }

    #[test]
    fn a_wrapper_that_changes_nothing_leaves_the_keys_pad_typed() {
        let (mut given, published) = typed_frame();
        let before = given;
        given.take_wrapped(published, (Some(before.keyboard), Some(read_back(published))));
        assert_eq!(given, before);
        given.take_wrapped(published, (None, None));
        assert_eq!(given, before);
    }

    #[test]
    fn what_a_wrapper_changes_is_taken_and_our_buttons_stay() {
        let (mut given, published) = typed_frame();
        let its = PadState { buttons: X, ..PadState::REST };
        let keyboard: Keys = [b'E'].into_iter().collect();
        given.take_wrapped(published, (Some(keyboard), Some(its)));
        assert_eq!(given, Given { pad: PadState { buttons: X | crate::pad::CREATE, ..its }, typed: PadState::REST, keyboard });
    }

    #[test]
    fn a_wrappers_pad_and_keys_are_taken_each_on_their_own() {
        let (mut given, published) = typed_frame();
        let before = given;
        given.take_wrapped(published, (Some(Keys::default()), Some(read_back(published))));
        assert_eq!(given, Given { keyboard: Keys::default(), ..before });

        let (mut given, published) = typed_frame();
        given.take_wrapped(published, (Some(before.keyboard), Some(PadState::REST)));
        let pad = PadState { buttons: crate::pad::CREATE, ..PadState::REST };
        assert_eq!(given, Given { pad, typed: PadState::REST, keyboard: before.keyboard });
    }

    #[test]
    fn prompts_follow_new_physical_activity_instead_of_held_buttons() {
        let rest = PadState::REST;
        let held = PadState { buttons: A, ..rest };
        assert_eq!(prompt_pad([rest; 2], [held, rest]), Some(LastInput::Pad));
        assert_eq!(prompt_pad([held, rest], [held, rest]), None);
        assert_eq!(prompt_pad([held, rest], [held, held]), Some(LastInput::PlayStationPad));
        assert_eq!(prompt_pad([held; 2], [held; 2]), None);
        let new = PadState { buttons: A | MENU, ..rest };
        assert_eq!(prompt_pad([held; 2], [new, held]), Some(LastInput::Pad));
        let stick = PadState { right_x: 0.26, ..rest };
        assert_eq!(prompt_pad([rest, PadState { right_x: 0.24, ..rest }], [rest, stick]), Some(LastInput::PlayStationPad));
        assert_eq!(prompt_pad([rest, stick], [rest, PadState { right_x: 0.27, ..rest }]), None);
    }

    #[test]
    fn background_pads_are_opt_in() {
        assert!(!parse_background(None));
        assert!(!parse_background(Some("")));
        assert!(!parse_background(Some("0")));
        assert!(parse_background(Some("1")));
        assert!(parse_background(Some(" ON ")));
    }
    use crate::pad::{B, X};
    use crate::playstation::Mode;

    const PRESSED: PadState = PadState { buttons: A, left_trigger: 0.5, left_x: -0.75, ..PadState::REST };

    fn frame(reader: &mut Reader, focused: bool, now: u64, reports: &[(u64, PadState)]) -> PadState {
        reader.pads(Mode::Auto, focused, now, |out| out.extend_from_slice(reports)).all
    }

    #[test]
    fn a_short_camera_chord_cannot_reappear_as_a_queued_tap() {
        use crate::pad::DOWN;
        let mut r = Reader::new(None);
        r.camera(Bind::SquareDpadDown, true);
        let mut poll = |at, buttons, read: bool| {
            r.pads[0] = Some(PadState { buttons, ..PadState::REST });
            let sample = frame(&mut r, true, at, &[]);
            let pad = r.taps.poll(sample, true, at);
            if !read { return (0, Vec::new()); }
            r.taps.read(pad);
            let (shown, asked) = r.asks(false, pad, Instant::now());
            (shown.buttons, asked)
        };
        poll(0, 0, true);
        poll(1, DOWN, false);
        poll(2, X | DOWN | A, false);
        poll(3, DOWN, false);
        assert_eq!(poll(4, 0, true), (A, vec![Asked::FirstPersonSession]));
        assert_eq!(poll(5, 0, true), (0, vec![]));
        assert_eq!(poll(6, X, true), (X, vec![]));
    }

    #[test]
    fn a_touch_counts_when_the_window_is_in_front() {
        FOCUSED.store(false, Relaxed);
        touched();
        assert_eq!(untouched_for(), None, "in another window");
        FOCUSED.store(true, Relaxed);
        assert_eq!(untouched_for(), None, "the window in front is no touch");
        touched();
        let at_once = untouched_for().expect("a touch");
        std::thread::sleep(Duration::from_millis(30));
        FOCUSED.store(false, Relaxed);
        touched();
        let later = untouched_for().expect("a touch");
        FOCUSED.store(true, Relaxed);
        assert!(at_once < Duration::from_secs(5) && later >= at_once + Duration::from_millis(25), "{at_once:?}, {later:?}");
    }

    #[test]
    fn a_free_mouse_counts_once_it_moves_or_its_wheel_turns() {
        let at = |x: i16, y: i16| (isize::from(y) << 16) | (x as u16 as isize);
        let mut mouse = FreeMouse::NEW;
        let mut moves = |x, y| mouse.is_used(wm::WM_MOUSEMOVE, at(x, y));
        assert!(!moves(500, 300), "a first message says where the cursor is, not that it moved");
        assert!(!moves(500, 300), "Windows says so of a cursor at rest too");
        assert!(!moves(502, 299) && !moves(499, 301), "a knock on the desk");
        assert!(moves(504, 300));
        assert!(!moves(505, 300), "from where it counted last");
        assert!(moves(505, 304));
        // Left of the window and above it.
        assert!(moves(-3, -2) && !moves(-4, -2));
        assert!(moves(i16::MIN, i16::MIN) && moves(i16::MAX, i16::MAX), "cursor warps cannot overflow the distance check");
        assert!(mouse.is_used(wm::WM_MOUSEWHEEL, 0) && mouse.is_used(wm::WM_MOUSEHWHEEL, 0));
        assert!(!mouse.is_used(wm::WM_SETCURSOR, 0) && !mouse.is_used(wm::WM_PAINT, 0));
    }

    #[test]
    fn the_start_screen_is_answered_until_the_world_is_there() {
        let at = |ms, world| answers(true, Duration::from_millis(ms), world);
        assert_eq!([0, 1799, 1800, 1999, 2000, 3900].map(|ms| at(ms, false)), [false, false, true, true, false, true]);
        assert!(!at(1900, true) && !answers(false, Duration::from_millis(1900), false));
    }

    #[test]
    fn a_pad_is_read_in_its_frame() {
        let mut reader = Reader::new(None);
        assert_eq!(frame(&mut reader, true, 0, &[]), PadState::REST);
        assert!(reader.motors.is_empty());
        reader.pads[2] = Some(PRESSED);
        assert_eq!(frame(&mut reader, true, 16_667, &[]), PRESSED);
        assert_eq!(reader.motors, [MotorTarget::Host(2)]);
    }

    #[test]
    fn a_pad_leaves_and_comes_back_in_another_place() {
        let mut reader = Reader::new(None);
        reader.pads[0] = Some(PRESSED);
        assert_eq!(frame(&mut reader, true, 0, &[]), PRESSED);
        reader.pads[0] = None;
        assert_eq!(frame(&mut reader, true, 16_667, &[]), PadState::REST);
        assert!(reader.motors.is_empty());
        reader.pads[3] = Some(PRESSED);
        assert_eq!(frame(&mut reader, true, 33_333, &[]), PRESSED);
        assert_eq!(reader.motors, [MotorTarget::Host(3)]);
        // A PlayStation pad comes back with a new number.
        reader.pads[3] = None;
        for (id, begins) in [(7, 1_000_000), (9, 2_000_000)] {
            assert_eq!(frame(&mut reader, true, begins, &[(id, PRESSED)]).buttons, A, "at once: no other pad could be the same finger's");
            assert_eq!(reader.motors, [MotorTarget::Hid(id)]);
            assert_eq!(frame(&mut reader, true, begins + 16_667, &[]), PadState::REST);
        }
    }

    #[test]
    fn without_the_focus_everything_is_let_go_and_no_motor_turns() {
        for mode in [Mode::Auto, Mode::Native, Mode::Both, Mode::Off] {
            let mut reader = Reader::new(None);
            let frame = |reader: &mut Reader, focused, now| {
                let pads = reader.pads(mode, focused, now, |out| out.push((1, PadState { buttons: X, ..PadState::REST })));
                (pads.all, pads.used)
            };
            reader.pads[1] = Some(PRESSED);
            frame(&mut reader, true, 0);
            let (there, _) = frame(&mut reader, true, 50_000);
            assert_ne!(there, PadState::REST);
            assert!(!reader.motors.is_empty());
            assert_eq!(frame(&mut reader, false, 66_667), (PadState::REST, None));
            assert!(reader.motors.is_empty(), "{mode:?}");
            assert_eq!(frame(&mut reader, true, 83_333).0, there);
            assert!(!reader.motors.is_empty());
        }
    }

    #[test]
    fn a_panel_of_ours_has_the_pad_and_the_button_that_closed_it() {
        let mut reader = Reader::new(None);
        let stick = PadState { left_x: 0.5, ..PadState::REST };
        let with = |buttons| PadState { buttons, ..stick };
        assert_eq!(reader.game_pad(false, with(A)), with(A));
        assert_eq!(reader.game_pad(true, with(A)), PadState::REST);
        // B closes the panel, and stays down for a while.
        assert_eq!(reader.game_pad(false, with(A | B)), with(A));
        assert_eq!(reader.game_pad(false, with(B)), stick);
        assert_eq!(reader.game_pad(false, stick), stick);
        assert_eq!(reader.game_pad(false, with(B)), with(B));
    }

    const STILL: [f32; 2] = [0.0; 2];

    fn enter() -> Keys {
        Keys::from_iter([ENTER])
    }

    fn typed_a() -> Given {
        Given { pad: PadState::REST, typed: PadState { buttons: A, ..PadState::REST }, keyboard: Keys::default() }
    }

    /// One frame in a menu: what the game gets of `given`, and what was asked about it.
    fn looked(r: &mut Reader, mut given: Given, down: Keys, cursor: [f32; 2], look: Look) -> (Given, (bool, bool)) {
        let mut asked = None;
        let all = given.pad;
        r.look(&mut given, (all, down), true, cursor, || true, |confirms, held| {
            asked = Some((confirms, held));
            look
        });
        (given, asked.unwrap())
    }

    /// The keyboard's part of a frame, without bindings.
    fn keyboard(r: &mut Reader, down: Keys) -> Given {
        let keyboard = r.keys.pass(false, down);
        Given { pad: PadState::REST, typed: r.typed(None, keyboard), keyboard }
    }

    fn nothing() -> Given {
        Given { pad: PadState::REST, typed: PadState::REST, keyboard: Keys::default() }
    }

    #[test]
    fn enter_confirms_after_a_pad_was_used_and_the_game_does_not_get_it_if_it_is_ours() {
        for pad_used in [true, false] {
            let mut r = Reader { pad_used, ..Reader::new(None) };
            let given = keyboard(&mut r, enter());
            assert_eq!(given.typed.buttons & A != 0, !pad_used);
            assert_eq!(looked(&mut r, given, enter(), STILL, Look::Ours), (nothing(), (true, true)));
            // Still held, it is no other press, and not the game's either.
            let given = keyboard(&mut r, enter());
            assert_eq!(looked(&mut r, given, enter(), STILL, Look::Games), (nothing(), (false, true)));
            let given = keyboard(&mut r, Keys::default());
            assert_eq!(looked(&mut r, given, Keys::default(), STILL, Look::Games), (nothing(), (false, false)));
            // The next one is the game's if nobody else wants it.
            let given = keyboard(&mut r, enter());
            assert_eq!(looked(&mut r, given, enter(), STILL, Look::Games), (given, (true, true)));
        }
    }

    #[test]
    fn enter_that_is_bound_to_nothing_confirms_too() {
        let mut r = Reader::new(None);
        let given = Given { typed: r.typed(Some(PadState::REST), enter()), keyboard: enter(), ..nothing() };
        assert_eq!(looked(&mut r, given, enter(), STILL, Look::Ours), (nothing(), (true, true)));
    }

    #[test]
    fn keys_that_do_not_confirm_and_presses_of_the_games_pass_unchanged() {
        let mut r = Reader { pad_used: true, ..Reader::new(None) };
        let text: Keys = b"HI ".iter().copied().collect();
        let given = Given { keyboard: text, ..nothing() };
        assert_eq!(looked(&mut r, given, text, STILL, Look::Games), (given, (false, true)));
        let given = Given { pad: PRESSED, typed: PadState { buttons: X, ..PadState::REST }, keyboard: text.or(enter()) };
        assert_eq!(looked(&mut r, given, text, STILL, Look::Games), (given, (true, true)));
        assert_eq!(looked(&mut r, given, text, STILL, Look::Games), (given, (false, true)), "held on");
    }

    #[test]
    fn enter_is_a_press_of_its_own_while_a_is_held() {
        let mut r = Reader::new(None);
        assert_eq!(looked(&mut r, typed_a(), Keys::default(), STILL, Look::Games).1, (true, true));
        assert_eq!(looked(&mut r, typed_a(), Keys::default(), STILL, Look::Games).1, (false, true));
        let both = Given { keyboard: enter(), ..typed_a() };
        assert_eq!(looked(&mut r, both, enter(), STILL, Look::Ours), (nothing(), (true, true)));
    }

    #[test]
    fn a_click_that_is_ours_stays_ours_after_the_button_was_let_go() {
        let mut r = Reader::new(None);
        let none = Keys::default();
        assert_eq!(looked(&mut r, typed_a(), none, STILL, Look::Ours), (nothing(), (true, true)));
        // The click's A goes on for a moment: it counts as held, and the game sees none of it.
        assert_eq!(looked(&mut r, typed_a(), none, STILL, Look::Games), (nothing(), (false, true)));
        assert_eq!(looked(&mut r, nothing(), none, STILL, Look::Games), (nothing(), (false, false)));
        assert_eq!(looked(&mut r, typed_a(), none, STILL, Look::Games), (typed_a(), (true, true)));
        // The game leaves its menu by Menu alone.
        let menu = Given { pad: PadState { buttons: MENU, ..PadState::REST }, ..nothing() };
        assert_eq!(looked(&mut r, Given { keyboard: enter(), ..typed_a() }, none, STILL, Look::Menu).0, menu);
    }

    #[test]
    fn a_click_waits_until_what_is_under_the_cursor_is_selected() {
        let mut r = Reader::new(None);
        let (none, there, on) = (Keys::default(), [0.2, 0.7], [0.3, 0.7]);
        assert_eq!(looked(&mut r, typed_a(), none, there, Look::Games), (nothing(), (false, true)));
        // One frame, even if the mouse moves on; and it is not lost if it was a short one.
        assert_eq!(looked(&mut r, nothing(), none, on, Look::Games), (typed_a(), (true, false)));
        assert_eq!(looked(&mut r, nothing(), none, on, Look::Games), (nothing(), (false, false)));
        // A longer one is one press.
        looked(&mut r, typed_a(), none, there, Look::Games);
        assert_eq!(looked(&mut r, typed_a(), none, there, Look::Games), (typed_a(), (true, true)));
        assert_eq!(looked(&mut r, typed_a(), none, on, Look::Games), (typed_a(), (false, true)));
        looked(&mut r, nothing(), none, on, Look::Games);
        // Without a move it does not wait, and nor does any press outside the menus.
        assert_eq!(looked(&mut r, typed_a(), none, on, Look::Games), (typed_a(), (true, true)));
        let mut c = Confirms::default();
        assert_eq!(c.step(true, TYPED_A, there, || false), (TYPED_A, true));
        // What waits is dropped when something of ours takes the input.
        let mut c = Confirms::default();
        assert_eq!(c.step(true, TYPED_A, there, || true), (0, false));
        assert_eq!(c.step(false, 0, there, || true), (0, false));
        assert_eq!(c.step(true, 0, there, || true), (0, false));
    }

    #[test]
    fn a_pads_confirm_does_not_wait_for_the_cursor() {
        let mut r = Reader::new(None);
        let press = Given { pad: PadState { buttons: A, ..PadState::REST }, ..nothing() };
        assert_eq!(looked(&mut r, press, Keys::default(), [0.2, 0.7], Look::Games), (press, (true, true)));
        assert_eq!(looked(&mut r, press, Keys::default(), [0.3, 0.7], Look::Games), (press, (false, true)), "one press");
        assert_eq!(looked(&mut r, nothing(), Keys::default(), [0.4, 0.7], Look::Games), (nothing(), (false, false)));
    }

    #[test]
    fn a_pads_combination_opens_the_menu_and_the_game_sees_none_of_it() {
        use crate::hotkeys::{CREATE, TOUCHPAD};
        use crate::pad::{MENU, VIEW};
        let mut reader = Reader { opens: true, ..Reader::new(None) };
        let begin = Instant::now();
        let mut at = |ms, out, buttons| {
            let (pad, asked) = reader.asks(out, PadState { buttons, ..PadState::REST }, begin + Duration::from_millis(ms));
            (pad.buttons, asked)
        };
        assert_eq!(at(0, false, VIEW), (0, vec![]));
        assert_eq!(at(16, false, VIEW | MENU | A), (A, vec![Asked::Menu]));
        assert_eq!(at(32, true, VIEW | MENU), (0, vec![]));
        assert_eq!(at(48, true, 0), (0, vec![]));
        assert_eq!(at(500, true, CREATE | MENU), (0, vec![Asked::Menu]), "it closes it too");
        assert_eq!(at(600, false, 0), (0, vec![]));
        assert_eq!(at(700, false, CREATE | TOUCHPAD | VIEW), (0, vec![Asked::FirstPerson]));
        at(800, true, 0);
        assert_eq!(at(900, true, CREATE | TOUCHPAD | VIEW), (0, vec![]), "not behind the menu");
        // Unless they are asked for, the game has both buttons at once, and the menu is only closed so.
        let mut reader = Reader { opens: false, ..Reader::new(None) };
        let mut at = |ms, out| reader.asks(out, PadState { buttons: VIEW | MENU, ..PadState::REST }, begin + Duration::from_millis(ms));
        assert_eq!(at(0, false).1, vec![]);
        assert_eq!(at(10, false).0.buttons, VIEW | MENU);
        assert_eq!(at(20, true).1, vec![Asked::Menu]);
    }

    #[test]
    fn create_alone_opens_the_map_and_its_combinations_do_not() {
        use crate::hotkeys::{CREATE, TOUCHPAD};
        use crate::pad::VIEW;
        for opens in [false, true] {
            let mut reader = Reader { opens, create_is_view: true, ..Reader::new(None) };
            let begin = Instant::now();
            let mut at = |ms, out, buttons| {
                let (pad, asked) = reader.asks(out, PadState { buttons, ..PadState::REST }, begin + Duration::from_millis(ms));
                (pad.buttons, asked)
            };
            assert_eq!([at(0, false, CREATE), at(80, false, 0), at(200, false, 0)], [(0, vec![]), (VIEW, vec![]), (0, vec![])]);
            at(300, false, CREATE);
            assert_eq!(at(400, false, CREATE | TOUCHPAD | VIEW), (0, vec![Asked::FirstPerson]));
            assert_eq!([at(420, false, CREATE), at(440, false, 0)], [(0, vec![]), (0, vec![])]);
            // Pressed in our menu, and let go after it closed.
            assert_eq!([at(500, true, CREATE), at(520, false, CREATE), at(540, false, 0)], [(0, vec![]), (0, vec![]), (0, vec![])]);
        }
    }

    #[test]
    fn a_script_plays_without_the_focus_and_is_no_players_hand() {
        let mut reader = Reader::new(Some(crate::script::from_text("0s down A")));
        reader.script.as_mut().unwrap().advance(Instant::now(), 1, false);
        for focused in [true, false] {
            let pads = reader.pads(Mode::Auto, focused, 0, |_| {});
            assert_eq!((pads.all.buttons, pads.used), (A, None));
        }
        reader.pads[0] = Some(PadState { buttons: X, ..PadState::REST });
        let pads = reader.pads(Mode::Auto, true, 0, |_| {});
        assert_eq!((pads.all.buttons, pads.used), (A | X, Some(LastInput::Pad)));
    }

    #[test]
    fn the_state_before_is_the_last_that_was_another() {
        let mut shown = Shown { pad: PadState::REST, before: 0 };
        let with = |buttons, left_x| PadState { buttons, left_x, ..PadState::REST };
        shown.next(with(A, 0.0));
        shown.next(with(A, 0.0));
        assert_eq!((shown.pad.buttons, shown.before), (A, 0));
        shown.next(with(0, 0.0));
        shown.next(with(0, 0.0));
        assert_eq!((shown.pad.buttons, shown.before), (0, A));
        shown.next(with(0, 0.5));
        assert_eq!((shown.pad.buttons, shown.before), (0, 0));
    }

    /// Without the focus, so the keys' part is not in it ([`crate::keys`] measures that), and without PlayStation pads.
    #[test]
    #[ignore = "measures this computer"]
    fn a_whole_frame() {
        if !crate::alone(concat!(module_path!(), "::a_whole_frame"), &[("LARP_DUALSENSE", &"0"), ("LARP_MNK", &"0")]) {
            return;
        }
        begin(None);
        crate::xinput::start();
        rumble::start();
        let mut times: Vec<_> = (0..1000)
            .map(|_| {
                std::thread::sleep(std::time::Duration::from_millis(2));
                let begun = Instant::now();
                std::hint::black_box(next());
                begun.elapsed()
            })
            .collect();
        times.sort();
        println!("a frame: {:?} as a rule, {:?} one in a hundred, at worst {:?}", times[500], times[990], times[999]);
    }
}
