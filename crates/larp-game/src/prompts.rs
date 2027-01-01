//! Keyboard key caps or PlayStation symbols in place of the title's Xbox
//! button pictures.
//!
//! The title draws a control's prompt as an icon of one UI movie, picked by
//! an icon number, and has icons for gamepad controls only. [`key_caps`]
//! redraws that movie: each icon becomes the key that the keyboard's stand-in
//! gamepad binds to the icon's control. [`playstation`] redraws each icon
//! as a PlayStation pad's. [`hook`] hands the redrawn
//! movie to the title. The movie is recognised by its structure, and nothing
//! of it is kept here. Prompts do not follow rebinding; they follow a device
//! change only from the next load of the icon movie (`hook::Pick`), and the
//! title's animated prompts keep their own pictures.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use larp_core::pad::{
    PadControl, VK_BACK, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB, VK_UP,
    fallback_key,
};
use larp_formats::abc::{Abc, Body, Code, SPRITE_ASSET_ANCESTRY};
use larp_formats::gfx::{
    self, Change, Contour, Depth, Edge, Movie, Placement, Point, ShapeBody, Sprite,
};

#[cfg(windows)]
mod font;
#[cfg(windows)]
pub mod hook;
mod keys;
mod playstation;

/// What the icon movie's button pictures become.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// Key caps of the keys the keyboard's stand-in gamepad binds.
    KeyCaps,
    /// A PlayStation pad's buttons and sticks.
    PlayStation,
}

impl Style {
    /// `movie` redrawn in this style, its lettering from `glyph`.
    #[cfg_attr(
        not(any(windows, test)),
        expect(dead_code, reason = "only the Windows hook redraws the movie")
    )]
    pub(crate) fn redraw(
        self,
        movie: &[u8],
        glyph: &dyn Fn(char) -> Option<Glyph>,
    ) -> Result<Vec<u8>, Refusal> {
        match self {
            Self::KeyCaps => key_caps(movie, glyph),
            Self::PlayStation => playstation::playstation(movie),
        }
    }
}

/// An offset from an image's base to an 8-byte pointer.
#[derive(Debug, Clone, Copy)]
pub struct PointerOffset(pub u32);

/// An offset from an image's base to a function's first instruction.
#[derive(Debug, Clone, Copy)]
pub struct CodeOffset(pub u32);

/// Where a build keeps what the hook needs.
#[derive(Debug, Clone, Copy)]
pub struct HookOffsets {
    /// The pointer through which the UI runtime calls the function that
    /// builds a movie's address from a request.
    pub movie_address_builder: PointerOffset,
    /// The function that assigns C text to a UI runtime string.
    pub string_assign: CodeOffset,
    /// The UI runtime's `ApplicationDomain.getDefinition(name)`, through
    /// which the title's movies look up each icon's class as they show it.
    pub class_lookup: CodeOffset,
    /// Its first instructions, whole, with no relative operand.
    pub class_lookup_entry: &'static [u8],
}

/// The icon numbers and the gamepad controls each one pictures: the
/// numbers in the class names of the icon movie's sprites (Series 1.0.2.1),
/// matched to the pictures the title's own icons show.
const ICONS: &[(u32, &[PadControl])] = {
    use PadControl as C;
    const LEFT: &[PadControl] = &[
        C::LeftStickUp,
        C::LeftStickLeft,
        C::LeftStickDown,
        C::LeftStickRight,
    ];
    const RIGHT: &[PadControl] = &[
        C::RightStickUp,
        C::RightStickLeft,
        C::RightStickDown,
        C::RightStickRight,
    ];
    const PAD: &[PadControl] = &[C::Up, C::Down, C::Left, C::Right];
    &[
        (4, &[C::Up]),
        (5, &[C::Down]),
        (6, &[C::Left]),
        (7, &[C::Right]),
        (8, PAD),
        (9, PAD),
        (10, &[C::Up, C::Down]),
        (11, &[C::Left, C::Right]),
        (12, &[C::LeftStickUp]),
        (13, &[C::LeftStickDown]),
        (14, &[C::LeftStickLeft]),
        (15, &[C::LeftStickRight]),
        (16, &[C::LeftStick]),
        (17, LEFT),
        (18, &[C::LeftStickUp, C::LeftStickDown]),
        (19, &[C::LeftStickLeft, C::LeftStickRight]),
        (20, LEFT),
        (21, &[C::RightStickUp]),
        (22, &[C::RightStickDown]),
        (23, &[C::RightStickLeft]),
        (24, &[C::RightStickRight]),
        (25, &[C::RightStick]),
        (26, RIGHT),
        (27, &[C::RightStickUp, C::RightStickDown]),
        (28, &[C::RightStickLeft, C::RightStickRight]),
        (29, RIGHT),
        (30, &[C::A]),
        (31, &[C::B]),
        (32, &[C::X]),
        (33, &[C::Y]),
        (34, &[C::LeftShoulder]),
        (35, &[C::LeftTrigger]),
        (36, &[C::RightShoulder]),
        (37, &[C::RightTrigger]),
        (38, &[C::Menu]),
        (39, &[C::View]),
        (58, LEFT),
        (59, RIGHT),
    ]
};

/// A movie with fewer icons than this is not the icon movie.
const FEWEST_ICONS: usize = 20;
/// Controls whose icons the icon movie has besides.
const FACE_BUTTONS: [PadControl; 4] = [PadControl::A, PadControl::B, PadControl::X, PadControl::Y];

/// One icon cell: 64 pixels of 20 twips, the size of the title's own icon
/// pictures (Series 1.0.2.1).
const CELL_TWIPS: i32 = 1280;
/// The cap's distance from the cell's edge and its corner radius.
const CAP_MARGIN_TWIPS: i32 = 50;
const CAP_RADIUS_TWIPS: i32 = 220;
/// The label's distance from the cell's edge.
const LABEL_MARGIN_TWIPS: i32 = 250;
/// The tallest a row of a label is drawn: half the cell, so that a letter
/// and a sign of one key are drawn the same height.
const TALLEST_ROW_TWIPS: f64 = 640.0;
/// The distance between a label's two rows, in ems.
const ROW_EMS: f64 = 1.05;

const WHITE: [u8; 4] = [0xFF; 4];
const BLACK: [u8; 4] = [0, 0, 0, 0xFF];

/// A position in ems, x right; y up from the baseline in a glyph, down from
/// the first row's baseline once placed in a label.
pub(crate) type EmPoint = [f64; 2];

/// A character's outline, outer contours clockwise, and how far the pen
/// moves after it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Glyph {
    pub(crate) contours: Vec<Contour<EmPoint>>,
    pub(crate) advance_ems: f64,
}

/// What a key cap shows for a virtual key; `None` for a key without one.
/// Mouse buttons (virtual keys 1, 2, 4, 5 and 6), the wheel (14 and 15, which are
/// no keys) and the modifiers are there
/// for the mouse and keyboard bindings ([`use_bound_keys`]); the stand-in
/// pad binds none of them.
fn key_label(virtual_key: u8) -> Option<&'static str> {
    const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    const DIGITS: &str = "0123456789";
    Some(match virtual_key {
        0x01 => "LMB",
        0x02 => "RMB",
        0x04 => "MMB",
        0x05 => "M4",
        0x06 => "M5",
        0x0E => "Wheel\u{2191}",
        0x0F => "Wheel\u{2193}",
        VK_BACK => "\u{232B}",
        VK_TAB => "Tab",
        VK_RETURN => "\u{21B5}",
        0x10 => "Shift",
        0xA0 => "LShift",
        0xA1 => "RShift",
        0x11 | 0xA2 | 0xA3 => "Ctrl",
        0x12 | 0xA4 | 0xA5 => "Alt",
        0x13 => "Pause",
        0x14 => "Caps",
        VK_ESCAPE => "Esc",
        0x20 => "Space",
        0x21 => "PgUp",
        0x22 => "PgDn",
        0x23 => "End",
        0x24 => "Home",
        VK_LEFT => "\u{2190}",
        VK_UP => "\u{2191}",
        VK_RIGHT => "\u{2192}",
        VK_DOWN => "\u{2193}",
        0x2C => "PrtSc",
        0x2D => "Ins",
        0x2E => "Del",
        0x5B | 0x5C => "Win",
        0x5D => "Menu",
        0x6A => "Num*",
        0x6B => "Num+",
        0x6D => "Num-",
        0x6E => "Num.",
        0x6F => "Num/",
        0x90 => "NumLk",
        0x91 => "ScrLk",
        0xBA..=0xC0 | 0xDB..=0xDE => sign(printed_sign(virtual_key)?)?,
        0x60..=0x69 => [
            "Num0", "Num1", "Num2", "Num3", "Num4", "Num5", "Num6", "Num7", "Num8", "Num9",
        ][usize::from(virtual_key - 0x60)],
        0x70 => "F1",
        0x71 => "F2",
        0x72 => "F3",
        0x73 => "F4",
        0x74 => "F5",
        0x75 => "F6",
        0x76 => "F7",
        0x77 => "F8",
        0x78 => "F9",
        0x79 => "F10",
        0x7A => "F11",
        0x7B => "F12",
        b'0'..=b'9' => {
            let at = usize::from(virtual_key - b'0');
            DIGITS.get(at..=at)?
        }
        b'A'..=b'Z' => {
            // As the player's keyboard prints it ([`use_printed_letters`]).
            let letter = PRINTED.get().map_or(virtual_key, |p| p[usize::from(virtual_key - b'A')]);
            let at = usize::from(letter.wrapping_sub(b'A'));
            LETTERS.get(at..=at)?
        }
        _ => return None,
    })
}

/// The label of a key that prints a sign.
fn sign(printed: char) -> Option<&'static str> {
    const SIGNS: &str = ";=,-./`[\\]'";
    let at = SIGNS.find(printed)?;
    SIGNS.get(at..=at)
}

/// What a sign's key prints on the player's keyboard, which differs from one
/// layout to the next.
#[cfg(all(windows, not(test)))]
fn printed_sign(virtual_key: u8) -> Option<char> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MapVirtualKeyW};
    // SAFETY: no preconditions. (A dead key's highest bit is set: no character.)
    char::from_u32(unsafe { MapVirtualKeyW(virtual_key.into(), MAPVK_VK_TO_CHAR) })
}

/// The US layout's.
#[cfg(any(not(windows), test))]
fn printed_sign(virtual_key: u8) -> Option<char> {
    let signs: &[u8] = if virtual_key < 0xDB { b";=,-./`" } else { b"[\\]'" };
    let first = if virtual_key < 0xDB { 0xBA } else { 0xDB };
    signs.get(usize::from(virtual_key.checked_sub(first)?)).map(|&sign| sign.into())
}

/// The letter the player's keyboard prints where the US layout has each of A to Z, for
/// the letters read by their place (`larp_core::pad::LETTER_POSITIONS`): on AZERTY the
/// prompt for forward shows Z, the key pressed, not W. Unset: the US letters.
static PRINTED: OnceLock<[u8; 26]> = OnceLock::new();

/// Has the prompts name letters as `printed` gives them (`gameinput::printed_letters`).
/// Called before the hook is placed; `false` when given already.
pub fn use_printed_letters(printed: [u8; 26]) -> bool {
    PRINTED.set(printed).is_ok()
}

/// The keys F1's MOUSE AND KEYBOARD binds to each control (`bindings.ini`),
/// when it is on: the prompts show those in place of the stand-in pad's.
static BOUND_KEYS: OnceLock<Vec<(PadControl, Vec<u8>)>> = OnceLock::new();

/// Has the prompts show `keys` (each control's keys, first choice first)
/// instead of the stand-in pad's. Called before the hook is placed; `false`
/// when keys were given already. A control that none of its keys can name
/// (not bound at all: the right stick is the mouse)
/// keeps its gamepad picture.
pub fn use_bound_keys(keys: Vec<(PadControl, Vec<u8>)>) -> bool {
    BOUND_KEYS.set(keys).is_ok()
}

// Keep controller pictures and menu bindings independent of gameplay. The
// title caches icons, so swap the *keyboard child* of a live icon, never the
// icon class itself. One nibble per physical pad source holds the inverse
// mapping into the movie's prebuilt labels. Zero selects the usual key cap.
static DRIVING_KEYS: OnceLock<Vec<(PadControl, Vec<u8>)>> = OnceLock::new();
static KEY_CAPS: AtomicU64 = AtomicU64::new(0);
/// The right stick's icons but its click's. The mouse looks around, so they show
/// it; the radio's list in a vehicle takes the stick and not the mouse, so there
/// they show the stick's own keys ([`show_stick_keys`]).
const STICK_ICONS: [u32; 9] = [21, 22, 23, 24, 26, 27, 28, 29, 59];
static STICK_KEYS: AtomicBool = AtomicBool::new(false);
// An aircraft has keys of its own for throttle, brake, pitch, yaw, gear and fire: more
// than KEY_CAPS has room to tell apart. Its icons are one look more, drawn from them all.
static FLIGHT_KEYS: OnceLock<Vec<(PadControl, Vec<u8>)>> = OnceLock::new();
static FLYING: AtomicBool = AtomicBool::new(false);
// Title icon numbers in 0x3000..0x300f source order.
const PAD_ICONS: [u32; 16] = [4, 7, 5, 6, 33, 31, 30, 32, 34, 35, 16, 36, 37, 25, 39, 38];
// The nine classic action sources in native_actions::FOOT. The runtime
// supplies their actual destinations, not a hard-coded layout permutation.
const FOOT_SOURCES: [u8; 9] = [6, 5, 7, 10, 11, 9, 12, 13, 4];
// Exit, horn, handbrake, brake, fire, accelerate. Enter and exit use the
// same Y binding, leaving one nibble value for each button's own driving cap.
const DRIVE_SOURCES: [u8; 6] = [4, 10, 6, 9, 11, 12];
/// Exit uses the normal keyboard Y cap. In the driving movie alone, its
/// unused sprite can therefore carry literal A while A holds the handbrake.
pub const LITERAL_A_SLOT: PadControl = PadControl::Y;
const LITERAL_A_ICON: u32 = PAD_ICONS[4];
const A_ICON: u32 = PAD_ICONS[6];
const FOOT_LOOK: usize = 3;
const DRIVE_LOOK: usize = FOOT_LOOK + FOOT_SOURCES.len() - 1;
const LITERAL_LOOK: usize = DRIVE_LOOK + DRIVE_SOURCES.len();
const FLIGHT_LOOK: usize = LITERAL_LOOK + 1;
const _: () = assert!(FOOT_SOURCES[FOOT_SOURCES.len() - 1] == DRIVE_SOURCES[0] && LITERAL_LOOK - 2 <= 15);

pub fn use_driving_keys(keys: Vec<(PadControl, Vec<u8>)>) {
    let _ = DRIVING_KEYS.set(keys);
}

/// Has the right stick's icons show its own keys (`keys`), not the mouse.
pub fn show_stick_keys(keys: bool) {
    if STICK_KEYS.load(Ordering::Relaxed) != keys {
        STICK_KEYS.store(keys, Ordering::Relaxed);
    }
}

/// The keys of each control at an aircraft's controls, as [`use_bound_keys`] has them.
pub fn use_flight_keys(keys: Vec<(PadControl, Vec<u8>)>) {
    let _ = FLIGHT_KEYS.set(keys);
}

/// Has the icons show the keys of [`use_flight_keys`] while `flying`.
pub fn show_flight_keys(flying: bool) {
    if FLYING.load(Ordering::Relaxed) != flying {
        FLYING.store(flying, Ordering::Relaxed);
    }
}

/// The icons of several directions and of the left stick's, which too can have
/// other keys in flight than on foot.
fn flight_direction(number: u32) -> bool {
    matches!(number, 8..=15 | 17..=20 | 58)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyCapLayout(u64);

impl KeyCapLayout {
    pub fn foot(mut destination: impl FnMut(u8) -> u8) -> Self {
        Self::inverse(FOOT_SOURCES, FOOT_LOOK, |source| Some(destination(source)), &[])
    }

    /// The input path supplies each *effective* destination, including
    /// handbrake suppression on boats and manual stick overrides.
    pub fn driving(destination: impl FnMut(u8) -> Option<u8>) -> Self {
        Self::driving_with_literals(destination, &[])
    }

    /// Use the button's filtered driving keys for otherwise unclaimed destinations.
    pub fn driving_with_literals(destination: impl FnMut(u8) -> Option<u8>, literal: &[u8]) -> Self {
        Self::inverse(DRIVE_SOURCES, DRIVE_LOOK, destination, literal)
    }

    fn inverse<const N: usize>(
        sources: [u8; N],
        first_look: usize,
        mut destination: impl FnMut(u8) -> Option<u8>,
        literal: &[u8],
    ) -> Self {
        let mut result = 0u64;
        let mut seen = 0u16;
        for (i, from) in sources.into_iter().enumerate() {
            let Some(to) = destination(from).filter(|to| *to < 16) else {
                continue;
            };
            let shift = to * 4;
            // Zero means the original label, including any ambiguous
            // destination. Codes 1..=15 select looks 3..=17.
            if seen & (1 << to) != 0 {
                result &= !(15 << shift);
            } else {
                seen |= 1 << to;
                result |= ((first_look + i - 2) as u64) << shift;
            }
        }
        // An explicit action wins, even when multiple actions share a button
        // and the inverse deliberately keeps its original label.
        for &to in literal {
            if to < 16 && seen & (1 << to) == 0 {
                result |= ((LITERAL_LOOK - 2) as u64) << (to * 4);
            }
        }
        Self(result)
    }

    pub fn show(self) {
        if KEY_CAPS.load(Ordering::Relaxed) != self.0 {
            KEY_CAPS.store(self.0, Ordering::Relaxed);
        }
    }

    fn code(self, source: u8) -> usize {
        (self.0 >> (source * 4)) as usize & 15
    }

    fn marker(self, source: u8) -> usize {
        let code = self.code(source);
        if code != 0 {
            return code + 2;
        }
        // A partial layout can route X to A with no replacement for X
        // (#1147, #1171). Don't also show Space on X when that key now
        // presses A. Keep the title's button picture until a route exists.
        if self.0 != 0
            && let Some(i) = FOOT_SOURCES.iter().position(|&from| from == source)
            && (0..16).any(|to| self.code(to) == FOOT_LOOK + i - 2)
        {
            return 0;
        }
        1
    }

    /// The original on-foot binding shown for this physical button.
    pub fn foot_label(self, source: u8) -> Option<u8> {
        let index = self.marker(source).checked_sub(FOOT_LOOK)?;
        FOOT_SOURCES.get(index).copied()
    }

    /// The source of the driving key cap assigned to this physical button.
    pub fn driving_label(self, source: u8) -> Option<u8> {
        let marker = self.marker(source);
        if marker == LITERAL_LOOK {
            return Some(source);
        }
        let index = marker.checked_sub(DRIVE_LOOK)?;
        DRIVE_SOURCES.get(index).copied()
    }
}

fn input_labels(controls: &[PadControl]) -> Option<Vec<&'static str>> {
    labels_for(BOUND_KEYS.get().map(Vec::as_slice), controls)
}

/// [`input_labels`] with the bound keys given: with them, a control shows
/// the first of its keys that has a label; without, the stand-in pad's key.
/// When KBM bindings are active and the right stick axes have no keyboard key
/// (the mouse drives the right stick), right-stick prompts show `Mouse` / `M↑`
/// instead of the controller `(R)` stick icon.
fn labels_for(
    bound: Option<&[(PadControl, Vec<u8>)]>,
    controls: &[PadControl],
) -> Option<Vec<&'static str>> {
    if let Some(bound) = bound {
        let direct: Option<Vec<&'static str>> = controls
            .iter()
            .map(|&control| {
                bound
                    .iter()
                    .filter(|(bound_to, _)| *bound_to == control)
                    .flat_map(|(_, keys)| keys)
                    .find_map(|&key| key_label(key))
            })
            .collect();
        if direct.is_some() {
            return direct;
        }
        return right_stick_mouse_labels(controls);
    }
    controls
        .iter()
        .map(|&control| key_label(fallback_key(control)))
        .collect()
}

/// Mouse key-cap labels for unbound right-stick icons in KBM mode.
fn right_stick_mouse_labels(controls: &[PadControl]) -> Option<Vec<&'static str>> {
    if controls.is_empty()
        || !controls.iter().all(|c| {
            matches!(
                c,
                PadControl::RightStickUp
                    | PadControl::RightStickDown
                    | PadControl::RightStickLeft
                    | PadControl::RightStickRight
            )
        })
    {
        return None;
    }
    match controls {
        [PadControl::RightStickUp] => Some(vec!["M\u{2191}"]),
        [PadControl::RightStickDown] => Some(vec!["M\u{2193}"]),
        [PadControl::RightStickLeft] => Some(vec!["M\u{2190}"]),
        [PadControl::RightStickRight] => Some(vec!["M\u{2192}"]),
        _ => Some(vec!["Mouse"]),
    }
}

/// A clockwise white cap. Ctrl and Alt are shorter when shown on their own.
fn cap(keys: &[&str]) -> Contour {
    let (left, top, radius) = match keys {
        ["Ctrl" | "Alt"] => (37, 188, 196),
        _ => (CAP_MARGIN_TWIPS, CAP_MARGIN_TWIPS, CAP_RADIUS_TWIPS),
    };
    let (right, bottom) = (CELL_TWIPS - left, CELL_TWIPS - top);
    let point = |x, y| Point { x, y };
    let corner = |cx, cy, x, y| Edge::Curve {
        control: point(cx, cy),
        to: point(x, y),
    };
    Contour {
        start: point(left + radius, top),
        edges: vec![
            Edge::Line(point(right - radius, top)),
            corner(right, top, right, top + radius),
            Edge::Line(point(right, bottom - radius)),
            corner(right, bottom, right - radius, bottom),
            Edge::Line(point(left + radius, bottom)),
            corner(left, bottom, left, bottom - radius),
            Edge::Line(point(left, top + radius)),
            corner(left, top, left + radius, top),
        ],
    }
}

/// Tab and backtab. Rotate the first arrow and its stop around (640, 425).
fn tab_arrows() -> [Contour; 4] {
    let line = |x, y| Edge::Line(Point { x, y });
    let stop = Contour {
        start: Point { x: 358, y: 196 },
        edges: vec![line(418, 196), line(418, 416), line(358, 416), line(358, 196)],
    };
    let arrow = Contour {
        start: Point { x: 468, y: 306 },
        edges: vec![
            line(578, 196),
            line(619, 237),
            line(579, 277),
            line(922, 277),
            line(922, 335),
            line(579, 335),
            line(619, 375),
            line(578, 416),
            line(468, 306),
        ],
    };
    let rotate = |p: Point| Point {
        x: CELL_TWIPS - p.x,
        y: 850 - p.y,
    };
    [stop.map(rotate), arrow.map(rotate), stop, arrow]
}

/// Caps Lock. The shackle opening and keyhole wind opposite the silhouette.
fn padlock() -> [Contour; 3] {
    let line = |x, y| Edge::Line(Point { x, y });
    let curve = |cx, cy, x, y| Edge::Curve {
        control: Point { x: cx, y: cy },
        to: Point { x, y },
    };
    let lock = Contour {
        start: Point { x: 512, y: 375 },
        edges: vec![
            line(512, 331),
            curve(512, 277, 549, 240),
            curve(586, 202, 640, 202),
            curve(694, 202, 731, 240),
            curve(768, 277, 768, 331),
            line(768, 375),
            line(781, 375),
            curve(820, 375, 820, 414),
            line(820, 608),
            curve(820, 648, 781, 648),
            line(499, 648),
            curve(460, 648, 460, 608),
            line(460, 414),
            curve(460, 375, 499, 375),
            line(512, 375),
        ],
    };
    let opening = Contour {
        start: Point { x: 565, y: 375 },
        edges: vec![
            line(715, 375),
            line(715, 331),
            curve(715, 299, 694, 277),
            curve(672, 255, 640, 255),
            curve(608, 255, 586, 277),
            curve(565, 299, 565, 331),
            line(565, 375),
        ],
    };
    let keyhole = Contour {
        start: Point { x: 620, y: 517 },
        edges: vec![
            line(608, 582),
            line(672, 582),
            line(660, 517),
            curve(682, 504, 682, 479),
            curve(682, 462, 670, 449),
            curve(658, 437, 640, 437),
            curve(622, 437, 610, 449),
            curve(598, 462, 598, 479),
            curve(598, 504, 620, 517),
        ],
    };
    [lock, opening, keyhole]
}

/// The labels of `keys` placed in the cell, from `glyphs`: in one row, or
/// in two rows of two keys for four. `None` when a character has no glyph.
fn label(keys: &[&str], glyphs: &HashMap<char, Glyph>) -> Option<Vec<Contour>> {
    let rows: Vec<String> = if keys.len() == 4 {
        keys.chunks(2).map(<[&str]>::concat).collect()
    } else {
        vec![keys.concat()]
    };
    // Each row's contours, x from the row's start, y down from the first
    // row's baseline.
    let mut placed: Vec<Vec<Contour<EmPoint>>> = Vec::new();
    let mut down = 0.0;
    for row in rows {
        let mut contours = Vec::new();
        let mut pen = 0.0;
        for character in row.chars() {
            let glyph = glyphs.get(&character)?;
            let place = |[x, y]: EmPoint| [x + pen, down - y];
            contours.extend(glyph.contours.iter().map(|contour| contour.map(place)));
            pen += glyph.advance_ems;
        }
        placed.push(contours);
        down += ROW_EMS;
    }
    let extent = |contours: &[Contour<EmPoint>], axis: usize| {
        contours
            .iter()
            .flat_map(Contour::points)
            .fold((f64::MAX, f64::MIN), |(low, high), point| {
                (low.min(point[axis]), high.max(point[axis]))
            })
    };
    let widths: Vec<(f64, f64)> = placed.iter().map(|row| extent(row, 0)).collect();
    let heights: Vec<(f64, f64)> = placed.iter().map(|row| extent(row, 1)).collect();
    let widest = widths
        .iter()
        .map(|(low, high)| high - low)
        .fold(0.0, f64::max);
    let tallest_row = heights
        .iter()
        .map(|(low, high)| high - low)
        .fold(0.0, f64::max);
    let (top, bottom) = heights
        .iter()
        .fold((f64::MAX, f64::MIN), |(low, high), &(a, b)| {
            (low.min(a), high.max(b))
        });
    if !(widest > 0.0 && tallest_row > 0.0) {
        return None;
    }
    let room = f64::from(CELL_TWIPS - 2 * LABEL_MARGIN_TWIPS);
    let middle = f64::from(CELL_TWIPS) / 2.0;
    // Only standalone Tab and Caps get a symbol above their name.
    let mut contours = match keys {
        ["Tab"] => Vec::from(tab_arrows()),
        ["Caps"] => Vec::from(padlock()),
        _ => Vec::new(),
    };
    let (center_y, height) = if contours.is_empty() {
        (middle, room)
    } else {
        // Keep the text between y = 700 and 1120 even with a tall fallback font.
        (910.0, 420.0)
    };
    let scale = (room / widest)
        .min(height / (bottom - top))
        .min(TALLEST_ROW_TWIPS / tallest_row);
    for (row, (low, high)) in placed.iter().zip(&widths) {
        // Inside the cell by construction, so the conversion keeps the value.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a position inside one icon cell"
        )]
        let twips = |[x, y]: EmPoint| Point {
            x: (middle + (x - (low + high) / 2.0) * scale).round() as i32,
            y: (center_y + (y - (top + bottom) / 2.0) * scale).round() as i32,
        };
        contours.extend(row.iter().map(|contour| contour.map(twips)));
    }
    Some(contours)
}

/// The icon number a class name ends in, after its last `_`.
fn icon_number(name: &[u8]) -> Option<u32> {
    let digits = name.get(name.iter().rposition(|&byte| byte == b'_')? + 1..)?;
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

/// The shapes a sprite places, back to front, when it is one still frame of
/// placements; `None` when it changes over time or masks.
fn still_shapes(sprite: &Sprite) -> Option<Vec<u16>> {
    let mut placed: Vec<(Depth, u16)> = sprite
        .placements
        .iter()
        .map(|placement| match placement.change {
            Change::Place(character) if placement.frame == 0 => Some((placement.depth, character)),
            Change::Place(_)
            | Change::Mask(_)
            | Change::Replace(_)
            | Change::Modify
            | Change::Remove
            | Change::Unread => None,
        })
        .collect::<Option<_>>()?;
    placed.sort_unstable();
    if placed.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return None;
    }
    Some(placed.into_iter().map(|(_, shape)| shape).collect())
}

/// The controls an icon number pictures.
fn controls(number: u32) -> Option<&'static [PadControl]> {
    ICONS
        .iter()
        .find(|(known, _)| *known == number)
        .map(|(_, controls)| *controls)
}

/// How many times each character is placed, anywhere in a movie. `None`
/// when a placement does not say what it places.
fn uses(sprites: &[Sprite], timeline: &[Placement]) -> Option<HashMap<u16, u32>> {
    let mut uses = HashMap::new();
    let placements = sprites
        .iter()
        .flat_map(|sprite| &sprite.placements)
        .chain(timeline);
    for placement in placements {
        match placement.change {
            Change::Place(character) | Change::Mask(character) | Change::Replace(character) => {
                *uses.entry(character).or_insert(0) += 1;
            }
            Change::Modify | Change::Remove => {}
            Change::Unread => return None,
        }
    }
    Some(uses)
}

/// Why a movie was not redrawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// It is not the icon movie.
    NotIconMovie,
    /// It is the icon movie, but it places something this module cannot read.
    Unreadable,
    /// It is the icon movie, but no icon of it could be drawn: a glyph is
    /// missing, or a shape is drawn elsewhere too.
    NothingDrawn,
}

/// The icon movie, read: the movie, and each icon that may be drawn anew,
/// as its number and its shapes back to front. An icon is left out when a
/// shape of it is drawn elsewhere too, or is not one shape this module
/// writes.
struct Icons<'a> {
    movie: Movie<'a>,
    icons: Vec<(u32, Vec<u16>)>,
}

/// Reads `movie` as the icon movie.
fn read_icons(movie: &[u8]) -> Result<Icons<'_>, Refusal> {
    let movie = Movie::parse(movie).ok_or(Refusal::NotIconMovie)?;
    // The class table first: it alone tells most movies apart. The first
    // class of each known number names that icon's sprite.
    let mut numbers = HashSet::new();
    let mut wanted: HashMap<u16, u32> = HashMap::new();
    for (sprite, name) in movie.classes().ok_or(Refusal::NotIconMovie)? {
        let Some(number) = icon_number(name).filter(|&n| controls(n).is_some()) else {
            continue;
        };
        if numbers.insert(number) {
            wanted.entry(sprite).or_insert(number);
        }
    }
    let has_icon = |button: PadControl| {
        ICONS
            .iter()
            .any(|&(number, controls)| controls == [button] && numbers.contains(&number))
    };
    if numbers.len() < FEWEST_ICONS || !FACE_BUTTONS.into_iter().all(has_icon) {
        return Err(Refusal::NotIconMovie);
    }
    if movie.defines_buttons() {
        return Err(Refusal::Unreadable);
    }
    let sprites = movie.sprites().ok_or(Refusal::Unreadable)?;
    let timeline = movie.timeline().ok_or(Refusal::Unreadable)?;
    let uses = uses(&sprites, &timeline).ok_or(Refusal::Unreadable)?;
    let mut icons: Vec<(u32, Vec<u16>)> = sprites
        .iter()
        .filter_map(|sprite| Some((wanted.remove(&sprite.id)?, still_shapes(sprite)?)))
        .collect();
    if icons.iter().filter(|(_, shapes)| shapes.len() >= 2).count() < FEWEST_ICONS {
        return Err(Refusal::NotIconMovie);
    }
    let definitions = movie.shape_counts();
    icons.retain(|(_, shapes)| {
        shapes
            .iter()
            .all(|shape| uses.get(shape) == Some(&1) && definitions.get(shape) == Some(&1))
    });
    Ok(Icons { movie, icons })
}

/// `movie` with each known icon drawn as its key's picture ([`keys`]), or where
/// there is none as a key cap labelled with `glyph`'s outlines.
#[cfg_attr(
    not(any(windows, test)),
    expect(dead_code, reason = "only the Windows hook draws key caps")
)]
pub(crate) fn key_caps(
    movie: &[u8],
    glyph: &dyn Fn(char) -> Option<Glyph>,
) -> Result<Vec<u8>, Refusal> {
    draw_key_caps(movie, glyph, &input_labels)
}

fn draw_key_caps(
    movie: &[u8],
    glyph: &dyn Fn(char) -> Option<Glyph>,
    labels: &dyn Fn(&[PadControl]) -> Option<Vec<&'static str>>,
) -> Result<Vec<u8>, Refusal> {
    let Icons { movie, icons } = read_icons(movie)?;
    let mut bodies: Vec<ShapeBody> = Vec::new();
    // The icons no picture was drawn for, and their labels.
    let mut plain: Vec<(&[u16], Vec<&'static str>)> = Vec::new();
    for (number, shapes) in &icons {
        let Some((controls, keys)) = controls(*number).and_then(|c| Some((c, labels(c)?))) else {
            continue;
        };
        match keys::picture(controls, &keys).and_then(|layers| playstation::drawn_as(&layers, shapes)) {
            Some(drawn) => bodies.extend(drawn),
            None => plain.push((shapes, keys)),
        }
    }
    // The font is asked for each character once.
    let mut asked = HashSet::new();
    let mut glyphs: HashMap<char, Glyph> = HashMap::new();
    for character in plain.iter().flat_map(|(_, keys)| keys).flat_map(|key| key.chars()) {
        if asked.insert(character)
            && let Some(found) = glyph(character)
        {
            glyphs.insert(character, found);
        }
    }
    for (shapes, keys) in &plain {
        // The back shape becomes the cap, the next one the label, and any
        // further ones nothing.
        let [back, front, rest @ ..] = *shapes else {
            continue;
        };
        let Some(label) = label(keys, &glyphs).and_then(|label| gfx::shape(*front, BLACK, &label))
        else {
            continue;
        };
        // Fill style 0, as the title's own shapes have it: with the cap's
        // colour as style 1, the first screen stayed black in one run.
        bodies.push(gfx::shape(*back, WHITE, &[cap(&keys)]).ok_or(Refusal::Unreadable)?);
        bodies.push(label);
        for &shape in rest {
            bodies.push(gfx::shape(shape, BLACK, &[]).ok_or(Refusal::Unreadable)?);
        }
    }
    if bodies.is_empty() {
        return Err(Refusal::NothingDrawn);
    }
    movie.replace_shapes(&bodies).ok_or(Refusal::Unreadable)
}

/// The start of the class name of each icon of the title's icon movie; the
/// icon number follows it.
pub(crate) const ICON_CLASS: &[u8] = b"platform_xbsx.input_icons.Main_Button_";

/// The package prefix the icon classes of a look are copied under, in
/// place of `platform_xbsx`: `None` for the title's own Xbox pictures.
pub(crate) fn alternate_platform(style: Option<Style>) -> &'static [u8] {
    match style {
        None => b"platform_xbox",
        Some(Style::KeyCaps) => b"platform_keys",
        Some(Style::PlayStation) => b"platform_ps5x",
    }
}

/// The looks in the order of [`LOOK_MARKERS`].
pub(crate) const LOOKS: [Option<Style>; 3] = [None, Some(Style::KeyCaps), Some(Style::PlayStation)];

/// The package prefix of the live icon classes, which show every look and
/// keep showing the one picked now.
pub(crate) const LIVE_PLATFORM: &[u8] = b"platform_live";

/// The package prefix of the live classes the own sprites of the right stick
/// ([`STICK_ICONS`]) and of the buttons ([`PAD_ICONS`]) show. A movie can place such a sprite itself and never look its
/// class up by name: the lookup hook gives it no live icon, so the sprite holds one.
const PLACED_PLATFORM: &[u8] = b"platform_placed";

/// The class a live icon looks up each frame; the lookup hook answers it
/// with the marker of the look picked now ([`LOOK_MARKERS`]).
pub(crate) const LOOK_PROBE: &[u8] = b"larp_look.Current";

/// Three standard looks plus the current on-foot, driving and flight key caps.
pub(crate) const LOOK_MARKERS: [&[u8]; FLIGHT_LOOK + 1] = [
    b"larp_look.L0", b"larp_look.L1", b"larp_look.L2", b"larp_look.L3", b"larp_look.L4",
    b"larp_look.L5", b"larp_look.L6", b"larp_look.L7", b"larp_look.L8", b"larp_look.L9",
    b"larp_look.L10", b"larp_look.L11", b"larp_look.L12", b"larp_look.L13",
    b"larp_look.L14", b"larp_look.L15", b"larp_look.L16", b"larp_look.L17", b"larp_look.L18",
];

const CAP_PROBE: &[u8] = b"larp_look.Cap";
/// What the icons of [`STICK_ICONS`] ask in place of [`LOOK_PROBE`]; their one look
/// more, the driving one, comes after the three standard ones.
const STICK_PROBE: &[u8] = b"larp_look.Stick";
const STICK_LOOK: usize = LOOKS.len();
/// The same for the icons of [`flight_direction`], whose one look more is the flight one.
const FLIGHT_PROBE: &[u8] = b"larp_look.Flight";
const DRIVE_PLATFORM: &[u8] = b"platform_drive";
const FLIGHT_PLATFORM: &[u8] = b"platform_flight";

// One ASCII suffix per input keeps the lookup on the UI thread constant time.
fn cap_probe(number: u32) -> Option<Vec<u8>> {
    let source = PAD_ICONS.iter().position(|&icon| icon == number)?;
    let mut name = CAP_PROBE.to_owned();
    name.push(b'A' + source as u8);
    Some(name)
}

fn cap_number(probe: &[u8]) -> Option<u8> {
    let [source] = *probe.strip_prefix(CAP_PROBE)? else { return None };
    (b'A'..=b'P').contains(&source).then(|| source - b'A')
}

/// The base of the live icon classes.
const LIVE_BASE: &[u8] = b"larp_live.LiveIcon";

/// The class name of icon `number` under `platform`.
pub(crate) fn icon_class(platform: &[u8], number: u32) -> Vec<u8> {
    let mut class = platform.to_vec();
    class.extend(ICON_CLASS.get(b"platform_xbsx".len()..).unwrap_or_default());
    class.extend(number.to_string().bytes());
    class
}

/// The icon numbers of one look that a movie made by [`with_alternates`]
/// exports, as bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Exported {
    pub(crate) style: Option<Style>,
    pub(crate) numbers: u64,
}

/// Defines the live icon classes in `abc`: the markers, the base, and for
/// each number of `numbers` a live class whose instances hold an instance
/// of that icon in each look (`classes`: the class of each look of
/// [`LOOKS`]) and show the one whose marker the probe answers with, frame
/// by frame.
fn live_classes(abc: &mut Abc, numbers: &[(u32, Vec<Vec<u8>>)]) -> Option<()> {
    let object = abc.ancestry(&SPRITE_ASSET_ANCESTRY[..1]);
    let sprite = abc.ancestry(&SPRITE_ASSET_ANCESTRY[..6]);
    let markers: Vec<u32> = LOOK_MARKERS
        .iter()
        .map(|marker| abc.class_name(marker))
        .collect::<Option<_>>()?;
    for &marker in &markers {
        let constructor = Body {
            parameters: 0,
            max_stack: 1,
            locals: 1,
            code: Code::new().getlocal(0).pushscope().getlocal(0).constructsuper(0).returnvoid(),
        };
        abc.class(marker, &object, constructor, &[], Vec::new())?;
    }
    // Most icons retain their original three children. Only the small
    // group with alternate key caps needs the rest. No glyph work per frame.
    for (count, base_name) in [
        (3, LIVE_BASE),
        (STICK_LOOK + 1, &b"larp_live.StickIcon"[..]),
        (LOOK_MARKERS.len(), &b"larp_live.GameplayIcon"[..]),
    ] {
        if !numbers.iter().any(|(_, classes)| classes.len() == count) {
            continue;
        }
        live_base(abc, numbers, &sprite, &markers[..count], base_name)?;
    }
    Some(())
}

fn live_base(
    abc: &mut Abc,
    numbers: &[(u32, Vec<Vec<u8>>)],
    sprite: &[u32],
    markers: &[u32],
    base_name: &[u8],
) -> Option<()> {
    let count = markers.len();
    let base = abc.class_name(base_name)?;
    let slots: Vec<_> = (0..count)
        .map(|n| abc.qname(b"", format!("larpLook{n}").as_bytes()))
        .collect();
    let probe_slot = abc.qname(b"", b"larpProbe");
    let current_slot = abc.qname(b"", b"larpCurrent");
    let frame = abc.qname(b"", b"larpFrame");
    let add_child = abc.qname(b"", b"addChild");
    let add_listener = abc.qname(b"", b"addEventListener");
    let enter_frame = abc.string(b"enterFrame");
    let domain = abc.qname(b"flash.system", b"ApplicationDomain");
    let current_domain = abc.qname(b"", b"currentDomain");
    let get_definition = abc.qname(b"", b"getDefinition");
    let visible = abc.qname(b"", b"visible");

    // constructor(looks..., probe): an instance of each, added as
    // children; the frame handler run now and on every frame (a weak
    // listener, so the icon is not kept alive by it).
    let mut code = Code::new().getlocal(0).pushscope().getlocal(0).constructsuper(0);
    for (index, &slot) in slots.iter().enumerate() {
        code = code.getlocal(0).getlocal(index as u8 + 1).construct(0).setproperty(slot);
    }
    for &slot in &slots {
        code = code.getlocal(0).getlocal(0).getproperty(slot).callpropvoid(add_child, 1);
    }
    code = code.getlocal(0).getlocal(count as u8 + 1).setproperty(probe_slot);
    code = code
        .getlocal(0)
        .pushstring(enter_frame)
        .getlocal(0)
        .getproperty(frame)
        .pushfalse()
        .pushbyte(0)
        .pushtrue()
        .callpropvoid(add_listener, 5)
        .getlocal(0)
        .pushnull()
        .callpropvoid(frame, 1)
        .returnvoid();
    let constructor = Body {
        parameters: count as u32 + 1,
        max_stack: 8,
        locals: count as u32 + 2,
        code,
    };
    // larpFrame(event): the look picked now is the marker the probe gives;
    // each look's instance is visible when it is that look's, the Xbox one
    // also when the probe gives neither other marker.
    let mut code = Code::new()
        .getlocal(0)
        .pushscope()
        .getlex(domain)
        .getproperty(current_domain)
        .getlocal(0)
        .getproperty(probe_slot)
        .callproperty(get_definition, 1)
        .setlocal(2)
        .getlocal(2)
        .getlocal(0)
        .getproperty(current_slot)
        .strictequals();
    // AVM2 iffalse +1 (relative signed 24-bit offset): skip the one-byte
    // returnvoid only when the marker has changed. Stable icons do a single
    // probe and comparison, with no repeated child visibility writes.
    code.0.extend([0x12, 1, 0, 0]);
    code = code.returnvoid().getlocal(0).getlocal(2).setproperty(current_slot);
    for look in 1..count {
        code = code
            .getlocal(0)
            .getproperty(slots[look])
            .getlocal(2)
            .getlex(markers[look])
            .strictequals()
            .setproperty(visible);
    }
    code = code.getlocal(0).getproperty(slots[0]).pushtrue();
    for &marker in &markers[1..] {
        code = code.getlocal(2).getlex(marker).strictequals().not().bitand();
    }
    code = code.convert_b().setproperty(visible).returnvoid();
    let on_frame = Body {
        parameters: 1,
        max_stack: 6,
        locals: 3,
        code,
    };
    let mut members = slots;
    members.extend([probe_slot, current_slot]);
    abc.class(base, sprite, constructor, &members, vec![(frame, on_frame)])?;

    let mut live_ancestry = sprite.to_vec();
    live_ancestry.push(base);
    for (number, classes) in numbers {
        if classes.len() != count {
            continue;
        }
        let placed = placed_live(*number, classes).then_some(PLACED_PLATFORM);
        for platform in [LIVE_PLATFORM].into_iter().chain(placed) {
            let name = abc.class_name(&icon_class(platform, *number))?;
            let mut code = Code::new().getlocal(0).pushscope().getlocal(0);
            for class in classes {
                let class = abc.class_name(class)?;
                code = code.getlex(class);
            }
            let probe = match count {
                3 => abc.string(LOOK_PROBE),
                _ if count == STICK_LOOK + 1 => {
                    abc.string(if flight_direction(*number) { FLIGHT_PROBE } else { STICK_PROBE })
                }
                _ => abc.string(&cap_probe(*number)?),
            };
            code = code.pushstring(probe).constructsuper(count as u32 + 1).returnvoid();
            let constructor = Body {
                parameters: 0,
                max_stack: count as u32 + 2,
                locals: 1,
                code,
            };
            abc.class(name, &live_ancestry, constructor, &[], Vec::new())?;
        }
    }
    Some(())
}

/// Whether live icon `number`, made of `classes`, changes with what the keys do now: the look of
/// [`show_stick_keys`], or a button's caps in the layout of [`KeyCapLayout::show`]. Its own sprite is live then, too.
fn placed_live(number: u32, classes: &[Vec<u8>]) -> bool {
    STICK_ICONS.contains(&number) && classes.len() == STICK_LOOK + 1
        || PAD_ICONS.contains(&number) && classes.len() == LOOK_MARKERS.len()
}

fn add_gameplay_caps(classes: &mut Vec<Vec<u8>>, number: u32, key_icons: u64, driving_icons: u64) {
    let keyboard = alternate_platform(Some(Style::KeyCaps));
    for source in FOOT_SOURCES {
        let icon = PAD_ICONS[usize::from(source)];
        let shown = if key_icons & (1 << icon) != 0 { icon } else { number };
        classes.push(icon_class(keyboard, shown));
    }
    // Exit already has the last on-foot look (Y).
    let driving = |icon| {
        if driving_icons & (1u64 << icon) != 0 {
            icon_class(DRIVE_PLATFORM, icon)
        } else {
            icon_class(keyboard, number)
        }
    };
    for &source in &DRIVE_SOURCES[1..] {
        classes.push(driving(PAD_ICONS[usize::from(source)]));
    }
    classes.push(match number {
        A_ICON => driving(LITERAL_A_ICON),
        LITERAL_A_ICON => icon_class(keyboard, number),
        _ => driving(number),
    });
}

/// `base` (an icon movie, as the title's or redrawn) with a copy of each
/// icon of every movie of `looks` (the title's icon movie and its redrawn
/// copies) exported again under that look's [`alternate_platform`], and a
/// live class for each icon ([`LIVE_PLATFORM`]) that shows the look picked
/// now, frame by frame. An icon is copied when it is one still frame of
/// shapes of its own; which were is returned, per look.
#[cfg_attr(
    not(any(windows, test)),
    expect(dead_code, reason = "only the Windows hook serves the icon movie")
)]
pub(crate) fn with_alternates(
    base: &[u8],
    looks: &[(Option<Style>, &[u8])],
    driving: Option<&[u8]>,
    flight: Option<&[u8]>,
) -> Result<(Vec<u8>, Vec<Exported>), Refusal> {
    let movie = Movie::parse(base).ok_or(Refusal::NotIconMovie)?;
    let read: Vec<(Option<Style>, Icons)> = looks
        .iter()
        .map(|&(style, bytes)| Ok((style, read_icons(bytes)?)))
        .collect::<Result<_, Refusal>>()?;
    let mut copies = Vec::new();
    let mut exported = Vec::with_capacity(read.len());
    for (style, icons) in &read {
        let mut sprites: HashMap<u32, u16> = HashMap::new();
        for (sprite, name) in icons.movie.classes().ok_or(Refusal::Unreadable)? {
            if let Some(number) = name.strip_prefix(ICON_CLASS).and_then(|_| icon_number(name)) {
                sprites.entry(number).or_insert(sprite);
            }
        }
        let mut numbers = 0u64;
        for &(number, _) in &icons.icons {
            let Some(&sprite) = sprites.get(&number) else {
                continue;
            };
            if number >= u64::BITS {
                continue;
            }
            let class = icon_class(alternate_platform(*style), number);
            copies.push(gfx::SpriteCopy { from: &icons.movie, sprite, class });
            numbers |= 1 << number;
        }
        exported.push(Exported { style: *style, numbers });
    }
    if copies.is_empty() {
        return Err(Refusal::NothingDrawn);
    }
    let driving = driving.and_then(|bytes| read_icons(bytes).ok());
    let mut driving_icons = 0u64;
    if let Some(icons) = &driving {
        for (sprite, name) in icons.movie.classes().ok_or(Refusal::Unreadable)? {
            let Some(number) = name.strip_prefix(ICON_CLASS).and_then(|_| icon_number(name)) else {
                continue;
            };
            if !(matches!(number, 16 | 30..=32 | LITERAL_A_ICON | 35..=37) || STICK_ICONS.contains(&number))
                || driving_icons & (1 << number) != 0
            {
                continue;
            }
            let Some((_, shapes)) = icons.icons.iter().find(|&&(n, _)| n == number) else {
                continue;
            };
            // A missing key or glyph leaves the original Y picture in this
            // slot. Only copy it for A when the cap was actually drawn.
            if number == LITERAL_A_ICON {
                let Some((_, original)) = read.iter().find(|(style, _)| style.is_none()) else {
                    continue;
                };
                if shapes.iter().all(|&id| icons.movie.shape_look(id) == original.movie.shape_look(id)) {
                    continue;
                }
            }
            let class = icon_class(DRIVE_PLATFORM, number);
            copies.push(gfx::SpriteCopy { from: &icons.movie, sprite, class });
            driving_icons |= 1 << number;
        }
    }
    let flight = flight.and_then(|bytes| read_icons(bytes).ok());
    let mut flight_icons = 0u64;
    if let Some(icons) = &flight {
        for (sprite, name) in icons.movie.classes().ok_or(Refusal::Unreadable)? {
            let Some(number) = name.strip_prefix(ICON_CLASS).and_then(|_| icon_number(name)) else {
                continue;
            };
            if !(PAD_ICONS.contains(&number) || flight_direction(number))
                || flight_icons & (1 << number) != 0
                || !icons.icons.iter().any(|&(n, _)| n == number)
            {
                continue;
            }
            let class = icon_class(FLIGHT_PLATFORM, number);
            copies.push(gfx::SpriteCopy { from: &icons.movie, sprite, class });
            flight_icons |= 1 << number;
        }
    }
    let mut abc = Abc::new();
    for copy in &copies {
        abc.sprite_asset(&copy.class).ok_or(Refusal::Unreadable)?;
    }
    // A live class for each icon some look has; a look without it shows the
    // first look that has it.
    let any = exported.iter().fold(0, |all, look| all | look.numbers);
    let key_icons = exported.iter().find(|look| look.style == Some(Style::KeyCaps))
        .map_or(0, |look| look.numbers);
    let live: Vec<_> = (0..u64::BITS)
        .filter(|number| any & (1 << number) != 0)
        .map(|number| {
            let first = exported
                .iter()
                .find(|look| look.numbers & (1 << number) != 0)
                .map_or(None, |look| look.style);
            let class = |style: Option<Style>| {
                let has = exported
                    .iter()
                    .any(|look| look.style == style && look.numbers & (1 << number) != 0);
                icon_class(alternate_platform(if has { style } else { first }), number)
            };
            let mut classes = LOOKS.map(class).to_vec();
            let in_flight = flight_icons & (1 << number) != 0;
            if key_icons & (1 << number) != 0 && PAD_ICONS.contains(&number) {
                add_gameplay_caps(&mut classes, number, key_icons, driving_icons);
                let usual = alternate_platform(Some(Style::KeyCaps));
                classes.push(icon_class(if in_flight { FLIGHT_PLATFORM } else { usual }, number));
            } else if STICK_ICONS.contains(&number) && driving_icons & (1 << number) != 0 {
                classes.push(icon_class(DRIVE_PLATFORM, number));
            } else if flight_direction(number) && in_flight {
                classes.push(icon_class(FLIGHT_PLATFORM, number));
            }
            (number, classes)
        })
        .collect();
    live_classes(&mut abc, &live).ok_or(Refusal::Unreadable)?;
    let abc = abc.do_abc().ok_or(Refusal::Unreadable)?;
    let combined = movie.with_sprite_copies(&copies, &abc).ok_or(Refusal::Unreadable)?;
    // The right stick's and the buttons' own sprites show their live icon, for a movie that places them.
    let mut placed: Vec<(u16, Vec<u8>)> = Vec::new();
    for (sprite, name) in movie.classes().ok_or(Refusal::Unreadable)? {
        let number = name.strip_prefix(ICON_CLASS).and_then(|_| icon_number(name));
        if let Some((number, _)) = live.iter().find(|(n, classes)| Some(*n) == number && placed_live(*n, classes))
            && !placed.iter().any(|&(other, _)| other == sprite)
        {
            placed.push((sprite, icon_class(PLACED_PLATFORM, *number)));
        }
    }
    if placed.is_empty() {
        return Ok((combined, exported));
    }
    let shown = Movie::parse(&combined).and_then(|movie| movie.with_sprites_showing(&placed));
    Ok((shown.unwrap_or(combined), exported))
}

/// Hand-built movies for the tests of this module and of [`hook`].
#[cfg(test)]
pub(crate) mod fixtures {
    use super::ICONS;

    pub(crate) const END: u16 = 0;
    pub(crate) const SHOW_FRAME: u16 = 1;
    pub(crate) const PLACE_OBJECT_2: u16 = 26;
    pub(crate) const DEFINE_SHAPE_3: u16 = 32;
    pub(crate) const DEFINE_SPRITE: u16 = 39;
    pub(crate) const PLACE_OBJECT_3: u16 = 70;
    pub(crate) const SYMBOL_CLASS: u16 = 76;

    /// The first sprite id the fixtures give.
    pub(crate) const FIRST_SPRITE: u16 = 60_000;

    pub(crate) fn tag(code: u16, body: &[u8]) -> Vec<u8> {
        let mut bytes = ((code << 6) | 0x3F).to_le_bytes().to_vec();
        bytes.extend(u32::try_from(body.len()).unwrap().to_le_bytes());
        bytes.extend(body);
        bytes
    }

    /// A placement of `shape` at `depth`, with a matrix.
    pub(crate) fn place(depth: u16, shape: u16) -> Vec<u8> {
        let mut body = vec![0b110];
        body.extend(depth.to_le_bytes());
        body.extend(shape.to_le_bytes());
        tag(PLACE_OBJECT_2, &body)
    }

    /// A placement of `shape` at `depth` as a mask over deeper ones.
    pub(crate) fn mask(depth: u16, shape: u16) -> Vec<u8> {
        let mut body = vec![0x46];
        body.extend(depth.to_le_bytes());
        body.extend(shape.to_le_bytes());
        tag(PLACE_OBJECT_2, &body)
    }

    /// The body a hand-built movie gives the shape `id`.
    pub(crate) fn picture(id: u16) -> Vec<u8> {
        [id.to_le_bytes(), [0xAB, 0xCD]].concat()
    }

    /// A movie of `shapes`, then sprites of their own tags, then a class
    /// table naming characters.
    pub(crate) fn movie(
        shapes: &[u16],
        sprites: &[(u16, Vec<Vec<u8>>)],
        classes: &[(u16, String)],
    ) -> Vec<u8> {
        let mut bytes = b"GFX\x0b\0\0\0\0\0\0\x1e\x01\0".to_vec();
        for &shape in shapes {
            bytes.extend(tag(DEFINE_SHAPE_3, &picture(shape)));
        }
        for (id, own) in sprites {
            let mut body = [id.to_le_bytes(), [0, 0]].concat();
            body.extend(own.concat());
            body.extend(tag(END, &[]));
            bytes.extend(tag(DEFINE_SPRITE, &body));
        }
        let mut table = u16::try_from(classes.len()).unwrap().to_le_bytes().to_vec();
        for (id, name) in classes {
            table.extend(id.to_le_bytes());
            table.extend(name.bytes());
            table.push(0);
        }
        bytes.extend(tag(SYMBOL_CLASS, &table));
        bytes.extend(tag(END, &[]));
        let len = u32::try_from(bytes.len()).unwrap().to_le_bytes();
        bytes[4..8].copy_from_slice(&len);
        bytes
    }

    /// Every known icon with three shapes of its own, placed back to
    /// front: 100 times its number, and the two after it.
    pub(crate) fn known_icons() -> Vec<(u32, Vec<u16>)> {
        ICONS
            .iter()
            .map(|&(number, _)| {
                let first = 100 * u16::try_from(number).unwrap();
                (number, vec![first, first + 1, first + 2])
            })
            .collect()
    }

    /// The parts of a movie, for a test to change before it is built.
    pub(crate) struct Parts {
        pub(crate) shapes: Vec<u16>,
        pub(crate) sprites: Vec<(u16, Vec<Vec<u8>>)>,
        pub(crate) classes: Vec<(u16, String)>,
    }

    impl Parts {
        pub(crate) fn movie(&self) -> Vec<u8> {
            movie(&self.shapes, &self.sprites, &self.classes)
        }
    }

    /// The parts of a movie of `icons`, each a sprite placing its shapes at
    /// depths 1, 2 and so on, with a class named for its number.
    pub(crate) fn parts(icons: &[(u32, Vec<u16>)]) -> Parts {
        let mut shapes: Vec<u16> = icons
            .iter()
            .flat_map(|(_, shapes)| shapes.clone())
            .collect();
        shapes.sort_unstable();
        shapes.dedup();
        let sprite = |index: usize| FIRST_SPRITE + u16::try_from(index).unwrap();
        let sprites = icons
            .iter()
            .enumerate()
            .map(|(index, (_, shapes))| {
                let placed = (1..).zip(shapes).map(|(depth, &shape)| place(depth, shape));
                (sprite(index), placed.collect())
            })
            .collect();
        let classes = icons
            .iter()
            .enumerate()
            .map(|(index, (number, _))| (sprite(index), format!("platform_xbsx.input_icons.Main_Button_{number}")))
            .collect();
        Parts {
            shapes,
            sprites,
            classes,
        }
    }

    pub(crate) fn icon_movie(icons: &[(u32, Vec<u16>)]) -> Vec<u8> {
        parts(icons).movie()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::HashMap;
    use std::time::{Duration, Instant};

    use larp_core::pad::{PadControl, VK_BACK, VK_RETURN, fallback_key};
    use larp_formats::gfx::{self, Contour, Edge, Point};

    use super::fixtures::{
        DEFINE_SHAPE_3, PLACE_OBJECT_3, SHOW_FRAME, icon_movie, known_icons, mask, parts, picture,
        place, tag,
    };
    use super::{Glyph, ICONS, Refusal, controls, draw_key_caps, icon_number, input_labels, key_caps, key_label, keys, label, playstation};

    #[test]
    fn gameplay_caps_follow_confirmed_bindings_and_leave_other_icons_alone() {
        use super::{KeyCapLayout, cap_number, cap_probe};
        let foot = KeyCapLayout::foot(|source| match source {
            6 => 10, 7 => 6, 10 => 5, 5 => 7, 11 => 12, 12 => 11, 9 => 8,
            other => other,
        });
        for (to, from) in [(10, 6), (6, 7), (5, 10), (7, 5), (12, 11), (11, 12), (8, 9), (4, 4), (13, 13)] {
            assert_eq!(foot.foot_label(to), Some(from));
            assert_eq!(foot.driving_label(to), (from == 4).then_some(4)); // shared enter/exit
        }
        assert_eq!(foot.marker(9), 0, "LT's key now presses LB");
        let collision = KeyCapLayout::foot(|_| 6);
        assert_eq!(collision.marker(6), 1);
        let last = KeyCapLayout::driving(|from| (from == 4).then_some(15));
        assert_eq!(last.driving_label(15), Some(4));
        assert_eq!(last.marker(15), foot.marker(4));
        for (source, icon) in super::PAD_ICONS.into_iter().enumerate() {
            assert_eq!(cap_number(&cap_probe(icon).unwrap()), Some(source as u8));
            assert_eq!(KeyCapLayout::default().marker(source as u8), 1);
        }
        assert_eq!(cap_number(b"larp_look.CapQ"), None);
        assert_eq!(cap_number(b"larp_look.Capx0"), None);
        assert_eq!(cap_number(b"larp_look.Cap"), None);
        let car = KeyCapLayout::driving_with_literals(Some, &[7, 5]);
        assert_eq!(car.marker(7), super::LITERAL_LOOK);
        assert_eq!(car.driving_label(7), Some(7));
        assert_eq!(car.driving_label(5), Some(5));
        for source in super::DRIVE_SOURCES {
            assert_eq!(car.driving_label(source), Some(source));
        }
        let boat = KeyCapLayout::driving(|source| (source != 6).then_some(source));
        assert_eq!(boat.marker(6), 1, "no land handbrake on boats");
        assert_eq!(boat.driving_label(10), Some(10));
        let ambiguous = KeyCapLayout::driving_with_literals(|_| Some(7), &[7]);
        assert_eq!(ambiguous.marker(7), 1);
        assert_eq!(key_label(0x62), Some("Num2"));
    }

    #[test]
    fn a_partial_layout_does_not_show_the_jump_key_for_two_buttons() {
        use super::KeyCapLayout;
        let layout = |reload| KeyCapLayout::foot(|from| match from {
            6 => 10, 7 => 6, 10 => 5, 5 => reload,
            other => other,
        });
        let partial = layout(5);
        assert_eq!(partial.foot_label(6), Some(7)); // A gets Space
        assert_eq!(partial.marker(7), 0); // X has no keyboard route
        assert_eq!(partial.marker(5), 1); // B still works despite the collision
        assert_eq!(layout(7).foot_label(7), Some(5)); // R once the cycle is complete
        assert_eq!(KeyCapLayout::default().marker(7), 1); // menu X stays literal
    }

    #[test]
    fn npc_dialogue_icons_select_distinct_keyboard_labels() {
        use super::{KeyCapLayout, add_gameplay_caps, alternate_platform, cap_number, cap_probe, icon_class, labels_for};
        use PadControl as C;
        let standard = KeyCapLayout::foot(|source| match source {
            6 => 10, 10 => 5, 5 => 7, 7 => 6, other => other,
        });
        let classic = KeyCapLayout::default();
        let custom = KeyCapLayout::foot(|source| match source {
            6 => 7, 7 => 5, 5 => 4, 4 => 6, other => other,
        });
        let stock = [0x10, 0x20, b'R', b'F', 0x11];
        for (layout, keys, expected) in [
            (standard, stock, ["Space", "R", "Ctrl", "F"]),
            (classic, stock, ["Shift", "Space", "R", "F"]),
            (custom, [b'H', b'K', 0x20, b'J', b'Z'], ["J", "H", "K", "Space"]),
        ] {
            let bound = [C::A, C::X, C::B, C::Y, C::LeftStick].into_iter()
                .zip(keys).map(|(control, vk)| (control, vec![vk])).collect::<Vec<_>>();
            let labels = [30, 32, 31, 33].map(|number| {
                let source = cap_number(&cap_probe(number).unwrap()).unwrap();
                let mut names = super::LOOKS.map(|style| icon_class(alternate_platform(style), number)).to_vec();
                add_gameplay_caps(&mut names, number, u64::MAX, 0);
                let class = &names[layout.marker(source)];
                assert!(class.starts_with(alternate_platform(Some(super::Style::KeyCaps))));
                let icon = icon_number(class).unwrap();
                labels_for(Some(&bound), controls(icon).unwrap()).unwrap()[0]
            });
            assert_eq!(labels, expected);
        }
    }

    #[test]
    fn look_prompts_match_the_stock_controls() {
        use PadControl as C;
        let move_right_stick = [C::RightStickUp, C::RightStickLeft];
        assert_eq!(input_labels(&move_right_stick), Some(vec!["I", "J"]));
        assert_eq!(input_labels(&[C::RightStick]), Some(vec!["H"]));
    }

    /// A square half an em wide on the baseline, clockwise with y up.
    fn square(_: char) -> Option<Glyph> {
        Some(Glyph {
            contours: vec![Contour {
                start: [0.0, 0.0],
                edges: [[0.0, 0.5], [0.5, 0.5], [0.5, 0.0], [0.0, 0.0]]
                    .map(Edge::Line)
                    .to_vec(),
            }],
            advance_ems: 0.6,
        })
    }

    /// A square glyph for each character of `text`.
    fn squares(text: &str) -> HashMap<char, Glyph> {
        text.chars()
            .filter_map(|character| Some((character, square(character)?)))
            .collect()
    }

    /// `movie` with `tag` as its first tag, after its 13-byte header.
    fn with_first_tag(movie: &[u8], tag: &[u8]) -> Vec<u8> {
        let mut bytes = [&movie[..13], tag, &movie[13..]].concat();
        let len = u32::try_from(bytes.len()).unwrap().to_le_bytes();
        bytes[4..8].copy_from_slice(&len);
        bytes
    }

    /// The tags of a movie after its 13-byte header: code and body.
    fn fixture_tags(movie: &[u8]) -> Vec<(u16, &[u8])> {
        let mut found = Vec::new();
        let mut at = 13;
        while at < movie.len() {
            let header = u16::from_le_bytes([movie[at], movie[at + 1]]);
            let (start, len) = match header & 0x3F {
                0x3F => (at + 6, u32::from_le_bytes(movie[at + 2..at + 6].try_into().unwrap())),
                short => (at + 2, short.into()),
            };
            let end = start + usize::try_from(len).unwrap();
            found.push((header >> 6, &movie[start..end]));
            at = end;
        }
        found
    }

    /// The body of each shape tag of a fixture movie, by the shape's id.
    fn shape_bodies(movie: &[u8]) -> Vec<(u16, &[u8])> {
        fixture_tags(movie)
            .into_iter()
            .filter(|&(code, _)| code == DEFINE_SHAPE_3)
            .map(|(_, body)| (u16::from_le_bytes([body[0], body[1]]), body))
            .collect()
    }

    /// The fill a written shape has, after its id and 7 bytes of bounds.
    fn fill(body: &[u8]) -> &[u8] {
        &body[9..17]
    }

    const WHITE_FILL: [u8; 8] = [1, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0x10];
    const BLACK_FILL: [u8; 8] = [1, 0, 0, 0, 0, 0xFF, 0, 0x10];

    /// Labels that no picture has: the A button's, and any other control's.
    fn unpictured(controls: &[PadControl]) -> Option<Vec<&'static str>> {
        let name = |control: &PadControl| if *control == PadControl::A { "\u{D1}" } else { "\u{C5}" };
        Some(controls.iter().map(name).collect())
    }

    /// Checks that the shapes `redrawn` names were drawn anew and every
    /// other shape kept the fixtures' picture.
    fn redrawn_only(movie: &[u8], redrawn: impl Fn(u16) -> bool) {
        for (id, body) in shape_bodies(movie) {
            assert_eq!(body != picture(id), redrawn(id), "{id}");
        }
    }

    #[test]
    fn every_known_icon_becomes_its_keys_picture() {
        let icons = known_icons();
        let fill_of = |[r, g, b, a]: [u8; 4]| [1, 0, r, g, b, a, 0, 0x10];

        // No character is asked for: every key has a picture.
        let redrawn = key_caps(&icon_movie(&icons), &|c| panic!("{c}")).unwrap();

        let bodies: HashMap<u16, &[u8]> = shape_bodies(&redrawn).into_iter().collect();
        for (number, shapes) in icons {
            let pad = controls(number).unwrap();
            let layers = keys::picture(pad, &input_labels(pad).unwrap()).unwrap();
            assert!((2..=3).contains(&layers.len()), "{number}");
            for (index, shape) in shapes.iter().enumerate() {
                match layers.get(index) {
                    Some((rgba, _)) => assert_eq!(fill(bodies[shape]), fill_of(*rgba), "{shape}"),
                    None => assert_eq!(bodies[shape].len(), 13, "{shape}"),
                }
            }
        }
    }

    #[test]
    fn a_key_without_a_picture_becomes_a_white_cap_under_a_black_label() {
        let mut icons = known_icons();
        // An icon whose number is not a gamepad control keeps its picture.
        icons.push((3, vec![1, 2]));
        let original = icon_movie(&icons);

        let redrawn = draw_key_caps(&original, &square, &unpictured).unwrap();

        let bodies = shape_bodies(&redrawn);
        assert_eq!(bodies.len(), 3 * ICONS.len() + 2);
        for (id, body) in bodies {
            let empty = [
                &id.to_le_bytes()[..],
                &[0x08, 0x00, 1, 0, 0, 0, 0, 0xFF, 0, 0x10, 0x00],
            ]
            .concat();
            match (id < 100, id % 100) {
                (true, _) => assert_eq!(body, picture(id), "{id}"),
                (false, 0) => assert_eq!(fill(body), WHITE_FILL, "{id}"),
                (false, 1) => assert_eq!(fill(body), BLACK_FILL, "{id}"),
                (false, _) => assert_eq!(body, empty, "{id}"),
            }
        }
        assert_eq!(
            redrawn[4..8],
            u32::try_from(redrawn.len()).unwrap().to_le_bytes()
        );
        // Sprites, classes and the end tag are as they were.
        let others = |movie| {
            fixture_tags(movie)
                .into_iter()
                .filter(|&(code, _)| code != DEFINE_SHAPE_3)
                .map(|(code, body)| (code, body.to_vec()))
                .collect::<Vec<_>>()
        };
        assert_eq!(others(&redrawn), others(&original));
    }

    #[test]
    fn a_movie_with_few_known_icons_is_not_the_icon_movie() {
        // 19 known numbers, the face buttons among them.
        let mut icons = known_icons();
        icons.retain(|&(number, _)| number >= 21);
        icons.truncate(19);
        icons.push((3, vec![1, 2]));

        assert_eq!(
            key_caps(&icon_movie(&icons), &square),
            Err(Refusal::NotIconMovie)
        );
        assert_eq!(key_caps(b"GFX", &square), Err(Refusal::NotIconMovie));
    }

    #[test]
    fn a_movie_with_few_icons_of_two_shapes_is_not_the_icon_movie() {
        // Every number is known, but each icon is a single shape.
        let icons: Vec<(u32, Vec<u16>)> = known_icons()
            .into_iter()
            .map(|(number, shapes)| (number, shapes[..1].to_vec()))
            .collect();

        assert_eq!(
            key_caps(&icon_movie(&icons), &square),
            Err(Refusal::NotIconMovie)
        );
    }

    #[test]
    fn a_movie_with_a_button_leaves_its_icons_alone() {
        // A button's records name characters too.
        let button = tag(34, &[1, 0, 0, 0, 0, 0]);
        let movie = with_first_tag(&icon_movie(&known_icons()), &button);

        assert_eq!(key_caps(&movie, &square), Err(Refusal::Unreadable));
    }

    #[test]
    fn a_movie_without_the_face_buttons_is_not_the_icon_movie() {
        let mut icons = known_icons();
        icons.retain(|&(number, _)| number != 33);

        assert_eq!(
            key_caps(&icon_movie(&icons), &square),
            Err(Refusal::NotIconMovie)
        );
    }

    #[test]
    fn a_movie_where_no_icon_can_be_drawn_is_left_alone() {
        assert_eq!(
            draw_key_caps(&icon_movie(&known_icons()), &|_| None, &unpictured),
            Err(Refusal::NothingDrawn)
        );
    }

    #[test]
    fn many_classes_and_sprites_are_looked_up_once_each() {
        // Classes that each named every sprite would take minutes here.
        let mut parts = parts(&known_icons());
        for id in 1..=59_999u16 {
            parts.classes.push((id, "extra_4".to_owned()));
            parts.sprites.push((id, Vec::new()));
        }

        let movie = parts.movie();

        let started = Instant::now();
        let redrawn = key_caps(&movie, &square);

        assert!(redrawn.is_ok());
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn an_icon_that_shares_a_shape_with_any_sprite_keeps_its_picture() {
        let mut parts = parts(&known_icons());
        // A sprite with no class draws icon 4's back shape too.
        parts.sprites.push((100, vec![place(1, 400)]));

        let redrawn = key_caps(&parts.movie(), &square).unwrap();

        redrawn_only(&redrawn, |id| id / 100 != 4);
    }

    #[test]
    fn an_icon_placing_something_other_than_a_shape_keeps_its_picture() {
        let mut parts = parts(&known_icons());
        // Icon 4's label is no shape of the movie.
        parts.shapes.retain(|&shape| shape != 401);

        let redrawn = key_caps(&parts.movie(), &square).unwrap();

        redrawn_only(&redrawn, |id| id / 100 != 4);
    }

    #[test]
    fn an_icon_whose_shape_is_defined_twice_keeps_its_picture() {
        let mut parts = parts(&known_icons());
        parts.shapes.push(400);

        let redrawn = key_caps(&parts.movie(), &square).unwrap();

        redrawn_only(&redrawn, |id| id / 100 != 4);
    }

    #[test]
    fn an_icon_with_a_mask_keeps_its_picture() {
        let mut parts = parts(&known_icons());
        parts.sprites[0].1[2] = mask(3, 402);

        let redrawn = key_caps(&parts.movie(), &square).unwrap();

        redrawn_only(&redrawn, |id| id / 100 != 4);
    }

    #[test]
    fn the_back_shape_is_found_by_depth_not_by_tag_order_or_id() {
        let icons = known_icons();
        let mut parts = parts(&icons);
        // Every icon places its shapes in id order, at depths 3, 2 and 1.
        for ((_, own), (_, shapes)) in parts.sprites.iter_mut().zip(&icons) {
            *own = (1..=3)
                .rev()
                .zip(shapes)
                .map(|(depth, &shape)| place(depth, shape))
                .collect();
        }

        let redrawn = draw_key_caps(&parts.movie(), &square, &unpictured).unwrap();

        for (id, body) in shape_bodies(&redrawn) {
            match id % 100 {
                2 => assert_eq!(fill(body), WHITE_FILL, "{id}"),
                1 => assert_eq!(fill(body), BLACK_FILL, "{id}"),
                _ => assert_eq!(body.len(), 13, "{id}"),
            }
        }
    }

    #[test]
    fn an_icon_that_changes_over_frames_keeps_its_picture() {
        let mut parts = parts(&known_icons());
        // Icon 4 places its last shape in a second frame.
        parts.sprites[0].1.insert(2, tag(SHOW_FRAME, &[]));

        let redrawn = key_caps(&parts.movie(), &square).unwrap();

        redrawn_only(&redrawn, |id| id / 100 != 4);
    }

    #[test]
    fn a_placement_that_cannot_be_read_leaves_the_movie_alone() {
        let mut parts = parts(&known_icons());
        parts
            .sprites
            .push((100, vec![tag(PLACE_OBJECT_3, &[0, 0, 1, 0])]));

        assert_eq!(key_caps(&parts.movie(), &square), Err(Refusal::Unreadable));
    }

    #[test]
    fn a_second_icon_with_a_number_keeps_its_picture() {
        let mut icons = known_icons();
        icons.push((30, vec![1, 2]));

        let redrawn = key_caps(&icon_movie(&icons), &square).unwrap();

        redrawn_only(&redrawn, |id| id >= 100);
    }

    #[test]
    fn an_icon_whose_key_has_no_glyph_keeps_its_picture() {
        let not_as = |character: char| if character == '\u{D1}' { None } else { square(character) };

        let redrawn = draw_key_caps(&icon_movie(&known_icons()), &not_as, &unpictured).unwrap();

        // Icon 30 is the A button's.
        redrawn_only(&redrawn, |id| id / 100 != 30);
    }

    #[test]
    fn the_enter_key_labels_the_a_button_and_backspace_the_b_button() {
        let drawn = key_caps(&icon_movie(&known_icons()), &square).unwrap();
        // The same as the key's picture drawn into the icon's shapes alone.
        for (number, key) in [(30, "\u{21B5}"), (31, "\u{232B}")] {
            let shapes = [0, 1, 2].map(|at| 100 * u16::try_from(number).unwrap() + at);
            let layers = keys::picture(controls(number).unwrap(), &[key]).unwrap();
            let wanted = gfx::Movie::parse(&drawn).unwrap().replace_shapes(&playstation::drawn_as(&layers, &shapes).unwrap());
            assert_eq!(wanted.as_ref(), Some(&drawn), "{key}");
        }
        assert_eq!(key_label(VK_RETURN), Some("\u{21B5}"));
        assert_eq!(key_label(VK_BACK), Some("\u{232B}"));
        assert_eq!(controls(30), Some(&[PadControl::A][..]));
        assert_eq!(controls(31), Some(&[PadControl::B][..]));
    }

    #[test]
    fn each_character_is_asked_for_once() {
        let asked = Cell::new(0);
        let counting = |character| {
            asked.set(asked.get() + 1);
            square(character)
        };

        draw_key_caps(&icon_movie(&known_icons()), &counting, &unpictured).unwrap();

        assert_eq!(asked.get(), 2);
    }

    #[test]
    fn every_key_of_the_stand_in_pad_has_a_label() {
        for control in ICONS.iter().flat_map(|(_, controls)| controls.iter()) {
            assert!(key_label(fallback_key(*control)).is_some(), "{control:?}");
        }
        assert_eq!(key_label(0x1B), Some("Esc"));
        assert_eq!(key_label(b'Q'), Some("Q"));
        assert_eq!(key_label(0x70), Some("F1"));
        assert_eq!(key_label(0xFF), None);
        // The wheel, each Shift, and the signs as a US keyboard prints them.
        assert_eq!([0x0E, 0x0F, 0xA0, 0xA1].map(key_label), [Some("Wheel\u{2191}"), Some("Wheel\u{2193}"), Some("LShift"), Some("RShift")]);
        let signs: String = (0xBA..=0xDE).filter_map(key_label).collect();
        assert_eq!(signs, ";=,-./`[\\]'");
        assert_eq!(super::sign('\u{F1}'), None);
    }

    #[test]
    fn bound_keys_name_each_control_by_its_first_key_with_a_label() {
        use super::labels_for;
        let bound = vec![
            (PadControl::A, vec![0xFF, 0x10, 0x0D]),
            (PadControl::RightTrigger, vec![0x01]),
            (PadControl::X, vec![0x20]),
            (PadControl::Y, vec![b'5']),
        ];
        assert_eq!(labels_for(Some(&bound), &[PadControl::A]), Some(vec!["Shift"]));
        assert_eq!(labels_for(Some(&bound), &[PadControl::RightTrigger]), Some(vec!["LMB"]));
        assert_eq!(labels_for(Some(&bound), &[PadControl::X, PadControl::Y]), Some(vec!["Space", "5"]));
        // Not bound to keyboard keys (the right stick is the mouse): show Mouse key caps
        // instead of leaving the controller (R) stick icon.
        assert_eq!(labels_for(Some(&bound), &[PadControl::RightStickUp]), Some(vec!["M\u{2191}"]));
        assert_eq!(
            labels_for(
                Some(&bound),
                &[
                    PadControl::RightStickUp,
                    PadControl::RightStickLeft,
                    PadControl::RightStickDown,
                    PadControl::RightStickRight,
                ]
            ),
            Some(vec!["Mouse"])
        );
        // Unbound non-stick control still keeps its gamepad picture.
        assert_eq!(labels_for(Some(&bound), &[PadControl::View]), None);
        // Without bindings, the stand-in pad's keys.
        assert_eq!(labels_for(None, &[PadControl::A]), Some(vec!["\u{21B5}"]));
    }

    fn line(x: i32, y: i32) -> Edge {
        Edge::Line(Point { x, y })
    }

    #[test]
    fn tab_and_caps_have_a_symbol_above_the_name() {
        for (key, parts) in [("Tab", 4), ("Caps", 3)] {
            assert_eq!(super::cap(&[key]), super::cap(&["A"]));
            let ink = label(&[key], &squares(key)).unwrap();
            assert_eq!(ink.len(), parts + key.len());
            let above = ink.iter().filter(|c| c.points().all(|p| p.y < 700));
            let below = ink.iter().filter(|c| c.points().all(|p| p.y >= 700));
            assert_eq!(above.count(), parts, "{key}");
            assert_eq!(below.count(), key.len(), "{key}");
            assert!(super::gfx::shape(1, super::BLACK, &ink).is_some());
            assert!(label(&[key], &squares("a")).is_none());
        }
    }

    #[test]
    fn ctrl_and_alt_keep_their_centred_labels_on_shorter_caps() {
        for key in ["Ctrl", "Alt"] {
            let cap = super::cap(&[key]);
            assert_eq!(cap.points().map(|p| p.y).min(), Some(188));
            assert_eq!(cap.points().map(|p| p.y).max(), Some(1092));
            let text = label(&[key], &squares(key)).unwrap();
            assert_eq!(text.len(), key.len());
            let ys = || text.iter().flat_map(Contour::points).map(|p| p.y);
            assert_eq!(ys().min().unwrap() + ys().max().unwrap(), super::CELL_TWIPS);
        }
    }

    #[test]
    fn combinations_keep_a_plain_square_and_one_centred_row() {
        for keys in [["Alt", "Tab"], ["Ctrl", "Caps"]] {
            let text = keys.concat();
            let glyphs = squares(&text);
            assert_eq!(super::cap(&keys), super::cap(&["A"]));
            assert_eq!(label(&keys, &glyphs), label(&[&text], &glyphs));
        }
    }

    #[test]
    fn one_character_is_centred_at_the_tallest_size() {
        // Half an em drawn 640 twips tall, around the middle of a 1280-twip
        // cell.
        assert_eq!(
            label(&["A"], &squares("A")),
            Some(vec![Contour {
                start: Point { x: 320, y: 960 },
                edges: vec![
                    line(320, 320),
                    line(960, 320),
                    line(960, 960),
                    line(320, 960)
                ],
            }])
        );
    }

    #[test]
    fn four_keys_are_set_in_two_rows_inside_the_margin() {
        let contours = label(&["A", "B", "C", "D"], &squares("ABCD")).unwrap();

        // 1.55 ems of height fill the 780 twips between the margins.
        let starts: Vec<Point> = contours.iter().map(|contour| contour.start).collect();
        assert_eq!(
            starts,
            [
                Point { x: 363, y: 502 },
                Point { x: 665, y: 502 },
                Point { x: 363, y: 1030 },
                Point { x: 665, y: 1030 },
            ]
        );
        assert_eq!(
            contours[0].edges,
            [
                line(363, 250),
                line(615, 250),
                line(615, 502),
                line(363, 502)
            ]
        );
    }

    #[test]
    fn two_keys_of_four_characters_stay_in_one_row() {
        let contours = label(&["Esc", "\u{21B5}"], &squares("Esc\u{21B5}")).unwrap();

        assert_eq!(contours.len(), 4);
        assert!(
            contours
                .iter()
                .all(|contour| contour.start.y == contours[0].start.y)
        );
    }

    #[test]
    fn a_label_with_a_character_without_a_glyph_is_not_drawn() {
        assert_eq!(label(&["A", "B"], &squares("A")), None);
        assert_eq!(label(&[], &squares("A")), None);
    }

    #[test]
    fn a_class_name_gives_the_number_after_its_last_underscore() {
        assert_eq!(icon_number(b"icon_12"), Some(12));
        assert_eq!(icon_number(b"a_b_7"), Some(7));
        assert_eq!(icon_number(b"7"), None);
        assert_eq!(icon_number(b"icon_"), None);
        assert_eq!(icon_number(b"icon_1a"), None);
        assert_eq!(icon_number(b""), None);
        assert_eq!(icon_number(b"icon_99999999999"), None);
    }

    #[test]
    fn live_a_and_x_select_separate_literal_and_handbrake_sprites() {
        use super::{KeyCapLayout, LITERAL_A_SLOT, Style, cap_number, cap_probe, draw_key_caps, labels_for};
        use larp_formats::gfx::Movie;

        let own = super::playstation::tests::title_like();
        let normal = [
            (PadControl::A, vec![0x10, VK_RETURN]),
            (PadControl::X, vec![0x20, b'X']),
            (PadControl::Y, vec![b'F']),
        ];
        let keys = draw_key_caps(&own, &square, &|c| labels_for(Some(&normal), c)).unwrap();
        let looks: [(Option<Style>, &[u8]); 2] = [(None, &own), (Some(Style::KeyCaps), &keys)];
        let bindings = [
            (PadControl::A, vec![0x20]),
            (PadControl::X, vec![b'X']),
            (LITERAL_A_SLOT, vec![VK_RETURN]),
        ];
        let draw = |bindings: &[(PadControl, Vec<u8>)]| {
            let driving = draw_key_caps(&own, &square, &|c| labels_for(Some(bindings), c)).unwrap();
            super::with_alternates(&keys, &looks, Some(&driving), None).unwrap().0
        };
        let combined = draw(&bindings);
        let bodies: HashMap<u16, &[u8]> = shape_bodies(&combined).into_iter().collect();
        let movie = Movie::parse(&combined).unwrap();
        let classes = movie.classes().unwrap();
        let sprites = movie.sprites().unwrap();
        let driving_icons = classes.iter().filter(|(_, name)| name.starts_with(super::DRIVE_PLATFORM))
            .fold(0u64, |bits, (_, name)| bits | (1 << icon_number(name).unwrap()));
        let selected = |layout: KeyCapLayout, number| {
            let source = cap_number(&cap_probe(number).unwrap()).unwrap();
            let mut names = super::LOOKS
                .map(|style| super::icon_class(super::alternate_platform(style), number))
                .to_vec();
            super::add_gameplay_caps(&mut names, number, u64::MAX, driving_icons);
            let name = &names[layout.marker(source)];
            let &(id, _) = classes.iter().find(|(_, class)| *class == name.as_slice()).unwrap();
            let sprite = sprites.iter().find(|s| s.id == id).unwrap();
            let front = super::still_shapes(sprite).unwrap()[1];
            // The face with its lettering, without the shape's id.
            (name.clone(), &bodies[&front][2..])
        };
        let moved = KeyCapLayout::driving_with_literals(
            |from| Some(if from == 6 { 7 } else { from }), &[6, 7],
        );
        let land = KeyCapLayout::driving_with_literals(Some, &[6, 7]);
        let normal = KeyCapLayout::default();
        let partial = KeyCapLayout::foot(|from| match from {
            6 => 10, 7 => 6, 10 => 5, other => other,
        });
        assert_eq!(selected(partial, 30), selected(normal, 32));
        assert_eq!(selected(partial, 32).0, super::icon_class(super::alternate_platform(None), 32));
        let (literal, enter) = selected(moved, 30);
        assert_eq!(literal, super::icon_class(super::DRIVE_PLATFORM, 33));
        // The title draws its hold indicator separately. The same X icon
        // switches from Space to X while riding, unless handbrake owns X.
        let (riding_x, x_label) = selected(land, 32);
        assert_eq!(riding_x, super::icon_class(super::DRIVE_PLATFORM, 32));
        assert_ne!(x_label, selected(normal, 32).1);
        assert_eq!(selected(normal, 32).1, selected(land, 30).1);
        assert_eq!(selected(moved, 32), selected(land, 30));
        assert_eq!(selected(land, 30).0, super::icon_class(super::DRIVE_PLATFORM, 30));
        let collision = KeyCapLayout::driving_with_literals(|_| Some(6), &[6]);
        assert_eq!(selected(collision, 30), selected(normal, 30));
        assert_eq!(selected(moved, 33), selected(normal, 33));
        assert_ne!(enter, selected(normal, 30).1);
        assert_ne!(enter, selected(moved, 32).1);
        let missing = draw(&bindings[..2]);
        let missing = Movie::parse(&missing).unwrap();
        assert!(!missing.classes().unwrap().iter().any(|(_, name)| *name == literal.as_slice()));
    }

    /// Whether icon `number` of a look of `movie`, served from [`playstation::tests::title_like`],
    /// is the picture of `labels`.
    fn shows(movie: &[u8], platform: &[u8], number: u32, labels: &[&str]) -> bool {
        let served = gfx::Movie::parse(movie).unwrap();
        let name = super::icon_class(platform, number);
        let &(id, _) = served.classes().unwrap().iter().find(|(_, class)| *class == name.as_slice()).unwrap();
        let shapes = super::still_shapes(served.sprites().unwrap().iter().find(|s| s.id == id).unwrap()).unwrap();
        let bodies: HashMap<u16, &[u8]> = shape_bodies(movie).into_iter().collect();
        // The same picture drawn into the title's own shapes of that icon.
        let first = 100 * u16::try_from(number).unwrap();
        let layers = keys::picture(controls(number).unwrap(), labels).unwrap();
        let drawn = playstation::drawn_as(&layers, &[first, first + 1, first + 2]).unwrap();
        let own = playstation::tests::title_like();
        let drawn = gfx::Movie::parse(&own).unwrap().replace_shapes(&drawn).unwrap();
        let wanted: HashMap<u16, &[u8]> = shape_bodies(&drawn).into_iter().collect();
        // (Without the shapes' ids.)
        shapes.iter().zip(first..).all(|(at, from)| bodies[at][2..] == wanted[&from][2..])
    }

    #[test]
    fn a_cars_radio_shows_the_right_sticks_own_keys_and_looking_around_the_mouse() {
        use super::{DRIVE_PLATFORM, STICK_ICONS, STICK_PROBE, Style, alternate_platform, labels_for, with_alternates};
        use PadControl as C;

        let own = playstation::tests::title_like();
        let normal = [(C::A, vec![0x10]), (C::RightStick, vec![b'C'])];
        let keys = draw_key_caps(&own, &square, &|c| labels_for(Some(&normal), c)).unwrap();
        let looks: [(Option<Style>, &[u8]); 2] = [(None, &own), (Some(Style::KeyCaps), &keys)];
        let served = |driving: &[(C, Vec<u8>)]| {
            let driving = draw_key_caps(&own, &square, &|c| labels_for(Some(driving), c)).unwrap();
            with_alternates(&keys, &looks, Some(&driving), None).unwrap().0
        };
        let key_caps = alternate_platform(Some(Style::KeyCaps));

        let sticks = [(C::RightStickUp, vec![b'I']), (C::RightStickDown, vec![b'K']), (C::RightStickLeft, vec![b'J']), (C::RightStickRight, vec![b'L'])];
        let movie = served(&sticks);
        for (number, labels) in [
            (21, &["I"][..]), (22, &["K"]), (23, &["J"]), (24, &["L"]), (27, &["I", "K"]), (28, &["J", "L"]),
            (26, &["I", "J", "K", "L"]), (29, &["I", "J", "K", "L"]), (59, &["I", "J", "K", "L"]),
        ] {
            assert!(STICK_ICONS.contains(&number), "{number}");
            assert!(shows(&movie, DRIVE_PLATFORM, number, labels), "{number}");
        }
        // Everywhere else the mouse looks around.
        assert!(shows(&movie, key_caps, 21, &["M\u{2191}"]));
        for number in [26, 27, 28, 29, 59] {
            assert!(shows(&movie, key_caps, number, &["Mouse"]), "{number}");
        }
        // The live icons ask which it is; every look they can show is a class of the movie.
        assert!(movie.windows(STICK_PROBE.len()).any(|at| at == STICK_PROBE));
        assert!(controls(25).is_some() && !STICK_ICONS.contains(&25), "the stick's click has a key of its own");
        // Without those keys the mouse stays.
        assert!(shows(&served(&[]), DRIVE_PLATFORM, 27, &["Mouse"]));
    }

    #[test]
    fn a_pilots_icons_show_the_keys_that_fly_and_the_others_what_they_did() {
        use super::{FLIGHT_PLATFORM, FLIGHT_PROBE, Style, alternate_platform, labels_for, with_alternates};
        use PadControl as C;

        let own = playstation::tests::title_like();
        let foot = [
            (C::RightTrigger, vec![0x01]), (C::LeftTrigger, vec![0x02]), (C::LeftStickUp, vec![b'W']), (C::LeftStickDown, vec![b'S']),
            (C::LeftStickLeft, vec![b'A']), (C::LeftStickRight, vec![b'D']), (C::LeftStick, vec![0x11]), (C::B, vec![b'R']),
        ];
        let flight = [
            (C::RightTrigger, vec![b'W', 0x01]), (C::LeftTrigger, vec![b'S', 0x02]), (C::LeftStickUp, vec![0x10]), (C::LeftStickDown, vec![0x11]),
            (C::LeftStickLeft, vec![b'A']), (C::LeftStickRight, vec![b'D']), (C::LeftStick, vec![b'G']), (C::B, vec![b'E']),
        ];
        let keys = draw_key_caps(&own, &square, &|c| labels_for(Some(&foot), c)).unwrap();
        let flying = draw_key_caps(&own, &square, &|c| labels_for(Some(&flight), c)).unwrap();
        let looks: [(Option<Style>, &[u8]); 2] = [(None, &own), (Some(Style::KeyCaps), &keys)];
        let movie = with_alternates(&keys, &looks, None, Some(&flying)).unwrap().0;
        for (number, on_foot, in_flight) in [
            (37, &["LMB"][..], &["W"][..]), (35, &["RMB"], &["S"]), (12, &["W"], &["Shift"]), (13, &["S"], &["Ctrl"]),
            (14, &["A"], &["A"]), (15, &["D"], &["D"]), (16, &["Ctrl"], &["G"]), (31, &["R"], &["E"]),
            (18, &["W", "S"], &["Shift", "Ctrl"]), (17, &["W", "A", "S", "D"], &["Shift", "A", "Ctrl", "D"]),
        ] {
            assert!(shows(&movie, alternate_platform(Some(Style::KeyCaps)), number, on_foot), "{number}");
            assert!(shows(&movie, FLIGHT_PLATFORM, number, in_flight), "{number}");
        }
        // Nobody looks around with other keys there.
        let served = gfx::Movie::parse(&movie).unwrap();
        for number in super::STICK_ICONS {
            assert!(!served.classes().unwrap().iter().any(|(_, class)| *class == super::icon_class(FLIGHT_PLATFORM, number)));
        }
        // The live icon of each button is there, and those of the sticks ask for it.
        let asks = |probe: &[u8]| movie.windows(probe.len()).any(|at| at == probe);
        assert!(super::PAD_ICONS.into_iter().all(|number| asks(&super::cap_probe(number).unwrap())));
        assert!(asks(FLIGHT_PROBE));
    }

    #[test]
    fn a_stick_or_button_icon_a_movie_places_itself_is_live_too() {
        use super::{ICON_CLASS, PAD_ICONS, PLACED_PLATFORM, STICK_ICONS, Style, icon_class, labels_for, with_alternates};
        use larp_formats::gfx::{Change, Movie};
        use PadControl as C;

        let own = playstation::tests::title_like();
        let keys = Style::KeyCaps.redraw(&own, &square).unwrap();
        let looks: [(Option<Style>, &[u8]); 2] = [(None, &own), (Some(Style::KeyCaps), &keys)];
        let sticks = [(C::RightStickUp, vec![b'I']), (C::RightStickDown, vec![b'K']), (C::RightStickLeft, vec![b'J']), (C::RightStickRight, vec![b'L'])];
        let driving = draw_key_caps(&own, &square, &|c| labels_for(Some(&sticks), c)).unwrap();
        let (served, _) = with_alternates(&keys, &looks, Some(&driving), Some(&keys)).unwrap();
        let (without, _) = with_alternates(&keys, &looks, None, None).unwrap();

        // What the title's own sprite of an icon places.
        let places = |movie: &Movie, number: u32| -> Vec<u16> {
            let name = icon_class(b"platform_xbsx", number);
            let &(id, _) = movie.classes().unwrap().iter().find(|(_, class)| *class == name.as_slice()).unwrap();
            let sprite = movie.sprites().unwrap().into_iter().find(|s| s.id == id).unwrap();
            sprite.placements.iter().map(|p| match p.change {
                Change::Place(character) => character,
                _ => panic!("{number}"),
            }).collect()
        };
        assert!(icon_class(b"platform_xbsx", 27).starts_with(ICON_CLASS));
        let (served, without, base) = (Movie::parse(&served).unwrap(), Movie::parse(&without).unwrap(), Movie::parse(&keys).unwrap());
        for number in STICK_ICONS {
            let [instance] = places(&served, number)[..] else { panic!("{number}") };
            let class = icon_class(PLACED_PLATFORM, number);
            assert!(served.classes().unwrap().contains(&(instance, class.as_slice())), "{number}");
            // Without those keys there is no other look to follow.
            assert_eq!(places(&without, number), places(&base, number), "{number}");
        }
        // A button's key cap goes by the layout: X is R and not Space while R presses it.
        for number in PAD_ICONS {
            let [instance] = places(&served, number)[..] else { panic!("{number}") };
            let class = icon_class(PLACED_PLATFORM, number);
            assert!(served.classes().unwrap().contains(&(instance, class.as_slice())), "{number}");
        }
        // Every other icon is as it was.
        for number in [12, 18] {
            assert_eq!(places(&served, number), places(&base, number), "{number}");
        }
    }

    #[test]
    fn the_served_icon_movie_exports_every_look_under_its_own_classes() {
        use larp_formats::gfx::{Change, Movie};

        use super::playstation::tests::title_like;
        use super::{ICON_CLASS, Style, alternate_platform, with_alternates};

        let own = title_like();
        let keys = Style::KeyCaps.redraw(&own, &square).unwrap();
        let looks: [(Option<Style>, &[u8]); 2] = [(None, &own), (Some(Style::KeyCaps), &keys)];

        let (combined, exported) = with_alternates(&keys, &looks, Some(&keys), None).unwrap();

        let movie = Movie::parse(&combined).expect("a whole movie, its length in its header");
        let classes = movie.classes().unwrap();
        let sprites = movie.sprites().unwrap();
        let counts = movie.shape_counts();
        for icon in [16, 30, 31, 32, 35, 36, 37] {
            let drive = super::icon_class(super::DRIVE_PLATFORM, icon);
            let available = exported[1].numbers & (1 << icon) != 0;
            assert_eq!(classes.iter().any(|(_, class)| *class == drive.as_slice()), available);
        }
        for look in &exported {
            assert!(look.numbers.count_ones() >= 20, "{look:?}");
            for number in (0..u64::BITS).filter(|n| look.numbers & (1 << n) != 0) {
                let mut name = alternate_platform(look.style).to_vec();
                name.extend(&ICON_CLASS[b"platform_xbsx".len()..]);
                name.extend(number.to_string().bytes());
                let (sprite, _) = classes.iter().find(|(_, class)| *class == name.as_slice()).unwrap();
                // A sprite of its own, placing shapes of its own.
                let sprite = sprites.iter().find(|s| s.id == *sprite).unwrap();
                for placement in &sprite.placements {
                    if let Change::Place(shape) = placement.change {
                        assert_eq!(counts.get(&shape), Some(&1), "{name:?}");
                    }
                }
            }
        }
        // The title's own classes are kept, showing the base look.
        let base = Movie::parse(&keys).unwrap();
        for (id, class) in base.classes().unwrap() {
            assert!(classes.contains(&(id, class)));
        }
        assert_eq!(exported.iter().map(|look| look.style).collect::<Vec<_>>(), [None, Some(Style::KeyCaps)]);
    }

}
