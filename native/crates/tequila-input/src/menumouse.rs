//! The mouse on the title's menus and map, ported from Darner's
//! `gameinput.rs` (v2026.12.04.01): the system cursor shows and points.
//!
//! On a menu the item under the cursor is selected (`mouselook`'s screen
//! hook), left click is A, right click B, the wheel the d-pad's up and
//! down, the side buttons the shoulders. On the map the cursor is the map's
//! own: dragging with the left (or middle) button pans it 1:1, the wheel
//! zooms about the cursor, a left click (no drag) is A (a waypoint), right
//! click B, a middle click X.
//!
//! The window's thread feeds it (`window_message`), each frame takes the pad
//! it makes (`pad`), the title's map and menu threads take the cursor, drag
//! and zoom (`mouselook`).

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use crate::keys::{Keys, MOUSE};
use crate::pad::{A, B, DOWN, LEFT_SHOULDER, PadState, RIGHT_SHOULDER, UP, X};

/// What the mouse is for now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UiMode {
    /// The world (or no hooks): not the menus'.
    #[default]
    None,
    Menu,
    Map,
}

/// Drag past this (squared pixels) before the map pans.
const DRAG_THRESHOLD_SQ: i32 = 16;
// WM_MOUSEMOVE carries the button state at the time of the move.
const MK_LBUTTON: usize = 0x0001;
const MK_MBUTTON: usize = 0x0010;
/// Client-pixel motion squared required on the open map before mouse takes over the map cursor
/// (ignores stationary/synthetic `WM_MOUSEMOVE` messages when a gamepad user opens the map).
const MAP_CURSOR_ACTIVATE_SQ: i32 = 4;
/// How long a click's button is pressed.
const PULSE: Duration = Duration::from_millis(80);
/// A frame longer than that shows it anyway, if the click is no older than this.
const LATE: Duration = Duration::from_millis(500);
/// A wheel notch on a menu: pressed this long, then let go this long.
const WHEEL_PULSE: Duration = Duration::from_millis(70);
const WHEEL_GAP: Duration = Duration::from_millis(40);

/// One drag step since the map last took one: where the cursor was and is
/// (normalized to the client area), and by how many pixels it moved.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DragStep {
    pub prev_norm: [f32; 2],
    pub cur_norm: [f32; 2],
    pub dx_px: i32,
    pub dy_px: i32,
}

static CURSOR_X: AtomicU32 = AtomicU32::new(0x3f00_0000);
static CURSOR_Y: AtomicU32 = AtomicU32::new(0x3f00_0000);
static HOVER_SEQ: AtomicU64 = AtomicU64::new(0);
static HOVER_TAKEN: AtomicU64 = AtomicU64::new(0);
static MAP_MOVE_SEQ: AtomicU64 = AtomicU64::new(0);
static MAP_MOVE_TAKEN: AtomicU64 = AtomicU64::new(0);
static MAP_CURSOR_ACTIVE: AtomicBool = AtomicBool::new(false);
static ZOOM_WHEEL: AtomicI32 = AtomicI32::new(0);
static DRAG: Mutex<Option<DragStep>> = Mutex::new(None);
/// A PlayStation pad's touchpad on the map, since the map last took it: the
/// pan (normalized to the screen) and the zoom (wheel units). From GIN TONIC
/// AMERICA / VODKA 0.9.2's `gameinput/menumouse.rs` (GPL-3.0-or-later).
static TOUCH: Mutex<([f32; 2], i32)> = Mutex::new(([0.0; 2], 0));

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The cursor, normalized to the client area (0..1 each way).
pub fn cursor_norm() -> [f32; 2] {
    [f32::from_bits(CURSOR_X.load(Ordering::Relaxed)), f32::from_bits(CURSOR_Y.load(Ordering::Relaxed))]
}

/// The cursor, if it moved since a menu last took it.
pub fn take_hover_if_moved() -> Option<[f32; 2]> {
    let seq = HOVER_SEQ.load(Ordering::Acquire);
    (HOVER_TAKEN.swap(seq, Ordering::AcqRel) != seq).then(cursor_norm)
}

/// The cursor on the map, if the mouse moved since the map last took it.
pub fn take_map_cursor_if_moved() -> Option<[f32; 2]> {
    let seq = MAP_MOVE_SEQ.load(Ordering::Acquire);
    if !map_cursor_active() {
        MAP_MOVE_TAKEN.store(seq, Ordering::Release);
        return None;
    }
    (MAP_MOVE_TAKEN.swap(seq, Ordering::AcqRel) != seq).then(cursor_norm)
}

/// The map's cursor follows the mouse (it moved, clicked or scrolled on the map).
pub fn map_cursor_active() -> bool {
    MAP_CURSOR_ACTIVE.load(Ordering::Relaxed)
}

pub fn set_map_cursor_active(on: bool) {
    MAP_CURSOR_ACTIVE.store(on, Ordering::Relaxed);
}

/// The wheel's delta on the map since it was last taken (positive: in).
pub fn take_zoom_wheel() -> i32 {
    ZOOM_WHEEL.swap(0, Ordering::AcqRel)
}

/// The drag since it was last taken.
pub fn take_drag() -> Option<DragStep> {
    lock(&DRAG).take()
}

/// The touchpad moved the map by `pan` (normalized, the way the finger went)
/// and zoomed it by `zoom` (wheel units). `LARP_DS_TOUCH_INVERT=1`: the finger
/// pulls the map along instead of moving across it.
pub(super) fn touch_map(pan: [f32; 2], zoom: i32) {
    if (pan == [0.0; 2] && zoom == 0) || !pan.iter().all(|v| v.is_finite()) {
        return;
    }
    on_pad_activity();
    // (The finger is no button and no stick: nothing else says that somebody is there.)
    crate::frame::touched();
    static PULLS: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        std::env::var("LARP_DS_TOUCH_INVERT").is_ok_and(|v| matches!(v.trim(), "1" | "on" | "true" | "yes"))
    });
    let way = if *PULLS { 1.0 } else { -1.0 };
    let mut touch = lock(&TOUCH);
    touch.0[0] += pan[0] * way;
    touch.0[1] += pan[1] * way;
    touch.1 = touch.1.saturating_add(zoom);
}

/// The touchpad's drag and zoom since they were last taken.
pub fn take_touch() -> (Option<DragStep>, i32) {
    let (pan, zoom) = std::mem::replace(&mut *lock(&TOUCH), ([0.0; 2], 0));
    let step = (pan != [0.0; 2]).then(|| DragStep {
        prev_norm: [0.5; 2],
        cur_norm: [0.5 + pan[0], 0.5 + pan[1]],
        dx_px: (pan[0] * 1920.0).round() as i32,
        dy_px: (pan[1] * 1080.0).round() as i32,
    });
    (step, zoom)
}

fn clear_map_inputs() {
    ZOOM_WHEEL.store(0, Ordering::Relaxed);
    *lock(&DRAG) = None;
    MAP_MOVE_TAKEN.store(MAP_MOVE_SEQ.load(Ordering::Acquire), Ordering::Release);
    *lock(&TOUCH) = ([0.0; 2], 0);
}

/// Discard any gesture interrupted by focus loss or a panel of ours.
pub(super) fn cancel() {
    lock(&UI).sync(UiMode::None);
    // A hover or map move waiting for the title's next frame belongs to the old screen.
    HOVER_TAKEN.store(HOVER_SEQ.load(Ordering::Acquire), Ordering::Release);
    MAP_MOVE_TAKEN.store(MAP_MOVE_SEQ.load(Ordering::Acquire), Ordering::Release);
}

/// Real host gamepad input arrived: yield the map cursor back to the controller
/// immediately so a resting Windows cursor never blocks gamepad map navigation.
pub(super) fn on_pad_activity() {
    let was_cursor = MAP_CURSOR_ACTIVE.swap(false, Ordering::Relaxed);
    let had_wheel = ZOOM_WHEEL.swap(0, Ordering::Relaxed) != 0;
    MAP_MOVE_TAKEN.store(MAP_MOVE_SEQ.load(Ordering::Acquire), Ordering::Release);
    if !was_cursor && !had_wheel {
        return;
    }
    let mut ui = lock(&UI);
    let mode = ui.mode;
    *ui = Ui { mode, ..Default::default() };
    *lock(&DRAG) = None;
}

#[derive(Clone, Copy, Debug, Default)]
struct Held {
    down: bool,
    origin: (i32, i32),
    last: (i32, i32),
    origin_norm: [f32; 2],
    last_norm: [f32; 2],
    dragged: bool,
}

impl Held {
    fn release(&mut self) -> bool {
        let was = std::mem::take(self);
        was.down && !was.dragged
    }

    fn press(&mut self, at: (i32, i32), norm: [f32; 2]) {
        *self = Held { down: true, origin: at, last: at, origin_norm: norm, last_norm: norm, dragged: false };
    }

    /// The pixels moved and the step's start, `None` short of a drag.
    fn moved(&mut self, at: (i32, i32), norm: [f32; 2]) -> Option<((i32, i32), [f32; 2])> {
        if !self.down {
            return None;
        }
        let from = if self.dragged {
            (self.last, self.last_norm)
        } else {
            let (dx, dy) = (at.0 - self.origin.0, at.1 - self.origin.1);
            if dx * dx + dy * dy < DRAG_THRESHOLD_SQ {
                return None;
            }
            self.dragged = true;
            (self.origin, self.origin_norm)
        };
        self.last = at;
        self.last_norm = norm;
        Some(((at.0 - from.0.0, at.1 - from.0.1), from.1))
    }
}

/// A newly pressed key takes navigation back from the mouse. Check the UI
/// only on a keyboard edge, never for a held key or a mouse button.
/// On the map a key that is only a `button` leaves the cursor to the mouse:
/// the title would centre it first, and set or remove a saved point there.
pub(super) fn on_keys(keys: Keys, previous: Keys, mode: impl FnOnce() -> UiMode, button: impl Fn(u8) -> bool) {
    let pressed = keys.without(previous).without(MOUSE);
    if pressed.is_empty() {
        return;
    }
    let yields = match mode() {
        UiMode::None => false,
        UiMode::Menu => true,
        UiMode::Map => pressed.iter().any(|vk| !button(vk)),
    };
    if yields {
        on_pad_activity();
    }
}

/// A click's button, since when, and whether a frame had it.
#[derive(Debug)]
struct Pulse {
    button: u32,
    at: Instant,
    shown: bool,
}

#[derive(Debug, Default)]
struct Ui {
    mode: UiMode,
    last_xy: Option<(i32, i32)>,
    lmb: Held,
    mmb: Held,
    rmb: bool,
    xb1: bool,
    xb2: bool,
    pulses: Vec<Pulse>,
    wheel_steps: i32,
    wheel_rest: i32,
    /// The wheel's press: up or down, and since when; then a gap until.
    wheel_now: Option<(bool, Instant)>,
    wheel_free_at: Option<Instant>,
}

static UI: Mutex<Ui> = Mutex::new(Ui {
    mode: UiMode::None,
    last_xy: None,
    lmb: Held { down: false, origin: (0, 0), last: (0, 0), origin_norm: [0.5; 2], last_norm: [0.5; 2], dragged: false },
    mmb: Held { down: false, origin: (0, 0), last: (0, 0), origin_norm: [0.5; 2], last_norm: [0.5; 2], dragged: false },
    rmb: false,
    xb1: false,
    xb2: false,
    pulses: Vec::new(),
    wheel_steps: 0,
    wheel_rest: 0,
    wheel_now: None,
    wheel_free_at: None,
});

impl Ui {
    fn poll_buttons(&mut self, buttons_held: u32) {
        let held = |vk: u32| buttons_held & (1 << vk) != 0;
        // A map click is emitted on button-up. The physical poll can see
        // a release before the window receives that message (#218,
        // @hodenbaer in #1201). Use the message order for map gestures.
        if self.mode != UiMode::Map && !held(1) {
            self.lmb = Held::default();
        }
        if !held(2) {
            self.rmb = false;
        }
        if !held(5) {
            self.xb1 = false;
        }
        if !held(6) {
            self.xb2 = false;
        }
    }

    fn map_move_buttons(&mut self, wparam: usize) {
        // If a release was lost outside the client area, the next move
        // must not drag the map or finish the old click.
        if wparam & MK_LBUTTON == 0 {
            self.lmb = Held::default();
        }
        if wparam & MK_MBUTTON == 0 {
            self.mmb = Held::default();
        }
    }

    fn note_move_xy(&mut self, x: i32, y: i32) -> bool {
        match self.last_xy {
            None => {
                self.last_xy = Some((x, y));
                false
            }
            Some((lx, ly)) => {
                let (dx, dy) = (x - lx, y - ly);
                if dx * dx + dy * dy >= MAP_CURSOR_ACTIVATE_SQ {
                    self.last_xy = Some((x, y));
                    true
                } else {
                    false
                }
            }
        }
    }

    fn pulse(&mut self, button: u32) {
        self.pulses.retain(|p| p.button != button);
        self.pulses.push(Pulse { button, at: Instant::now(), shown: false });
    }

    /// The clicks' buttons in the frame made at `now`.
    fn pulsed(&mut self, now: Instant) -> u32 {
        self.pulses.retain(|p| now.saturating_duration_since(p.at) < if p.shown { PULSE } else { LATE });
        self.pulses.iter_mut().fold(0, |all, p| {
            p.shown = true;
            all | p.button
        })
    }

    /// Follows the mode: a new mode starts clean (a button held across
    /// the change is never a click in it).
    fn sync(&mut self, mode: UiMode) {
        if self.mode != mode {
            *self = Ui { mode, ..Default::default() };
            clear_map_inputs();
            if mode != UiMode::Map {
                set_map_cursor_active(false);
            }
        }
    }
}

fn client(hwnd: *mut std::ffi::c_void) -> Option<(i32, i32)> {
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: a plain query on a window of this process.
    (unsafe { wm::GetClientRect(hwnd, &mut rect) } != 0 && rect.right > 0 && rect.bottom > 0)
        .then_some((rect.right, rect.bottom))
}

/// Where the title's interface lies in the window: left, top, width and height, of 1 (their bits).
static INTERFACE: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];

/// The interface is not all of the window: the window has another shape, or the picture is wider than the interface.
pub(super) fn interface_at(place: [f32; 4]) {
    INTERFACE.iter().zip(place).for_each(|(to, v)| to.store(v.to_bits(), Ordering::Relaxed));
}

fn interface() -> [f32; 4] {
    let place = [0, 1, 2, 3].map(|i| f32::from_bits(INTERFACE[i].load(Ordering::Relaxed)));
    if place[2] > 0.0 && place[3] > 0.0 { place } else { [0.0, 0.0, 1.0, 1.0] }
}

fn norm_at(x: i32, y: i32, size: (i32, i32)) -> [f32; 2] {
    let [left, top, width, height] = interface();
    let at = [x as f32 / size.0 as f32, y as f32 / size.1 as f32];
    [((at[0] - left) / width).clamp(0.0, 1.0), ((at[1] - top) / height).clamp(0.0, 1.0)]
}

/// The messages the menus do not take while the input is held out: a press or
/// a wheel turn then would queue a pulse, or leave a button held, that presses
/// the title's buttons afterwards. A button pressed then is not held after it;
/// its release is still taken.
fn ignored_while_held_out(message: u32) -> bool {
    matches!(
        message,
        wm::WM_LBUTTONDOWN | wm::WM_RBUTTONDOWN | wm::WM_MBUTTONDOWN | wm::WM_XBUTTONDOWN | wm::WM_MOUSEWHEEL
    )
}

/// A window message while the mouse is the menus' (`mode` not `None`):
/// the cursor's position, clicks, drags and the wheel. Returns whether it
/// was taken (the bindings do not see it).
pub(super) fn window_message(mode: UiMode, hwnd: *mut std::ffi::c_void, message: u32, wparam: usize, lparam: isize) -> bool {
    window_message_with_size(mode, client(hwnd), message, wparam, lparam)
}

fn window_message_with_size(mode: UiMode, size: Option<(i32, i32)>, message: u32, wparam: usize, lparam: isize) -> bool {
    let mut ui = lock(&UI);
    ui.sync(mode);
    if mode == UiMode::None {
        return false;
    }
    if crate::held_out() && ignored_while_held_out(message) {
        return true;
    }
    let at = ((lparam & 0xffff) as u16 as i16 as i32, ((lparam >> 16) & 0xffff) as u16 as i16 as i32);
    let norm = size.map_or_else(cursor_norm, |s| norm_at(at.0, at.1, s));
    let place = |norm: [f32; 2]| -> bool {
        let moved = cursor_norm() != norm;
        CURSOR_X.store(norm[0].to_bits(), Ordering::Relaxed);
        CURSOR_Y.store(norm[1].to_bits(), Ordering::Relaxed);
        if moved {
            HOVER_SEQ.fetch_add(1, Ordering::AcqRel);
        }
        moved
    };
    let map = mode == UiMode::Map;
    match message {
        wm::WM_MOUSEMOVE => {
            if map {
                ui.map_move_buttons(wparam);
                let already_active = map_cursor_active();
                let moved_enough = ui.note_move_xy(at.0, at.1);
                if !already_active && !moved_enough && !ui.lmb.down && !ui.mmb.down {
                    return false;
                }
                set_map_cursor_active(true);
                let step = ui.lmb.moved(at, norm).or_else(|| ui.mmb.moved(at, norm));
                if size.is_some() && ((!ui.lmb.down && !ui.mmb.down) || step.is_some()) && place(norm) {
                    MAP_MOVE_SEQ.fetch_add(1, Ordering::AcqRel);
                }
                if let Some(((dx, dy), prev)) = step {
                    let mut drag = lock(&DRAG);
                    match drag.as_mut() {
                        Some(s) => {
                            s.cur_norm = norm;
                            s.dx_px = s.dx_px.saturating_add(dx);
                            s.dy_px = s.dy_px.saturating_add(dy);
                        }
                        None => *drag = Some(DragStep { prev_norm: prev, cur_norm: norm, dx_px: dx, dy_px: dy }),
                    }
                }
            } else if size.is_some() {
                place(norm);
            }
        }
        wm::WM_LBUTTONDOWN => {
            if map {
                if !map_cursor_active() {
                    if size.is_some() {
                        place(norm);
                    }
                    MAP_MOVE_SEQ.fetch_add(1, Ordering::AcqRel);
                }
                ui.lmb.press(at, norm);
                ui.last_xy = Some(at);
                set_map_cursor_active(true);
            } else {
                place(norm);
                ui.lmb.press(at, norm);
                ui.pulse(A);
            }
        }
        wm::WM_LBUTTONUP => {
            if ui.lmb.release() && map {
                ui.pulse(A);
            }
        }
        wm::WM_MBUTTONDOWN if map => {
            if !map_cursor_active() {
                if size.is_some() {
                    place(norm);
                }
                MAP_MOVE_SEQ.fetch_add(1, Ordering::AcqRel);
            }
            ui.last_xy = Some(at);
            set_map_cursor_active(true);
            ui.mmb.press(at, norm);
        }
        wm::WM_MBUTTONUP if map => {
            if ui.mmb.release() {
                ui.pulse(X);
            }
        }
        wm::WM_MBUTTONDOWN | wm::WM_MBUTTONUP => {}
        wm::WM_RBUTTONDOWN => {
            if map {
                set_map_cursor_active(true);
            }
            ui.rmb = true;
            ui.pulse(B);
        }
        wm::WM_RBUTTONUP => ui.rmb = false,
        wm::WM_XBUTTONDOWN | wm::WM_XBUTTONUP => {
            let down = message == wm::WM_XBUTTONDOWN;
            let (held, button) =
                if (wparam >> 16) & 0xffff == 2 { (&mut ui.xb2, RIGHT_SHOULDER) } else { (&mut ui.xb1, LEFT_SHOULDER) };
            *held = down;
            if down {
                ui.pulse(button);
            }
        }
        wm::WM_MOUSEWHEEL => {
            let delta = i32::from((wparam >> 16) as u16 as i16);
            if map && crate::mouselook::map_zoom_hooked() {
                set_map_cursor_active(true);
                ZOOM_WHEEL.fetch_add(delta, Ordering::Relaxed);
            } else {
                ui.wheel_rest += delta;
                let notches = ui.wheel_rest / 120;
                ui.wheel_rest %= 120;
                ui.wheel_steps = (ui.wheel_steps + notches).clamp(-16, 16);
            }
        }
        _ => return false,
    }
    true
}

/// The pad the mouse makes on the menus now; `buttons` the mouse buttons
/// held now (bits by virtual key), so a release the window missed lets go.
pub(super) fn pad(mode: UiMode, buttons_held: u32) -> PadState {
    let mut ui = lock(&UI);
    ui.sync(mode);
    if mode == UiMode::None {
        return PadState::default();
    }
    ui.poll_buttons(buttons_held);
    let now = Instant::now();
    let mut buttons = ui.pulsed(now);
    if mode == UiMode::Menu && ui.lmb.down {
        buttons |= A;
    }
    if ui.rmb {
        buttons |= B;
    }
    if ui.xb1 {
        buttons |= LEFT_SHOULDER;
    }
    if ui.xb2 {
        buttons |= RIGHT_SHOULDER;
    }
    // The wheel: one press per notch, a gap between.
    if let Some((_, since)) = ui.wheel_now
        && now.duration_since(since) >= WHEEL_PULSE
    {
        ui.wheel_now = None;
        ui.wheel_free_at = Some(now + WHEEL_GAP);
    }
    if ui.wheel_now.is_none() && ui.wheel_steps != 0 && ui.wheel_free_at.is_none_or(|t| now >= t) {
        let up = ui.wheel_steps > 0;
        ui.wheel_steps -= if up { 1 } else { -1 };
        ui.wheel_now = Some((up, now));
    }
    let mut pad = PadState { buttons, ..Default::default() };
    if let Some((up, _)) = ui.wheel_now {
        match mode {
            UiMode::Menu => pad.buttons |= if up { UP } else { DOWN },
            // The map without the zoom hook: the triggers zoom.
            _ => {
                if up {
                    pad.right_trigger = 1.0;
                } else {
                    pad.left_trigger = 1.0;
                }
            }
        }
    }
    pad
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_poll_before_the_map_receives_button_up_must_not_lose_the_click() {
        let mut ui = Ui { mode: UiMode::Map, ..Default::default() };
        ui.lmb.press((100, 100), [0.5; 2]);
        ui.mmb.press((100, 100), [0.5; 2]);
        // The poll sees the physical release before Windows dispatches either up message.
        ui.poll_buttons(0);
        assert!(ui.lmb.release());
        assert!(ui.mmb.release());
        assert!(!ui.lmb.release());
        assert!(!ui.mmb.release());
    }

    #[test]
    fn queued_drag_and_missed_release_do_not_set_waypoints() {
        let mut ui = Ui { mode: UiMode::Map, ..Default::default() };
        ui.lmb.press((100, 100), [0.5; 2]);
        ui.poll_buttons(0);
        ui.map_move_buttons(MK_LBUTTON);
        assert!(ui.lmb.moved((120, 120), [0.6; 2]).is_some());
        assert!(!ui.lmb.release());

        ui.lmb.press((100, 100), [0.5; 2]);
        ui.mmb.press((100, 100), [0.5; 2]);
        ui.map_move_buttons(0);
        assert!(ui.lmb.moved((120, 120), [0.6; 2]).is_none());
        assert!(ui.mmb.moved((120, 120), [0.6; 2]).is_none());
        assert!(!ui.lmb.release());
        assert!(!ui.mmb.release());
    }

    #[test]
    fn menu_hold_still_ends_even_when_button_up_is_lost() {
        let mut ui = Ui { mode: UiMode::Menu, ..Default::default() };
        ui.lmb.press((100, 100), [0.5; 2]);
        ui.poll_buttons(0);
        assert!(!ui.lmb.down);
    }

    #[test]
    fn presses_and_the_wheel_are_a_panels_but_releases_are_not() {
        for down in [wm::WM_LBUTTONDOWN, wm::WM_RBUTTONDOWN, wm::WM_MBUTTONDOWN, wm::WM_XBUTTONDOWN, wm::WM_MOUSEWHEEL] {
            assert!(ignored_while_held_out(down));
        }
        for other in [wm::WM_LBUTTONUP, wm::WM_RBUTTONUP, wm::WM_MBUTTONUP, wm::WM_XBUTTONUP, wm::WM_MOUSEMOVE] {
            assert!(!ignored_while_held_out(other));
        }
    }

    #[test]
    fn a_click_lasts_and_no_frame_is_too_long_for_it() {
        let mut ui = Ui { mode: UiMode::Menu, ..Default::default() };
        ui.pulse(A);
        let clicked = ui.pulses[0].at;
        let after = |ui: &mut Ui, ms| ui.pulsed(clicked + Duration::from_millis(ms));
        assert_eq!([after(&mut ui, 10), after(&mut ui, 79), after(&mut ui, 81)], [A, A, 0]);
        ui.pulse(B);
        let clicked = ui.pulses[0].at;
        let after = |ui: &mut Ui, ms| ui.pulsed(clicked + Duration::from_millis(ms));
        assert_eq!([after(&mut ui, 300), after(&mut ui, 316)], [B, 0]);
        ui.pulse(B);
        assert_eq!(after(&mut ui, 5000), 0);
    }

    // These tests exercise the shared window and poll state.
    static CURSOR_TEST: Mutex<()> = Mutex::new(());

    #[test]
    fn keyboard_recovers_map_cursor_only_on_a_new_press() {
        let _guard = lock(&CURSOR_TEST);
        let move_mouse = || {
            for x in [100, 110] {
                window_message(UiMode::Map, std::ptr::null_mut(), wm::WM_MOUSEMOVE, 0, x);
            }
            assert!(map_cursor_active());
        };
        move_mouse();
        ZOOM_WHEEL.store(120, Ordering::Relaxed);
        let of = |keys: &[u8]| -> Keys { keys.iter().copied().collect() };
        let down = 0x28;
        on_keys(of(&[down]), of(&[]), || UiMode::Map, |_| false);
        assert!(!map_cursor_active());
        assert_eq!(take_zoom_wheel(), 0);

        move_mouse();
        on_keys(of(&[down]), of(&[down]), || UiMode::Map, |_| false);
        assert!(map_cursor_active());
        on_keys(of(&[down, b'W']), of(&[down]), || UiMode::Map, |_| false);
        assert!(!map_cursor_active());
        cancel();
    }


    #[test]
    fn mouse_buttons_and_a_panels_navigation_leave_map_input_alone() {
        let _guard = lock(&CURSOR_TEST);
        let of = |keys: &[u8]| -> Keys { keys.iter().copied().collect() };
        set_map_cursor_active(true);
        on_keys(of(&[1, 2, 4, 5, 6]), of(&[]), || UiMode::Map, |_| false);
        assert!(map_cursor_active());
        // The world and a panel of ours both report UiMode::None.
        on_keys(of(&[0x28]), of(&[]), || UiMode::None, |_| false);
        assert!(map_cursor_active());
        on_keys(of(&[1, 0x28]), of(&[]), || UiMode::Menu, |_| false);
        assert!(!map_cursor_active());
    }

    #[test]
    fn a_button_key_acts_where_the_mouse_points_on_the_map() {
        let _guard = lock(&CURSOR_TEST);
        let of = |keys: &[u8]| -> Keys { keys.iter().copied().collect() };
        let space = 0x20;
        let button = |vk| vk == space;
        set_map_cursor_active(true);
        on_keys(of(&[space]), of(&[]), || UiMode::Map, button);
        assert!(map_cursor_active());
        // A key that moves the cursor takes it, alone or with a button's.
        on_keys(of(&[space, b'W']), of(&[space]), || UiMode::Map, button);
        assert!(!map_cursor_active());
        set_map_cursor_active(true);
        on_keys(of(&[space, b'W']), of(&[]), || UiMode::Map, button);
        assert!(!map_cursor_active());
        // A menu has no cursor to keep.
        set_map_cursor_active(true);
        on_keys(of(&[space]), of(&[]), || UiMode::Menu, button);
        assert!(!map_cursor_active());
    }


    #[test]
    fn stationary_mouse_does_not_steal_map_cursor_and_pad_yields_it_back() {
        let _guard = lock(&CURSOR_TEST);
        let mut ui = Ui::default();
        assert!(!ui.note_move_xy(500, 300));
        assert!(!ui.note_move_xy(500, 300));
        assert!(!ui.note_move_xy(501, 300));
        assert!(ui.note_move_xy(503, 300));

        set_map_cursor_active(true);
        ZOOM_WHEEL.store(120, Ordering::Relaxed);
        on_pad_activity();
        assert!(!map_cursor_active());
        assert_eq!(ZOOM_WHEEL.load(Ordering::Relaxed), 0);
    }

    fn lp(x: i32, y: i32) -> isize {
        ((y as u16 as usize) << 16 | (x as u16 as usize)) as isize
    }

    #[test]
    fn map_cursor_move_is_consumed_once_and_stationary_click_preserves_snap() {
        let _guard = lock(&CURSOR_TEST);
        cancel();
        let sz = Some((1000, 1000));
        // Activate cursor on the map via mouse move.
        window_message_with_size(UiMode::Map, sz, wm::WM_MOUSEMOVE, 0, lp(200, 200));
        assert_eq!(take_map_cursor_if_moved(), None);
        window_message_with_size(UiMode::Map, sz, wm::WM_MOUSEMOVE, 0, lp(250, 300));
        assert!(map_cursor_active());
        assert_eq!(take_map_cursor_if_moved(), Some([0.25, 0.30]));
        // Consumed once: resting on a magnetically snapped POI produces no further move writes.
        assert_eq!(take_map_cursor_if_moved(), None);

        // Stationary LMB click + 2 px tremor (< DRAG_THRESHOLD_SQ = 16) must not bump map move.
        window_message_with_size(UiMode::Map, sz, wm::WM_LBUTTONDOWN, MK_LBUTTON, lp(250, 300));
        assert_eq!(take_map_cursor_if_moved(), None);
        window_message_with_size(UiMode::Map, sz, wm::WM_MOUSEMOVE, MK_LBUTTON, lp(252, 301));
        assert_eq!(take_map_cursor_if_moved(), None);
        assert_eq!(take_drag(), None);
        window_message_with_size(UiMode::Map, sz, wm::WM_LBUTTONUP, 0, lp(252, 301));
        assert_eq!(take_map_cursor_if_moved(), None);

        // Stationary MMB click while active also preserves snap.
        window_message_with_size(UiMode::Map, sz, wm::WM_MBUTTONDOWN, MK_MBUTTON, lp(250, 300));
        assert_eq!(take_map_cursor_if_moved(), None);
        window_message_with_size(UiMode::Map, sz, wm::WM_MBUTTONUP, 0, lp(250, 300));

        // Drag past threshold fires both drag step and cursor move.
        window_message_with_size(UiMode::Map, sz, wm::WM_LBUTTONDOWN, MK_LBUTTON, lp(250, 300));
        window_message_with_size(UiMode::Map, sz, wm::WM_MOUSEMOVE, MK_LBUTTON, lp(270, 310));
        assert!(take_drag().is_some());
        assert_eq!(take_map_cursor_if_moved(), Some([0.27, 0.31]));
        assert_eq!(take_map_cursor_if_moved(), None);
        window_message_with_size(UiMode::Map, sz, wm::WM_LBUTTONUP, 0, lp(270, 310));

        // After pad yields the cursor, a fresh click activates AND positions the cursor.
        on_pad_activity();
        assert!(!map_cursor_active());
        assert_eq!(take_map_cursor_if_moved(), None);
        window_message_with_size(UiMode::Map, sz, wm::WM_LBUTTONDOWN, MK_LBUTTON, lp(400, 500));
        assert!(map_cursor_active());
        assert_eq!(take_map_cursor_if_moved(), Some([0.40, 0.50]));
        assert_eq!(take_map_cursor_if_moved(), None);
        window_message_with_size(UiMode::Map, sz, wm::WM_LBUTTONUP, 0, lp(400, 500));

        // Wheel delta still fires independently without requiring a cursor move.
        ZOOM_WHEEL.store(120, Ordering::Relaxed);
        assert_eq!(take_map_cursor_if_moved(), None);
        assert_eq!(take_zoom_wheel(), 120);

        // Pending map move is cleared by cancel() and on_pad_activity().
        window_message_with_size(UiMode::Map, sz, wm::WM_MOUSEMOVE, 0, lp(450, 550));
        cancel();
        assert_eq!(take_map_cursor_if_moved(), None);
        window_message_with_size(UiMode::Map, sz, wm::WM_MOUSEMOVE, 0, lp(500, 600));
        window_message_with_size(UiMode::Map, sz, wm::WM_MOUSEMOVE, 0, lp(520, 620));
        on_pad_activity();
        assert_eq!(take_map_cursor_if_moved(), None);
        cancel();
    }
}
