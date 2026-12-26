//! One frame's input, read as the frame begins.
//!
//! Pads, keys and mouse are read at one moment, on the thread that makes the frame, when the engine asks for the first of them
//! ([`crate::engine`]). Everything it asks afterwards is answered from that, so a press reaches the game in the very frame that reads it.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use crate::joined::{AutoHid, MotorTarget, any_pressed, joined_input, select_host_pads};
use crate::keys::{self, Kept, Keys};
use crate::chord_gate::Gate;
use crate::hotkeys::{Hotkeys, OURS};
use crate::pad::{A, LastInput, MENU, PADS, PadState, fallback, note_input, with_keys};
use crate::pad_bindings::Router;
use crate::script::Scripted;
use crate::taps::PadTaps;
use crate::{Asked, Look, flight, menumouse, mnk, pads, playstation, rumble, strength};

/// The game's window is in front. Until a frame has looked it counts as if it were.
static FOCUSED: AtomicBool = AtomicBool::new(true);
/// ... and nothing of ours has the input.
static THE_GAMES: AtomicBool = AtomicBool::new(false);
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

/// Whether this frame's input is the game's: its window is in front, and nothing of ours has the input.
pub(crate) fn is_the_games() -> bool {
    THE_GAMES.load(Relaxed)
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
    /// Which pad was used between the last frame and this one.
    used: Option<LastInput>,
    /// A pad was used: from then on a keyboard without bindings is a keyboard, and no stand-in for a pad.
    pad_used: bool,
    hotkeys: Hotkeys,
    bound: Router,
    gate: Gate,
    /// A combination of the pad opens our menu. (One that is open it always closes.)
    opens: bool,
    buttons: Kept,
    keys: Kept,
    /// Something of ours had the input in the frame before.
    out: bool,
    /// The next frame shows every press since this one, not only the last.
    every_press: bool,
    /// The keyboard in the frame before.
    held: Keys,
}

/// What all pads together read, and which kind of them the player is using.
struct Pads {
    all: PadState,
    used: Option<LastInput>,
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
            used: None,
            pad_used: false,
            hotkeys: Hotkeys::from_env(),
            bound: Router::default(),
            gate: Gate::default(),
            opens: crate::chord_gate::wanted(),
            buttons: Kept::default(),
            keys: Kept::default(),
            out: false,
            every_press: false,
            held: Keys::default(),
        }
    }

    /// The pads' part of a frame, after the Xbox pads were read; `read` reads the PlayStation pads.
    fn pads(&mut self, mode: playstation::Mode, focused: bool, now: u64, read: impl FnOnce(&mut Vec<(u64, PadState)>)) -> Pads {
        self.auto.sample(mode, &self.pads, now, &mut self.reports, read);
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
        // The script plays on the first pad, for runs nobody plays: without the focus too, and it is no player's hand.
        if let Some(script) = &self.script {
            pads[0] = Some(script.over(pads[0].unwrap_or_default()));
        }
        let hid = self.reports.first().map(|&(_, pad)| pad);
        let used = select_host_pads(mode, &mut pads, active, hid);
        Pads { all: joined_input(mode, &pads, hid), used }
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
        self.pads = pads::read(&mut self.xbox);
        let now = self.began.elapsed().as_micros() as u64;
        let Pads { all, used } = self.pads(playstation::mode(), !pads::left_out(), now, playstation_pads);
        self.gyro(crate::gyro::host_allows());
        self.used = used.or(self.used);
        self.taps.poll(all, true, now);
    }

    /// What the pads' buttons do that is not the game's, and what is left of them for it or for a panel of ours (`out`).
    fn asks(&mut self, out: bool, mut pad: PadState, now: Instant) -> (PadState, Vec<Asked>) {
        let mut asked = Vec::new();
        self.hotkeys.step(&mut pad, &mut asked);
        self.bound.turn(&mut pad, out, now, &mut asked);
        if !(self.opens || out) {
            self.gate = Gate::default();
        } else if self.gate.step(&mut pad, now) {
            asked.push(Asked::Menu);
        }
        pad.buttons &= !OURS;
        if out {
            asked.retain(|asked| *asked != Asked::FirstPerson);
        }
        (pad, asked)
    }

    /// The game's part of what the pads read, nothing while something of ours has the input (`out`).
    fn game_pad(&mut self, out: bool, all: PadState) -> PadState {
        let buttons = self.buttons.pass_buttons(out, all.buttons & !OURS);
        if out { PadState::REST } else { PadState { buttons, ..all } }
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
            std::thread::sleep(EVERY);
            // (The frame reads for itself what it needs; it is not waited for.)
            if (is_the_games() || crate::gyro::mode() != 0)
                && let Ok(mut reader) = READER.try_lock()
                && let Some(reader) = reader.as_mut()
            {
                if is_the_games() {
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

    let mut guard = lock(&READER);
    let reader = guard.get_or_insert_with(|| Reader::new(None));
    if let Some(script) = &mut reader.script {
        script.advance(Instant::now(), made, world);
    }
    reader.pads = pads::read(&mut reader.xbox);
    let now = reader.began.elapsed().as_micros() as u64;
    let Pads { all, used } = reader.pads(playstation::mode(), focused && !pads::left_out(), now, playstation_pads);
    rumble::route(&reader.motors);
    let games = focused && !out;
    reader.gyro(games);
    let used = used.or(reader.used.take().filter(|_| games));
    let all = reader.taps.poll(all, games, now);
    reader.taps.read(all);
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
    let held = keys::frame(passed, if reader.every_press { keys::ALL } else { keys::LAST });
    menumouse::on_keys(held, std::mem::replace(&mut reader.held, held), crate::mouselook::ui_mode);
    mnk::update_pad_cursor(all.pressed(), !down.is_empty());
    let typed = mnk::sample(window.filter(|_| !out), keys::was_unfocused(), held, passed.buttons());
    reader.every_press = typed.as_ref().is_some_and(|typed| typed.retain_taps);
    let mut keyboard = held.without(keys::MOUSE);
    let mut typed = match typed {
        Some(typed) => typed.pad,
        None if reader.pad_used => PadState::REST,
        None => fallback(keyboard),
    };
    match crate::first_look((pad.buttons | typed.buttons) & A != 0, all.buttons & A != 0 || !down.is_empty()) {
        Look::Games => {}
        Look::Ours => {
            // (What is held now is the game's again only once it was let go.)
            (pad, typed, keyboard) = (reader.game_pad(true, all), PadState::REST, reader.keys.pass(true, down));
            reader.out = true;
            keys::forget_all();
            THE_GAMES.store(false, Relaxed);
        }
        Look::Menu => pad.buttons |= MENU,
    }
    if !pad.pressed() && (!keyboard.is_empty() || typed.pressed()) {
        note_input(LastInput::KeyboardMouse);
    }
    lock(&SHOWN).next(with_keys(pad, &typed));
    drop(guard);
    asked.into_iter().for_each(crate::ask);
    keyboard
}

/// The frame could not be read: nothing is pressed in it.
pub(crate) fn nothing() -> Keys {
    THE_GAMES.store(false, Relaxed);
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
    use crate::pad::{B, X};
    use crate::playstation::Mode;

    const PRESSED: PadState = PadState { buttons: A, left_trigger: 0.5, left_x: -0.75, ..PadState::REST };

    fn frame(reader: &mut Reader, focused: bool, now: u64, reports: &[(u64, PadState)]) -> PadState {
        reader.pads(Mode::Auto, focused, now, |out| out.extend_from_slice(reports)).all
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
