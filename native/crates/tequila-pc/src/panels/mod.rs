//! Panels of ours over the picture (`docs/PC_RENDER.md`, "Panels"): how the game runs (F3, F9: [`overlay`]) and the player's settings (F1, or F10).
//!
//! Tequila's own are in [`tequila`]: F9, F10, F11. The others here come with the imported menu ([`f1`]), and only if that is asked for, but for notices
//! and the achievements' page.
//!
//! A thread of its own has them. The thread hears the keys from the window, reads the pads, does what the
//! player wants, and paints a panel anew when something on it has changed. The renderer asks with every picture what lies over it: a look at one number as long as nothing does.
pub(crate) mod awards;
mod awards_glyphs;
pub(crate) mod building;
pub(crate) mod curtain;
pub(crate) mod f1;
pub(crate) use f1::set_by_rows;
mod figures;
pub(crate) mod leave;
mod limits;
pub(crate) mod load;
mod notice;
pub(crate) mod overlay;
mod page;
mod paint;
mod quick_card;
pub(crate) mod tequila;
pub(crate) mod trophy;
pub(crate) mod waiting;

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::*};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use tequila_input::{Asked, mnk, pad};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, MAPVK_VSC_TO_VK_EX, MapVirtualKeyW, VK_SHIFT};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, HTCLIENT, IDC_ARROW, LoadCursorW, SetCursor, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDBLCLK, WM_RBUTTONDOWN, WM_SETCURSOR, WM_SYSCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN,
};

use crate::{render, rows, screenshot, settings};
use crate::achievements::page::{self as awards_page, Go};
use figures::Figures;
use load::Load;
use notice::Notices;
pub(crate) use notice::{brief, show as notice, strip};
use page::Page;

/// A panel as it lies over a picture.
pub(crate) struct Pane {
    /// Its upper left corner in the picture.
    pub(crate) at: [u32; 2],
    pub(crate) size: [u32; 2],
    /// Row by row: blue in the lowest byte, green, red, and how much it covers. The colours are multiplied by that.
    pub(crate) texels: Vec<u32>,
}

/// The menu is open, or what closed it is still held.
static OPEN: AtomicBool = AtomicBool::new(false);
/// The one that is asked for the menu: `menu_key`. What counts is [`menu_key`].
static MENU_KEY: AtomicU8 = AtomicU8::new(USUAL_MENU_KEY);
const USUAL_MENU_KEY: u8 = 0x79;
/// How much there is of the figures: none, how fast the game runs, all.
static FIGURES: AtomicU8 = AtomicU8::new(0);
/// The key that goes through the sizes of the figures, by Windows' number for it (0: none), and whether F7 may change the camera: `overlay_key` and
/// `first_person_key` in the settings.
static OVERLAY_KEY: AtomicU8 = AtomicU8::new(USUAL_OVERLAY_KEY);
const USUAL_OVERLAY_KEY: u8 = 0x78;
static FIRST_PERSON_KEY: AtomicBool = AtomicBool::new(true);
/// The size of the pictures the panels lie over: width, height.
static PICTURE: AtomicU64 = AtomicU64::new(0);
/// Something lies over them.
static ANY: AtomicBool = AtomicBool::new(false);
static PANES: Mutex<Vec<Arc<Pane>>> = Mutex::new(Vec::new());
static THREAD: OnceLock<Sender<Event>> = OnceLock::new();

/// What the thread hears of.
enum Event {
    /// The menu was opened or closed, there are more or fewer figures, or the picture has another size.
    Changed,
    /// A key went down or up.
    Key { vk: u8, down: bool },
    /// One of the quick card's went down.
    Card(u8),
    /// A pad asks for the menu, or to have it closed.
    Menu,
    /// The window is no longer in front: no key is held any more as far as it hears.
    Away,
    /// The achievements' page is to be looked at again.
    Page,
    /// A mouse button went down while Tequila's menu is open.
    Click(tequila::Click),
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

fn tell(event: Event) {
    if let Some(thread) = THREAD.get() {
        let _ = thread.send(event);
    }
}

/// Something that a panel shows was turned on or off elsewhere.
pub(crate) fn changed() {
    tell(Event::Changed);
}

/// Begins the thread that has the panels. Without it there are none, and the game runs as well.
pub fn install() {
    let (say, heard) = channel();
    match std::thread::Builder::new().name("pc-panels".into()).spawn(move || Panels::default().run(&heard)) {
        Ok(_) => _ = THREAD.set(say),
        Err(e) => tracing::warn!("panels: there are none: {e}"),
    }
    let begins = std::env::var("LARP_PERF_OVERLAY").unwrap_or_default();
    let figures = match begins.trim().to_ascii_lowercase().as_str() {
        "" | "0" | "off" => 0,
        "mini" | "small" | "simple" => 1,
        _ => 2,
    };
    FIGURES.store(figures, Relaxed);
    // (Tequila's figures read the variable themselves.)
    if !tequila::others() {
        FIGURES.store(0, Relaxed);
    }
    if tequila::others() && (figures > 0 || rows::limits() || rows::fps_line()) {
        tell(Event::Changed);
    }
}

/// What this PC is, in a line for the log.
pub(crate) fn pc() -> String {
    let mut memory = windows_sys::Win32::System::SystemInformation::MEMORYSTATUSEX { dwLength: 64, ..Default::default() };
    // SAFETY: a structure of the size it says.
    unsafe { windows_sys::Win32::System::SystemInformation::GlobalMemoryStatusEx(&mut memory) };
    let gib = |bytes: u64| bytes as f64 / f64::from(1 << 30);
    let windows = f1::base::rig::windows_build().map_or("?".into(), |build| build.to_string());
    let (all, free, kept) = (gib(memory.ullTotalPhys), gib(memory.ullAvailPhys), gib(memory.ullTotalPageFile));
    format!("{}; {all:.1} GiB of memory, {free:.1} free, {kept:.1} with the page file; Windows build {windows}", overlay::pc())
}

/// The menu or the achievements' page is open: pads, keys and the mouse are its own.
pub fn open() -> bool {
    OPEN.load(Relaxed) || awards_page::is_open() || leave::is_open()
}

/// As if the player had opened the menu, or closed it.
#[cfg(test)]
pub(crate) fn pretend(open: bool) {
    OPEN.store(open, Relaxed);
}

/// Whether there is anybody to paint panels and to close them again.
pub(crate) fn there_are_any() -> bool {
    THREAD.get().is_some()
}

/// Opens the menu.
pub(crate) fn open_menu() {
    if there_are_any() {
        // (The thread opens it, as for the pad's combination.)
        if !OPEN.load(Relaxed) {
            tell(Event::Menu);
        }
    }
}

/// The achievements' page was opened, or shows something else.
pub(crate) fn page_changed() {
    tell(Event::Page);
}

/// Whether this key is the performance overlay's.
pub(crate) fn is_overlay_key(vk: usize) -> bool {
    vk != 0 && vk == usize::from(OVERLAY_KEY.load(Relaxed))
}

/// Whether the key of a message is for the camera: F7, or what the player made it. (`first_person_key` frees F7 only.)
pub(crate) fn is_first_person_key(wparam: usize, lparam: isize) -> bool {
    (wparam != 0x76 || FIRST_PERSON_KEY.load(Relaxed)) && mnk::is_own_key(mnk::Own::FirstPerson, which(wparam, lparam))
}

/// The key that opens the menu, by Windows' number for it. F10 while the one that was chosen is somebody else's, so that there is always one that
/// does; and with the imported menu, which has its own.
pub(crate) fn menu_key() -> u8 {
    let key = MENU_KEY.load(Relaxed);
    if key == 0 || (key != USUAL_MENU_KEY && (tequila::others() || not_for_menu(key))) { USUAL_MENU_KEY } else { key }
}

/// Whether somebody has this key before the menu does: the overlay, the camera, the screenshots, a mod or a control of the game's. (Tequila's other
/// keys, `mnk::Own`, and the quick card's come after the menu's.)
pub(crate) fn not_for_menu(key: u8) -> bool {
    let vk = usize::from(key);
    is_overlay_key(vk) || is_first_person_key(vk, 0) || screenshot::is_key(vk) || mods_key(vk) || mnk::control_on(key)
}

/// Whether this key is the menu's.
pub(crate) fn is_menu_key(vk: usize) -> bool {
    // (Most keys are neither of the two it can be, and need no more questions.)
    (vk == usize::from(USUAL_MENU_KEY) || vk == usize::from(MENU_KEY.load(Relaxed))) && vk == usize::from(menu_key())
}

/// Whether the overlay's key is for the overlay now: the imported menu keeps F1 to F4, and an open menu every key but those with an F.
fn for_overlay(vk: usize, menu_open: bool, imported: bool) -> bool {
    is_overlay_key(vk) && !(imported && (0x70..=0x73).contains(&vk)) && (!menu_open || (0x70..=0x7B).contains(&vk))
}

/// Whether a mod that is loaded has this key.
pub(crate) fn mods_key(vk: usize) -> bool {
    (matches!(vk, 0x77 | 0x78) && tequila_input::fastermp_keys()) || tequila_input::mod_key(vk) || (vk == 0x73 && crate::mods::kerosene_menu())
}

fn more_figures() {
    if !tequila::others() {
        return tequila::more_figures();
    }
    FIGURES.store(overlay::next_size(FIGURES.load(Relaxed)), Relaxed);
    tell(Event::Changed);
}

/// Does what the player asked with a pad.
pub(crate) fn asked(what: Asked) {
    // (The free camera has the pads: nothing opens over it, the view stays, and a picture asked for there is one without our panels.)
    if crate::scene::photo::active() {
        if matches!(what, Asked::Screenshot) {
            screenshot::take_bare();
        }
        return;
    }
    match what {
        // (Without the thread nobody would close it again.)
        Asked::Menu if THREAD.get().is_some() => tell(Event::Menu),
        Asked::Figures => more_figures(),
        Asked::FirstPerson => settings::change_first_person(),
        Asked::FirstPersonSession => settings::first_person_session(),
        Asked::Screenshot => screenshot::take(),
        Asked::Trainer(name) if crate::trainer::action_index(name).is_some() => {
            crate::trainer::action_index(name).into_iter().for_each(|i| notice::brief(&crate::trainer::rows::run(i)));
        }
        Asked::Menu | Asked::Trainer(_) => tracing::warn!("panels: {what:?} was asked for, which is not here"),
    }
}

fn hide_overlay_in_photo_mode() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_PHOTO_MODE_HIDE_OVERLAY").is_ok_and(|v| v.trim() == "0"))
}

fn should_hide_panes(photo_mode: bool, menu_open: bool, hide_enabled: bool) -> bool {
    hide_enabled && photo_mode && !menu_open
}

/// What lies over a picture of this size.
pub(crate) fn over(size: [u32; 2]) -> Vec<Arc<Pane>> {
    let picture = u64::from(size[0]) << 32 | u64::from(size[1]);
    if PICTURE.load(Relaxed) != picture {
        PICTURE.store(picture, Relaxed);
        tell(Event::Changed);
    }
    if should_hide_panes(tequila_input::photo_mode(), open(), hide_overlay_in_photo_mode()) {
        return Vec::new();
    }
    if ANY.load(Acquire) { lock(&PANES).clone() } else { Vec::new() }
}

/// The menu reads what the player chose in it. (`settings`: the file they are in, which has been read.)
pub fn load(settings: std::path::PathBuf) {
    f1::load(settings);
}

const END: u8 = 0x23;

/// Whether that press is for VIPT: End (not the number pad's), for who has had VIPT on since the start, and not while the key does something else.
fn for_vipt(key: usize, lparam: isize, seen: bool, taken: impl FnOnce(u8) -> bool) -> bool {
    const EXTENDED: isize = 1 << 24;
    seen && key == usize::from(END) && lparam & EXTENDED != 0 && !taken(END)
}

/// Whether the player has that key for the game, a mod, or something else of Tequila's.
fn has_other_use(key: u8) -> bool {
    let own = [mnk::Own::NeuralRendering, mnk::Own::OnFoot, mnk::Own::CursorLock, mnk::Own::FirstPerson, mnk::Own::AutoCenter];
    mnk::control_on(key)
        || tequila_input::mod_key(key.into())
        || is_overlay_key(key.into())
        || screenshot::is_key(key.into())
        || own.into_iter().any(|own| mnk::is_own_key(own, key))
}

/// Alt+F4, which closes the game whatever is open.
fn closes(message: u32, wparam: usize, lparam: isize) -> bool {
    const F4: usize = 0x73;
    const ALT: isize = 1 << 29;
    message == WM_SYSKEYDOWN && wparam == F4 && lparam & ALT != 0
}

/// Whether a key that went down is for the free camera (`scene/photo.rs`), to open it. `vipts`: with Shift it is VIPT's, if that is there.
fn for_photo(its: bool, taken: bool, shift: bool, vipts: bool) -> bool {
    its && !taken && !(shift && vipts)
}

/// Keys while the free camera is out are its own, and its key opens it. `None`: the message is for somebody else.
fn photo_message(message: u32, wparam: usize, lparam: isize, again: bool) -> Option<bool> {
    use crate::scene::photo;
    const EXTENDED: isize = 1 << 24;
    let down = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN);
    if !down && !matches!(message, WM_KEYUP | WM_SYSKEYUP | WM_CHAR | WM_SYSCHAR) || closes(message, wparam, lparam) {
        return None;
    }
    if photo::active() {
        if down && !again {
            photo::key_down(which(wparam, lparam));
        }
        return Some(true);
    }
    let its = !matches!(message, WM_CHAR | WM_SYSCHAR) && photo::is_key(wparam, lparam & EXTENDED != 0);
    let taken = || is_menu_key(wparam) || is_overlay_key(wparam) || mods_key(wparam);
    // SAFETY: a plain question about a key.
    let shift = || unsafe { GetKeyState(VK_SHIFT.into()) } < 0;
    if !its || !for_photo(its, taken(), shift(), render::vipt::seen()) {
        return None;
    }
    if down && !again {
        photo::asked();
    }
    Some(true)
}

/// A message for the game's window. True: it was for a panel, and Windows has nothing more to do with it.
pub(crate) fn message(message: u32, wparam: usize, lparam: isize) -> bool {
    const F1: usize = 0x70;
    const F2: usize = 0x71;
    const F3: usize = 0x72;
    const F4: usize = 0x73;
    const F9: usize = 0x78;
    const F10: usize = 0x79;
    const F11: usize = 0x7A;
    const F12: usize = 0x7B;
    const STILL_DOWN: isize = 1 << 30;
    if THREAD.get().is_none() {
        return false;
    }
    let again = lparam & STILL_DOWN != 0;
    if !again && leave::is_open() && matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN) {
        tequila_input::note_keyboard_mouse();
    }
    let key = |down| tell(Event::Key { vk: which(wparam, lparam), down });
    // (While the menu waits for a key, any may be it.)
    let ours = !mnk::capturing_rebind();
    if ours && !open() && let Some(taken) = photo_message(message, wparam, lparam, again) {
        return taken;
    }
    // Let both key edges reach the mod, including system key messages.
    if matches!(message, WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP)
        && ours && !open()
        && mods_key(wparam)
    {
        return false;
    }
    // (Behind the mods: their keys are theirs. The imported menu has no place for the card.)
    if ours && !open() && !tequila::others()
        && matches!(message, WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP)
        && let Some(pressed) = quick_card::wants(wparam, matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN), !again)
    {
        if let Some(vk) = pressed {
            tell(Event::Card(vk));
        }
        return true;
    }
    // (F1 to F4 are only the imported menu's.)
    let theirs = ours && tequila::others();
    let overlays = for_overlay(wparam, open(), tequila::others());
    match message {
        WM_KEYDOWN | WM_SYSKEYDOWN if theirs && wparam == F2 => {
            if !again {
                rows::turn_limits();
            }
            true
        }
        // (With Alt it closes the window, which is Windows' affair.)
        WM_KEYDOWN if theirs && wparam == F4 => {
            if !again {
                rows::turn_fps_line();
            }
            true
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if ours && overlays => {
            if !again {
                more_figures();
            }
            true
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if theirs && wparam == F3 => {
            if !again {
                FIGURES.store(overlay::shown_or_not(FIGURES.load(Relaxed)), Relaxed);
                tell(Event::Changed);
            }
            true
        }
        WM_KEYDOWN | WM_SYSKEYDOWN if ours && screenshot::is_key(wparam) => {
            if !again {
                screenshot::take();
            }
            true
        }
        WM_KEYDOWN if ours && !open() && for_vipt(wparam, lparam, render::vipt::seen(), has_other_use) => {
            // SAFETY: a plain question about a key.
            let shift = unsafe { GetKeyState(VK_SHIFT.into()) } < 0;
            match shift {
                _ if again => {}
                false => settings::turn_vipt(),
                true => settings::turn_vipt_split(),
            }
            true
        }
        // (Behind the others: a key that somebody has stays his.)
        WM_KEYDOWN | WM_SYSKEYDOWN if ours && crate::journal::is_mark_key(wparam) => {
            if !again {
                crate::journal::marked();
            }
            true
        }
        // (With nothing to dismiss the key is the game's.)
        WM_KEYDOWN if ours && wparam == F11 && !again && tequila::dismiss() => true,
        // (Also with the menu open, whose keys are those without an F.)
        WM_KEYDOWN if ours && (F1..=F12).contains(&wparam) && is_first_person_key(wparam, lparam) && open() && !tequila::others() => {
            if !again {
                settings::change_first_person();
            }
            true
        }
        // (F10 comes as one of the system's keys; with Alt the others are not the menu's.)
        WM_KEYDOWN | WM_SYSKEYDOWN if open() || opens_menu(message, wparam) || (wparam == F1 && tequila::others()) => {
            if !again {
                key(true);
            }
            true
        }
        // (Windows would look for a menu bar and hold the game.)
        WM_SYSKEYDOWN if wparam == F10 => true,
        WM_KEYUP if wparam == F4 && tequila::others() => {
            key(false);
            true
        }
        WM_KEYUP | WM_SYSKEYUP if open() || overlays || wparam == F10 || is_menu_key(wparam) || (matches!(wparam, F1 | F2 | F3) && tequila::others()) => {
            key(false);
            true
        }
        WM_CHAR | WM_SYSCHAR => open(),
        // (The game has its cursor hidden. The low half says what part of the window the mouse is over.)
        WM_SETCURSOR if open() && lparam as u16 == HTCLIENT as u16 => {
            // SAFETY: Windows' own arrow, on the window's thread.
            unsafe { SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_ARROW)) };
            true
        }
        WM_KILLFOCUS => {
            crate::scene::photo::lost_focus();
            tell(Event::Away);
            false
        }
        _ => false,
    }
}

fn opens_menu(message: u32, vk: usize) -> bool {
    is_menu_key(vk) && (message == WM_KEYDOWN || vk == usize::from(USUAL_MENU_KEY))
}

/// The mouse over the game's window: its clicks and its wheel are the menu's while that is open.
pub(crate) fn pointer(window: HWND, message: u32, wparam: usize, lparam: isize) {
    if !open() {
        return;
    }
    use f1::base::mouse;
    let leaving = leave::is_open();
    if leaving {
        match message {
            WM_MOUSEMOVE => leave::pointer_moved(),
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL | WM_MBUTTONDOWN | WM_XBUTTONDOWN => tequila_input::note_keyboard_mouse(),
            _ => {}
        }
    }
    if leaving || !tequila::others() && !awards_page::is_open() {
        if matches!(message, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONDBLCLK)
            && !mnk::capturing_rebind()
            && let Some(click) = tequila::click(window, lparam, matches!(message, WM_RBUTTONDOWN | WM_RBUTTONDBLCLK))
        {
            tell(Event::Click(click));
        }
        return;
    }
    match message {
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let at = (i32::from(lparam as u16 as i16), i32::from((lparam >> 16) as u16 as i16));
            let mut inside = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            // SAFETY: a plain question about the window whose message this is.
            if unsafe { GetClientRect(window, &mut inside) } != 0 {
                mouse::clicked((at, (inside.right, inside.bottom)));
            }
        }
        WM_MOUSEWHEEL => mouse::wheel(i32::from((wparam >> 16) as u16 as i16)),
        _ => {}
    }
}

/// The key that went down: of those there are two of, which one.
fn which(wparam: usize, lparam: isize) -> u8 {
    const EXTENDED: isize = 1 << 24;
    const SHIFT: usize = 0x10;
    const CONTROL: usize = 0x11;
    const ALT: usize = 0x12;
    let right = lparam & EXTENDED != 0;
    match wparam {
        // SAFETY: a plain question.
        SHIFT => match unsafe { MapVirtualKeyW((lparam >> 16 & 0xff) as u32, MAPVK_VSC_TO_VK_EX) } {
            0xa1 => 0xa1,
            _ => 0xa0,
        },
        CONTROL => 0xa2 + u8::from(right),
        ALT => 0xa4 + u8::from(right),
        other => other as u8,
    }
}

/// What the menu is asked by the keys that are held, as Darner has them.
fn wanted(keys: &[u8]) -> u32 {
    // (F10 closes it whatever its key is.)
    let of = |&vk: &u8| match vk {
        0x70 | 0x79 => f1::TOGGLE,
        _ if is_menu_key(vk.into()) => f1::TOGGLE,
        0x26 => f1::UP,
        0x28 => f1::DOWN,
        0x25 => f1::LEFT,
        0x27 => f1::RIGHT,
        0x0d => f1::CONFIRM,
        0x1b => f1::BACK,
        0x21 | b'Q' => f1::PREV_PAGE,
        0x22 | 0x09 | b'E' => f1::NEXT_PAGE,
        b' ' => f1::RESET,
        b'F' => f1::RESET_ALL,
        _ => 0,
    };
    keys.iter().map(of).fold(0, |all, one| all | one)
}

/// ... and by a pad.
fn wanted_of_pad(now: &pad::PadState) -> u32 {
    let held = now.buttons;
    let far = |v: f32, less: u32, more: u32| match v {
        ..=-0.5 => less,
        0.5.. => more,
        _ => 0,
    };
    let of = [
        (pad::UP, f1::UP),
        (pad::DOWN, f1::DOWN),
        (pad::LEFT, f1::LEFT),
        (pad::RIGHT, f1::RIGHT),
        (pad::A, f1::CONFIRM),
        (pad::B, f1::BACK),
        (pad::X, f1::RESET),
        (pad::Y, f1::RESET_ALL),
        (pad::LEFT_SHOULDER, f1::PREV_PAGE),
        (pad::RIGHT_SHOULDER, f1::NEXT_PAGE),
    ];
    let buttons = of.iter().filter(|(button, _)| held & button != 0).fold(0, |all, (_, what)| all | what);
    buttons | far(now.left_y, f1::DOWN, f1::UP) | far(now.left_x, f1::LEFT, f1::RIGHT)
}

/// What a wish for the menu means on the achievements' page.
fn there(what: u32) -> Option<Go> {
    let of = [
        (f1::UP, Go::Up),
        (f1::DOWN, Go::Down),
        (f1::LEFT, Go::PageBefore),
        (f1::RIGHT, Go::PageAfter),
        (f1::CONFIRM, Go::Pin),
        (f1::BACK, Go::Back),
        (f1::PREV_PAGE, Go::TabBefore),
        (f1::NEXT_PAGE, Go::TabAfter),
    ];
    of.into_iter().find(|&(bit, _)| what & bit != 0).map(|(_, go)| go)
}

/// What the thread has.
#[derive(Default)]
struct Panels {
    /// The keys that are held, and the pad's buttons as they were.
    keys: Vec<u8>,
    pad: u32,
    /// What the menu was when it was painted last ([`f1::overlay::changed`]).
    menu: u64,
    /// The achievements' page as it was painted last.
    awards: Option<awards::HubView>,
    /// What the pad held there.
    held: u32,
    /// When a direction that is held on a pad counts again on that page.
    again: Option<Instant>,
    /// The figures: how much of them is painted, and when they are painted anew.
    figures: u8,
    load: Option<Load>,
    overlay: overlay::Overlay,
    next: Option<Instant>,
    notices: Notices,
    trophies: trophy::Trophies,
    curtain: curtain::Curtain,
    /// What limits the frames is painted.
    limits: bool,
    /// The frame rate is, while there are no figures.
    rate: Option<overlay::line::Line>,
    tequila: tequila::Tequila,
    card: quick_card::Card,
    /// The question before the game ends, as it was painted last.
    leaving: leave::Shown,
    /// The panels as they were painted last: the menu, the figures, a notice, what limits the frames, the achievements' page or the frame rate.
    painted: [Option<Arc<Pane>>; 6],
    /// Tequila's, over them; and whether the renderer has not got them all yet.
    ours: Vec<Arc<Pane>>,
    stale: bool,
    /// The size of the picture they were painted for.
    picture: [u32; 2],
    failed: bool,
}

impl Panels {
    /// How often the menu looks at pads and the mouse while it is open, and at pads that might open it.
    const OPEN: Duration = Duration::from_millis(10);
    const CLOSED: Duration = Duration::from_millis(50);
    /// How often there are new figures.
    const FIGURES: Duration = overlay::EVERY;

    fn run(mut self, heard: &Receiver<Event>) {
        loop {
            let look = if open() { Self::OPEN } else { Self::CLOSED };
            let next = self.next.into_iter().chain(self.notices.until()).min();
            let wait = next.map_or(look, |next| next.saturating_duration_since(Instant::now()).min(look));
            let wait = self.trophies.soon().map_or(wait, |soon| soon.min(wait));
            let event = heard.recv_timeout(wait);
            let event = match event {
                Ok(event) => Some(event),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            self.turn(event, Instant::now());
            // (Of keys in quick succession each is done, and what comes of them painted once.)
            while let Ok(event) = heard.try_recv() {
                self.turn(Some(event), Instant::now());
            }
            self.stale |= self.trophies.turn(self.picture, open(), Instant::now());
            self.stale |= self.curtain.turn(self.picture);
            self.lay();
        }
    }

    fn turn(&mut self, event: Option<Event>, now: Instant) {
        let packed = PICTURE.load(Relaxed);
        let picture = [(packed >> 32) as u32, packed as u32];
        let another = std::mem::replace(&mut self.picture, picture) != picture;
        let figures = FIGURES.load(Relaxed);
        let asked = matches!(event, Some(Event::Menu));
        let of_page = matches!(event, Some(Event::Page));
        let event_key = match event {
            Some(Event::Key { vk, down: true }) => Some((vk, self.keys.contains(&vk))),
            _ => None,
        };
        match event {
            Some(Event::Key { vk, down }) => {
                self.keys.retain(|&held| held != vk);
                if down {
                    self.keys.push(vk);
                }
            }
            Some(Event::Away) => self.keys.clear(),
            _ => {}
        }
        let others = tequila::others();
        let asks_to_leave = leave::is_open();
        if !others {
            if let Some(Event::Click(click)) = &event
                && !asks_to_leave
            {
                self.tequila.clicked(*click);
            }
            self.tequila.turn(picture, now);
            if let Some(Event::Card(vk)) = event {
                self.card.key(vk);
            }
            self.card.turn(now);
        }
        let limits = others && rows::limits();
        let rate = others && figures == 0 && rows::fps_line();
        let another_kind = figures != self.figures || limits != self.limits || rate != self.rate.is_some();
        let figures_due = (figures > 0 || limits || rate) && (another || another_kind || self.next.is_none_or(|next| now >= next));
        let click = match event {
            Some(Event::Click(click)) => Some(click),
            _ => None,
        };
        if asks_to_leave {
            let pads = tequila_input::pads_now();
            self.pad = pads.buttons;
            let held = wanted_of_pad(&pads);
            self.leaving.ask(event_key.and_then(|(vk, again)| (!again).then_some(vk)), held, click, picture);
        } else if awards_page::is_open() && !OPEN.load(Relaxed) {
            self.ask_awards(event_key, now);
        } else {
            self.ask_menu(asked);
        }
        // (Its pictures come later than the page.)
        let awards = awards_page::shown();
        let awards_changed = awards != self.awards || (awards.is_some() && (another || of_page));
        self.awards = awards;
        let leave_changed = self.leaving.repaint(picture, another);
        self.stale |= leave_changed;
        let menu = if others { f1::overlay::changed() } else { 0 };
        let menu_changed = std::mem::replace(&mut self.menu, menu) != menu || others && another && open();
        // (Without a picture nobody would see it: it waits.)
        let notice_changed = picture[0] != 0 && (self.notices.turn(now) || another);
        if !leave_changed && !menu_changed && !awards_changed && !figures_due && !notice_changed && !another_kind {
            return;
        }
        (self.figures, self.limits) = (figures, limits);
        if rate != self.rate.is_some() {
            (self.rate, self.painted[5]) = (rate.then(Default::default), None);
        }
        if picture[0] == 0 {
            return;
        }
        if menu_changed {
            let began = Instant::now();
            self.painted[0] = f1::overlay::painted((picture[0], picture[1])).map(Arc::new);
            tracing::debug!("panels: the menu is painted in {:.1} ms", began.elapsed().as_secs_f32() * 1000.0);
        }
        if awards_changed {
            self.painted[4] = self.awards.as_ref().and_then(|view| awards::paint(view, picture)).map(Arc::new);
        }
        if notice_changed {
            self.painted[2] = self.notices.page().and_then(|page| self.paint(&page, 1.0, Place::Below));
        }
        if figures == 0 {
            (self.painted[1], self.overlay) = (None, Default::default());
        }
        if !limits {
            self.painted[3] = None;
        }
        if figures == 0 && !limits {
            self.load = None;
        }
        if figures == 0 && !limits && !rate {
            self.next = None;
        } else if figures_due {
            self.next = Some(now + Self::FIGURES);
            let all = figures == 2;
            let mut numbers = Figures::of_frames(&render::frames::last_minute());
            numbers.shown = render::frames::with_generated();
            if figures > 0 || limits {
                self.load.get_or_insert_with(Load::default).fill(&mut numbers, now);
            }
            if let Some(line) = &mut self.rate {
                self.painted[5] = line.pane(numbers.frame, numbers.shown, picture);
            }
            let [place, other] = if settings::panel_corner()[0] { [Place::Right, Place::Left] } else { [Place::Left, Place::Right] };
            if figures > 0 {
                // (The plain panel stands in where Darner's cannot be painted.)
                let own = self.overlay.pane(&numbers, all, picture, now);
                self.painted[1] = own.or_else(|| self.paint(&numbers.page(all), settings::panel_scale(), place));
            }
            if limits {
                self.painted[3] = self.paint(&limits::page(&numbers, &limits::Also::now()), settings::panel_scale(), other);
            }
        }
        self.stale = true;
    }

    /// The renderer gets what there is now, if it is anything else.
    fn lay(&mut self) {
        if !tequila::others()
            && let Some(laid) = self.tequila.painted()
        {
            // (The pixels are the painter's; a pane has its own, for as long as the renderer may want them.)
            self.ours = laid.iter().map(|l| Arc::new(Pane { at: l.at, size: l.image.size, texels: l.image.texels.clone() })).collect();
            self.stale = true;
        }
        if !std::mem::take(&mut self.stale) {
            return;
        }
        let mut panes: Vec<_> = self.painted.iter().rev().flatten().chain(&self.ours).chain(self.leaving.pane()).cloned().collect();
        panes.extend(self.trophies.pane(&panes, self.picture));
        // (Under everything else: a menu that is opened meanwhile is seen.)
        self.curtain.pane().into_iter().for_each(|pane| panes.insert(0, pane));
        let any = !panes.is_empty();
        *lock(&PANES) = panes;
        ANY.store(any, Release);
    }

    /// The menu gets what is held, and does what comes of it.
    fn ask_menu(&mut self, by_pad: bool) {
        let pads = tequila_input::pads_now();
        // (The combination of buttons for it never comes here: `tequila_input` hears it, and keeps it from everyone else.)
        let held = wanted(&self.keys) | wanted_of_pad(&pads) | if by_pad { f1::TOGGLE } else { 0 };
        let new = pads.buttons & !self.pad;
        self.pad = pads.buttons;
        if !tequila::others() {
            return OPEN.store(self.tequila.input(held, &self.keys), Relaxed);
        }
        if !self.keys.is_empty() || new != 0 || by_pad {
            f1::from_pad(self.keys.is_empty());
        }
        OPEN.store(f1::input_with_state(held, pads.buttons, &self.keys), Relaxed);
    }

    /// The keys and pads on the achievements' page. `key`: one that went down, and whether it was down already.
    fn ask_awards(&mut self, key: Option<(u8, bool)>, now: Instant) {
        const AROUND: u32 = f1::UP | f1::DOWN | f1::LEFT | f1::RIGHT;
        if let Some((vk, again)) = key
            && let Some(what) = there(if vk == 0x08 { f1::BACK } else { wanted(&[vk]) })
            && (!again || wanted(&[vk]) & AROUND != 0)
        {
            awards_page::go(what, false);
        }
        let pads = tequila_input::pads_now();
        let held = wanted_of_pad(&pads);
        // (What was held while the page opened was meant for the game.)
        let before = if self.awards.is_none() { held } else { self.held };
        self.held = held;
        self.pad = pads.buttons;
        let mut what = held & !before;
        if what & AROUND != 0 {
            self.again = Some(now + Duration::from_millis(350));
        } else if held & AROUND == 0 {
            self.again = None;
        } else if self.again.is_some_and(|at| now >= at) {
            self.again = Some(now + Duration::from_millis(90));
            what |= held & AROUND;
        }
        if let Some(what) = there(what) {
            awards_page::go(what, true);
        }
    }

    /// A panel for the picture as it is; `scale`: of the usual size of its text.
    fn paint(&mut self, page: &Page, scale: f32, place: Place) -> Option<Arc<Pane>> {
        let [width, height] = self.picture.map(|n| n as f32);
        // Text is a little over a sixtieth of the picture high, and smaller where the panel would not fit.
        let em = (height / 64.0 * scale).min(0.94 * width / page.size[0]).min(0.94 * height / page.size[1]).max(6.0);
        match paint::paint(page, em) {
            Ok((size, texels)) => {
                let free = [0, 1].map(|i| self.picture[i].saturating_sub(size[i]));
                let margin = em.round() as u32;
                let at = match place {
                    Place::Below => [free[0] / 2, free[1].saturating_sub(4 * margin)],
                    Place::Left => free.map(|n| margin.min(n)),
                    Place::Right => [free[0].saturating_sub(margin), margin.min(free[1])],
                };
                Some(Arc::new(Pane { at, size, texels }))
            }
            Err(why) => {
                if !std::mem::replace(&mut self.failed, true) {
                    tracing::warn!("panels: {why}");
                }
                None
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Place {
    /// In the middle, near the lower edge.
    Below,
    Left,
    Right,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_pads_ask_the_menu() {
        let _one = settings::alone();
        assert_eq!((wanted(&[0x70]), wanted(&[0x26, 0x0d]), wanted(b"W")), (f1::TOGGLE, f1::UP | f1::CONFIRM, 0));
        const RIGHT: isize = 1 << 24;
        assert_eq!([which(0x11, 0), which(0x11, RIGHT), which(0x12, RIGHT), which(b'Q'.into(), RIGHT)], [0xa2, 0xa3, 0xa5, b'Q']);
        // (The left and the right one have places of their own on every keyboard.)
        assert_eq!([which(0x10, 0x2a << 16), which(0x10, 0x36 << 16)], [0xa0, 0xa1]);
        // Without the thread nobody would close it again.
        assert!([0x70, 0x79].iter().all(|&key| !message(WM_KEYDOWN, key, 0)) && !open());
        asked(Asked::Menu);
        assert!(!open());
    }

    #[test]
    fn the_overlays_key_is_the_one_chosen_and_f7_can_be_freed() {
        use larp_game::settings::Target;
        const F7: usize = 0x76;
        const F9: usize = 0x78;
        const PAGE_UP: usize = 0x21;
        let _one = settings::alone();
        let key = |vk: Option<f64>| tequila::settings_are(Target::OverlayKey, vk);
        assert!(is_overlay_key(F9) && !is_overlay_key(F7) && is_first_person_key(F7, 0) && !is_first_person_key(F9, 0));
        key(Some(F7 as f64));
        assert!(is_overlay_key(F7) && !is_overlay_key(F9), "F9 is free");
        assert!(for_overlay(F7, true, false) && for_overlay(F7, false, true));
        // The menu turns its pages with these.
        key(Some(PAGE_UP as f64));
        assert!(for_overlay(PAGE_UP, false, false) && !for_overlay(PAGE_UP, true, false));
        // The imported menu has its own F1 to F4.
        key(Some(f64::from(0x70)));
        assert!(for_overlay(0x70, false, false) && !for_overlay(0x70, false, true));
        key(Some(0.0));
        assert!((0..=0xff).all(|vk| !is_overlay_key(vk)), "no key at all");
        key(None);
        assert!(is_overlay_key(F9));
        tequila::settings_are(Target::FirstPersonKey, Some(0.0));
        assert!(!is_first_person_key(F7, 0));
        tequila::settings_are(Target::FirstPersonKey, None);
        assert!(is_first_person_key(F7, 0));
    }

    #[test]
    fn hides_passive_overlay_in_photo_mode_only_when_no_menu_is_open() {
        assert!(should_hide_panes(true, false, true));
        assert!(!should_hide_panes(true, true, true));
        assert!(!should_hide_panes(false, false, true));
        assert!(!should_hide_panes(true, false, false));
    }

    #[test]
    fn the_free_cameras_key_is_its_own_only_where_it_is_on_and_nobody_else_has_it() {
        assert!(for_photo(true, false, false, false) && for_photo(true, false, false, true) && for_photo(true, false, true, false));
        assert!(!for_photo(true, false, true, true), "Shift+End splits VIPT's picture");
        assert!(!for_photo(true, true, false, false) && !for_photo(false, false, false, false));
        // It is off in a test, as in a game where nobody turned it on: End is not taken.
        for message in [WM_KEYDOWN, WM_KEYUP, WM_CHAR, WM_SYSKEYDOWN, WM_KILLFOCUS] {
            assert_eq!(photo_message(message, END.into(), 1 << 24, false), None);
        }
        assert!(closes(WM_SYSKEYDOWN, 0x73, 1 << 29) && !closes(WM_KEYDOWN, 0x73, 0) && !closes(WM_SYSKEYDOWN, 0x79, 0));
    }

    #[test]
    fn the_menus_key_is_the_one_chosen_unless_somebody_has_it() {
        use larp_game::settings::Target;
        const F1: usize = 0x70;
        const F9: usize = 0x78;
        const F10: usize = 0x79;
        const HOME: usize = 0x24;
        let _one = settings::alone();
        let key = |vk: Option<usize>| tequila::settings_are(Target::MenuKey, vk.map(|vk| vk as f64));
        assert!(is_menu_key(F10) && !is_menu_key(F1));
        for vk in [F1, HOME] {
            key(Some(vk));
            assert!(is_menu_key(vk) && !is_menu_key(F10));
            assert!(opens_menu(WM_KEYDOWN, vk) && !opens_menu(WM_SYSKEYDOWN, vk), "Alt+F4 stays Windows'");
            assert_eq!(wanted(&[vk as u8]), f1::TOGGLE);
        }
        // F10 always closes it, and opens it while something else has the key.
        assert_eq!(wanted(&[0x79]), f1::TOGGLE);
        key(Some(F9));
        assert!(is_menu_key(F10) && !is_menu_key(F9) && opens_menu(WM_SYSKEYDOWN, F10), "the overlay's");
        tequila::settings_are(Target::OverlayKey, Some(f64::from(0x75)));
        assert!(is_menu_key(F9) && !is_menu_key(F10));
        tequila::settings_are(Target::OverlayKey, None);
        key(Some(0x76));
        assert!(is_menu_key(F10), "the camera's");
        key(Some(usize::from(b'W')));
        assert_eq!(menu_key(), if mnk::control_on(b'W') { 0x79 } else { b'W' });
        key(Some(0));
        assert!(is_menu_key(F10) && !is_menu_key(0), "never none");
        key(None);
        assert!(is_menu_key(F10));
    }

    #[test]
    fn a_pad_goes_through_the_menu() {
        let of = |buttons, left_x, left_y| wanted_of_pad(&pad::PadState { buttons, left_x, left_y, ..Default::default() });
        assert_eq!([of(pad::A, 0.0, 0.9), of(0, -0.7, 0.3)], [f1::CONFIRM | f1::UP, f1::LEFT]);
    }
}
