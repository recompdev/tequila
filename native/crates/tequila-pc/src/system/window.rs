//! The game's window (docs/PC_SYSTEM.md, "The window"): an ordinary one, or one that covers the screen it is on.
//!
//! The engine makes one window as it starts and asks Windows for its messages once a frame, on the same thread; its own procedure only hands them
//! on to Windows. So the window is made here, in the way the player wants it, and what comes for it is looked at here first: a wish to close it
//! ends the game, Alt+Enter changes its way, keys and the mouse are the input side's, and the rest is Windows'.
use std::ffi::c_void;
use std::sync::atomic::Ordering::{Acquire, Release};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64};
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MONITORINFOEXW, MonitorFromRect, MonitorFromWindow,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_VSC_EX, MapVirtualKeyW, VK_F10};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::bars;
use super::imports::Ours;
use super::tasks::lock;

/// What the input side does with a message; an answer: it was for it, and nobody else sees it.
pub type Messages = fn(window: *mut c_void, message: u32, wparam: usize, lparam: isize) -> Option<isize>;
static MESSAGES: OnceLock<Messages> = OnceLock::new();

/// The game's window, once there is one.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// It is to cover the screen when it comes.
static BEGINS_WHOLE: AtomicBool = AtomicBool::new(true);
/// It covers its screen; which that is, and where that lay when the window was put over it.
static WHOLE: AtomicBool = AtomicBool::new(false);
static SCREEN: Mutex<(isize, [i32; 4])> = Mutex::new((0, [0; 4]));
/// The same screen's dimensions, read together on the present thread.
static SCREEN_SIZE: AtomicU64 = AtomicU64::new(0);
/// It has black beside it, and it stands above the taskbar while the game is in front ([`bars`]).
static BARS: AtomicBool = AtomicBool::new(false);
static ABOVE_ALL: AtomicBool = AtomicBool::new(false);
/// The size of the pictures it shows: width, height.
static PICTURE: AtomicU64 = AtomicU64::new(0);
/// Where it was as an ordinary window.
static BEFORE: Mutex<Option<RECT>> = Mutex::new(None);

const ORDINARY: u32 = WS_OVERLAPPEDWINDOW;
const BARE: u32 = WS_POPUP;

pub(super) fn imports() -> Vec<Ours> {
    const WINDOWS: &str = "ext-ms-win-rtcore-ntuser-window-ansi-l1-1-0.dll";
    vec![
        (WINDOWS, "CreateWindowExA", create as *const () as usize),
        (WINDOWS, "DefWindowProcA", procedure as *const () as usize),
        ("ext-ms-win-rtcore-ntuser-window-l1-1-0.dll", "ShowWindow", show as *const () as usize),
    ]
}

/// Who gets the messages for keys and the mouse. Before the game runs.
pub(super) fn tell(messages: Messages) {
    let _ = MESSAGES.set(messages);
}

/// What the engine calls once a frame to say that its first thread goes on. When nobody has for half a minute, another thread of its own ends the game.
static GOES_ON: OnceLock<extern "C" fn()> = OnceLock::new();

/// # Safety
/// `base` is where the build all of this is for is mapped.
pub(super) unsafe fn watched(base: usize) {
    const SAYS_SO: usize = 0x221_59F0;
    // SAFETY: a function of the engine's without arguments, by contract.
    let _ = GOES_ON.set(unsafe { std::mem::transmute::<usize, extern "C" fn()>(base + SAYS_SO) });
}

fn ours() -> Option<HWND> {
    let window = WINDOW.load(Acquire);
    (window != 0).then_some(window as HWND)
}

// ---- Where it stands ---------------------------------------------------------------------------------------------------------------------

/// Whether it is to cover the screen or to be an ordinary one: when it comes, or from now on. (The player's setting.)
pub(crate) fn covers(whole: bool) {
    BEGINS_WHOLE.store(whole, Release);
    if let Some(window) = ours() {
        // (Its own thread changes it.)
        // SAFETY: a message for the game's window, without anything that would have to live until it comes.
        unsafe { PostMessageA(window, COVERS, 0, 0) };
    }
}

/// A message of ours: it is to be as [`covers`] says.
const COVERS: u32 = WM_APP + 0x850;
/// Another: its pictures have another size now.
const FITS: u32 = WM_APP + 0x851;

/// Presses a key and lets it go, the way Windows tells the window of it. (For scenes.)
pub(crate) fn press(vk: u8) {
    const GONE_UP: isize = 0b11 << 30;
    let Some(window) = ours() else { return };
    // SAFETY: a plain question, and messages for the game's window.
    unsafe {
        let scan = MapVirtualKeyW(vk.into(), MAPVK_VK_TO_VSC_EX);
        // (Asked for a key the number pad has as well, it answers with the number pad's.)
        let extended = scan >> 8 != 0 || matches!(vk, 0x21..=0x28 | 0x2d | 0x2e);
        let key = 1 | (scan as isize & 0xff) << 16 | isize::from(extended) << 24;
        // (F10 is one of the system's keys, as those are that go down with Alt.)
        let (down, up) = if vk == VK_F10 as u8 { (WM_SYSKEYDOWN, WM_SYSKEYUP) } else { (WM_KEYDOWN, WM_KEYUP) };
        PostMessageA(window, down, vk.into(), key);
        PostMessageA(window, up, vk.into(), key | GONE_UP);
    }
}

fn size(r: &RECT) -> [i32; 2] {
    [r.right - r.left, r.bottom - r.top]
}

/// `[width, height]` made smaller to lie in `room`, its shape kept.
fn within(size: [i32; 2], room: [i32; 2]) -> [i32; 2] {
    let [w, h] = size.map(|n| i64::from(n.max(1)));
    let [across, down] = room.map(|n| i64::from(n.max(1)));
    if w <= across && h <= down {
        return size;
    }
    let made = if w * down > h * across { [across, h * across / w] } else { [w * down / h, down] };
    made.map(|n| n.max(1) as i32)
}

/// Where an ordinary window stands whose inside is as large as the pictures, or as large as `work` (what the taskbar leaves of the screen) has
/// room for: in the middle. `frame`: what its edges and its title take.
fn place(picture: [i32; 2], work: &RECT, frame: [i32; 2]) -> RECT {
    let room = size(work);
    let inside = within(picture, [room[0] - frame[0], room[1] - frame[1]]);
    let [w, h] = [inside[0] + frame[0], inside[1] + frame[1]];
    let (left, top) = (work.left + (room[0] - w) / 2, work.top + (room[1] - h) / 2);
    RECT { left, top, right: left + w, bottom: top + h }
}

/// A screen: all of it, and what the taskbar leaves of it.
fn screen(of: HWND, otherwise: u32) -> (HMONITOR, RECT, RECT) {
    // SAFETY: plain questions; the answer goes into a structure that says its size.
    unsafe {
        let monitor = MonitorFromWindow(of, otherwise);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut info);
        (monitor, info.rcMonitor, info.rcWork)
    }
}

/// A screen there is, as they are counted off.
#[derive(Clone, Copy)]
struct Listed {
    monitor: HMONITOR,
    rc_monitor: RECT,
    rc_work: RECT,
    primary: bool,
}

/// The number of the screen asked for, counted from 1. Anything else (`default`, nothing, 0, a word) asks for none.
fn screen_number(value: &str) -> Option<usize> {
    value.trim().parse().ok().filter(|&number| number > 0)
}

/// The order the numbers go in, which is the launcher's: the primary screen first, then from the left, then from the top.
fn count_off(screens: &mut [Listed]) {
    screens.sort_by_key(|s| (!s.primary, s.rc_monitor.left, s.rc_monitor.top));
}

/// The screen with that number, if there is one.
fn numbered(screens: &[Listed], number: usize) -> Option<&Listed> {
    screens.get(number.checked_sub(1)?)
}

/// (One screen of those there are, into the list `into` points to.)
unsafe extern "system" fn list_one(monitor: HMONITOR, _: HDC, _: *mut RECT, into: LPARAM) -> i32 {
    // SAFETY: `into` is the list of the one who asks, who waits; the answer goes into a structure that says its size.
    unsafe {
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) != 0 {
            let primary = info.dwFlags & MONITORINFOF_PRIMARY != 0;
            (*(into as *mut Vec<Listed>)).push(Listed { monitor, rc_monitor: info.rcMonitor, rc_work: info.rcWork, primary });
        }
    }
    1
}

fn screens() -> Vec<Listed> {
    let mut screens: Vec<Listed> = Vec::new();
    // SAFETY: the list outlives the call, and only it writes there meanwhile.
    unsafe { EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(list_one), (&raw mut screens) as LPARAM) };
    count_off(&mut screens);
    screens
}

/// The screen the window comes on: the one `LARP_DISPLAY` numbers, or else the primary one.
fn first_screen() -> (HMONITOR, RECT, RECT) {
    if let Some(number) = std::env::var("LARP_DISPLAY").ok().and_then(|value| screen_number(&value)) {
        let screens = screens();
        if let Some(s) = numbered(&screens, number) {
            tracing::info!("window: on screen {number} of {}", screens.len());
            return (s.monitor, s.rc_monitor, s.rc_work);
        }
        tracing::warn!("window: screen {number} was asked for and there are {}: the primary one instead", screens.len());
    }
    screen(std::ptr::null_mut(), MONITOR_DEFAULTTOPRIMARY)
}

/// Windows' short name for the screen `LARP_DISPLAY` numbers (`\\.\DISPLAY2`); none: the window comes on the main one.
pub(crate) fn first_screens_name() -> Option<String> {
    name_of(std::env::var("LARP_DISPLAY").ok().as_deref())
}

fn name_of(number: Option<&str>) -> Option<String> {
    let monitor = numbered(&screens(), screen_number(number?)?)?.monitor;
    // SAFETY: a plain question; the answer goes into a structure that says its size.
    unsafe {
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let said = GetMonitorInfoW(monitor, (&raw mut info).cast()) != 0;
        said.then(|| String::from_utf16_lossy(&info.szDevice).trim_end_matches('\0').to_owned())
    }
}

fn picture() -> [i32; 2] {
    let packed = PICTURE.load(Acquire);
    [(packed >> 32) as i32, packed as u32 as i32]
}

fn ordinary_place(of: HWND) -> RECT {
    ordinary_on(&screen(of, MONITOR_DEFAULTTOPRIMARY).2)
}

/// [`ordinary_place`] in what the taskbar leaves of a screen.
fn ordinary_on(work: &RECT) -> RECT {
    let mut frame = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: a plain question.
    unsafe { AdjustWindowRectEx(&mut frame, ORDINARY, 0, 0) };
    place(picture(), work, size(&frame))
}

fn move_to(window: HWND, r: &RECT, more: SET_WINDOW_POS_FLAGS) {
    let [w, h] = size(r);
    // SAFETY: the game's window, on its thread or asked of it.
    unsafe { SetWindowPos(window, std::ptr::null_mut(), r.left, r.top, w, h, SWP_NOZORDER | SWP_NOOWNERZORDER | more) };
}

/// The screen it is on, and where that lies.
fn its_screen(window: HWND) -> (isize, [i32; 4]) {
    let (monitor, r, _) = screen(window, MONITOR_DEFAULTTONEAREST);
    (monitor as isize, [r.left, r.top, r.right, r.bottom])
}

fn screen_size([left, top, right, bottom]: [i32; 4]) -> u64 {
    ((right - left).max(0) as u64) << 32 | (bottom - top).max(0) as u64
}

fn remember_screen(on: (isize, [i32; 4])) {
    *lock(&SCREEN) = on;
    SCREEN_SIZE.store(screen_size(on.1), Release);
}

/// Lets it cover the screen it is on, or as much of that as its pictures' shape has room for.
fn cover(window: HWND, more: SET_WINDOW_POS_FLAGS) {
    let on = its_screen(window);
    let lies = bars::lies(on.1, picture());
    // (Before it moves: that brings messages which ask for it.)
    remember_screen(on);
    BARS.store(lies.bars, Release);
    let was_above = ABOVE_ALL.swap(lies.above_all, Release);
    let [left, top, right, bottom] = lies.at;
    move_to(window, &RECT { left, top, right, bottom }, more);
    // SAFETY: a plain question.
    let in_front = unsafe { GetForegroundWindow() } == window;
    if in_front && (lies.above_all || was_above) {
        bars::above_all(window, lies.above_all);
    }
    if lies.bars {
        bars::show(window, on.1);
        tracing::info!("window: {}x{} in the middle of a screen of another shape, with black beside it", right - left, bottom - top);
    } else {
        bars::hide();
    }
}

/// (Nothing can be done about where it stands then: Windows brings it back as it was.)
fn is_small(window: HWND) -> bool {
    // SAFETY: a plain question.
    unsafe { IsIconic(window) != 0 }
}

/// Whether some of a place is on a screen there is.
fn on_a_screen(r: &RECT) -> bool {
    // SAFETY: a plain question.
    unsafe { !MonitorFromRect(r, MONITOR_DEFAULTTONULL).is_null() }
}

/// From the one way to the other. On the window's thread.
fn change(window: HWND, whole: bool) {
    let style = |style: u32| {
        // SAFETY: the game's window, on its own thread.
        unsafe { SetWindowLongPtrA(window, GWL_STYLE, (style | WS_VISIBLE) as isize) };
    };
    WHOLE.store(whole, Release);
    if whole {
        let mut now = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        // SAFETY: as above.
        let known = unsafe { IsZoomed(window) == 0 && IsIconic(window) == 0 && GetWindowRect(window, &mut now) != 0 };
        *lock(&BEFORE) = known.then_some(now);
        style(BARE);
        cover(window, SWP_FRAMECHANGED);
    } else {
        // (The screen it was on may have gone since.)
        let before = lock(&BEFORE).take().filter(on_a_screen);
        BARS.store(false, Release);
        bars::hide();
        if ABOVE_ALL.swap(false, Release) {
            bars::above_all(window, false);
        }
        style(ORDINARY);
        move_to(window, &before.unwrap_or_else(|| ordinary_place(window)), SWP_FRAMECHANGED);
    }
    tracing::info!("window: {}", if whole { "it covers its screen" } else { "an ordinary one" });
}

// ---- What the engine calls ---------------------------------------------------------------------------------------------------------------

/// The engine asks for a window as large as its pictures.
extern "system" fn create(
    more: u32,
    class: *const u8,
    name: *const u8,
    _style: u32,
    _x: i32,
    _y: i32,
    width: i32,
    height: i32,
    _parent: HWND,
    _menu: HMENU,
    instance: *mut c_void,
    _own: *const c_void,
) -> HWND {
    // (What of ours has to go in front of a title watcher goes in now.)
    // (First the mods that stood aside for it, then the pause menu's in front of all.)
    crate::mods::title_watch::lookup::rejoin();
    crate::achievements::pause::window_coming();
    shows(crate::render::meant_for([width as u32, height as u32]));
    let whole = BEGINS_WHOLE.load(Acquire);
    let (_, all, work) = first_screen();
    let at = if whole { all } else { ordinary_on(&work) };
    let [w, h] = size(&at);
    let style = if whole { BARE } else { ORDINARY };
    let none = std::ptr::null_mut();
    // SAFETY: the engine's class and name; a window of the thread that asks for it.
    let window = unsafe { CreateWindowExA(more, class, name, style, at.left, at.top, w, h, none, none, instance, std::ptr::null()) };
    if !window.is_null() {
        WHOLE.store(whole, Release);
        remember_screen(its_screen(window));
        WINDOW.store(window as isize, Release);
        super::comfort::dress(window);
        super::iconed(window);
        if whole && bars::lies(lock(&SCREEN).1, picture()).above_all {
            cover(window, SWP_NOACTIVATE);
        }
        tracing::info!("window: {w}x{h} at {},{} for pictures of {width}x{height}; {}", at.left, at.top, if whole { "it covers its screen" } else { "an ordinary one" });
    }
    window
}

/// (It is shown, and comes to the front, however the engine wishes to show it.)
extern "system" fn show(window: HWND, _how: i32) -> i32 {
    // SAFETY: the engine's window.
    unsafe {
        let was = ShowWindow(window, SW_SHOW);
        SetForegroundWindow(window);
        crate::panels::waiting::over();
        was
    }
}

/// All messages for windows of the engine's.
extern "system" fn procedure(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let answer = if ours() == Some(window) { looked_at(window, message, wparam, lparam) } else { None };
    // SAFETY: as Windows gave them.
    answer.unwrap_or_else(|| unsafe { DefWindowProcA(window, message, wparam, lparam) })
}

/// What a message asks for that Windows would not do, or not so.
#[derive(Debug, PartialEq)]
enum Wish {
    End,
    /// Alt+Enter, and what else comes of that key while it is down.
    Change,
    /// It would do harm: Alt or F10 alone, or a click on the title's right or left end, opens a menu and holds the thread until something closes it. The
    /// engine takes a thread that is held for half a minute for a dead one ([`GOES_ON`]).
    Nothing,
}

/// In what comes with a key: it was down already.
const STILL_DOWN: isize = 1 << 30;
/// The name of a timer.
const HELD: usize = 0x850;

fn wish(message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<Wish> {
    const ALT: isize = 1 << 29;
    const ENTER: usize = 13;
    const SC_SCREENSAVE: u32 = 0xF140;
    /// (Windows' own name for what a click on the taskbar asks for.)
    const WM_POPUPSYSTEMMENU: u32 = 0x0313;
    match message {
        WM_CLOSE | WM_DESTROY => Some(Wish::End),
        WM_SYSCOMMAND => match (wparam & 0xFFF0) as u32 {
            SC_CLOSE => Some(Wish::End),
            SC_KEYMENU | SC_MOUSEMENU | SC_SCREENSAVE | SC_MONITORPOWER => Some(Wish::Nothing),
            _ => None,
        },
        // (Two clicks on the icon close a window; one opens that menu.)
        WM_NCLBUTTONDOWN if wparam as u32 == HTSYSMENU => Some(Wish::Nothing),
        WM_NCRBUTTONDOWN | WM_NCRBUTTONUP | WM_POPUPSYSTEMMENU => Some(Wish::Nothing),
        WM_SYSKEYDOWN if wparam == ENTER && lparam & (ALT | STILL_DOWN) == ALT => Some(Wish::Change),
        WM_SYSKEYDOWN | WM_SYSCHAR if wparam == ENTER && lparam & ALT != 0 => Some(Wish::Nothing),
        _ => None,
    }
}

fn looked_at(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match wish(message, wparam, lparam) {
        Some(Wish::End) => {
            super::ending::end("the window was closed");
            return Some(0);
        }
        Some(Wish::Change) => {
            let whole = !WHOLE.load(Acquire);
            change(window, whole);
            // (`LARP_ALT_ENTER_KEEP=0`: it counts until the game ends, and the menus do not hear of it.)
            if super::reads::enabled("LARP_ALT_ENTER_KEEP") {
                crate::panels::f1::alt_enter_switched(whole);
            }
            return Some(0);
        }
        Some(Wish::Nothing) => return Some(0),
        None => {}
    }
    if message == COVERS {
        let whole = BEGINS_WHOLE.load(Acquire);
        if whole != WHOLE.load(Acquire) {
            change(window, whole);
        }
        return Some(0);
    }
    if message == FITS {
        if WHOLE.load(Acquire) && !is_small(window) {
            cover(window, SWP_NOACTIVATE);
        }
        return Some(0);
    }
    crate::panels::pointer(window, message, wparam, lparam);
    if crate::panels::message(message, wparam, lparam) {
        return Some(0);
    }
    if message == WM_KEYDOWN && lparam & STILL_DOWN == 0 && crate::panels::is_first_person_key(wparam, lparam) {
        crate::settings::change_first_person();
    }
    if let Some(answer) = MESSAGES.get().and_then(|messages| messages(window, message, wparam, lparam)) {
        return Some(answer);
    }
    let whole = WHOLE.load(Acquire);
    match message {
        // (All of it is painted anew with every frame.)
        WM_ERASEBKGND => return Some(1),
        WM_ENDSESSION if wparam != 0 => crate::settings::trial_clean_exit(),
        // (Windows' own colours may be others now.)
        WM_SETTINGCHANGE => super::comfort::dress(window),
        WM_ACTIVATE if ABOVE_ALL.load(Acquire) => {
            let (active, small) = (wparam as u32 & 0xFFFF != WA_INACTIVE, wparam as u32 >> 16 != 0 || is_small(window));
            bars::above_all(window, active);
            if small {
                bars::hide();
            } else if active && BARS.load(Acquire) {
                bars::back(window);
            }
        }
        // (No black screen stays behind when it is made small.)
        WM_SIZE if wparam as u32 == SIZE_MINIMIZED => bars::hide(),
        WM_SIZE if whole && BARS.load(Acquire) => bars::back(window),
        WM_DISPLAYCHANGE | WM_DPICHANGED if whole && !is_small(window) => cover(window, SWP_NOACTIVATE),
        // SAFETY: Windows sends the place it proposes along.
        WM_DPICHANGED if !whole && lparam != 0 => move_to(window, unsafe { &*(lparam as *const RECT) }, SWP_NOACTIVATE),
        // Somebody moved it to another screen; or it comes back, and its screen is as large as that no longer.
        WM_WINDOWPOSCHANGED if whole && !is_small(window) => {
            let before = *lock(&SCREEN);
            if its_screen(window) != before {
                cover(window, SWP_NOACTIVATE);
            }
        }
        // An ordinary window can move between screens without ever calling `cover`.
        WM_WINDOWPOSCHANGED | WM_DISPLAYCHANGE if !whole => remember_screen(its_screen(window)),
        // Windows holds this thread for as long as somebody moves an ordinary window or pulls at its edge. Meanwhile it says that it goes on.
        // SAFETY: plain calls for the game's window, on its own thread.
        WM_ENTERSIZEMOVE => _ = unsafe { SetTimer(window, HELD, 1000, None) },
        // SAFETY: as above.
        WM_EXITSIZEMOVE => _ = unsafe { KillTimer(window, HELD) },
        WM_TIMER if wparam == HELD => {
            GOES_ON.get().inspect(|says| says());
            return Some(0);
        }
        _ => {}
    }
    None
}

// ---- What the renderer asks --------------------------------------------------------------------------------------------------------------

/// Where the screen lies that the window will come on, for who asks before there is one.
pub(crate) fn coming_on() -> RECT {
    first_screen().1
}

/// The game's window, if there is one yet.
pub(crate) fn handle() -> Option<usize> {
    ours().map(|window| window as usize)
}

pub(crate) fn lives(window: usize) -> bool {
    // SAFETY: Windows takes any number for a window.
    unsafe { IsWindow(window as HWND) != 0 }
}

/// How large it is inside its frame, while it is on the screen.
pub(crate) fn inside() -> Option<[u32; 2]> {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: a plain question about the engine's window.
    let known = unsafe { GetClientRect(ours()?, &mut r) } != 0;
    Some(size(&r).map(|n| n.max(0) as u32)).filter(|size| known && !size.contains(&0))
}

/// It shows pictures of this size from here on.
pub(crate) fn shows([width, height]: [u32; 2]) {
    let now = u64::from(width) << 32 | u64::from(height);
    if PICTURE.swap(now, Release) != now
        && let Some(window) = ours()
    {
        // SAFETY: a message for the game's window, whose own thread moves it.
        unsafe { PostMessageA(window, FITS, 0, 0) };
    }
}

/// Whether pictures of this size are larger than its screen. (Windows then has to make them smaller itself.)
pub(crate) fn larger_than_screen(picture: [u32; 2]) -> bool {
    static CACHE: OnceLock<bool> = OnceLock::new();
    let Some(window) = ours() else { return false };
    let packed = if *CACHE.get_or_init(|| super::reads::enabled("LARP_PC_WINDOW_OPT")) {
        SCREEN_SIZE.load(Acquire)
    } else {
        screen_size(its_screen(window).1)
    };
    larger(picture, packed)
}

fn larger([width, height]: [u32; 2], packed: u64) -> bool {
    let (w, h) = ((packed >> 32) as u32, packed as u32);
    w > 0 && h > 0 && (width > w || height > h)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn compares_both_dimensions_of_a_screen_at_any_origin() {
        let packed = screen_size([-1920, -200, 0, 880]);
        assert!(!larger([1920, 1080], packed));
        assert!(larger([1921, 720], packed));
        assert!(larger([1280, 1081], packed));
        assert!(!larger([1920, 1080], screen_size([0; 4])));
    }

    #[test]
    fn an_ordinary_window_has_room_for_the_picture_or_for_as_much_as_there_is() {
        assert_eq!(within([1280, 720], [2560, 1440]), [1280, 720]);
        assert_eq!(within([3840, 2160], [2560, 1400]), [2488, 1400]);
        assert_eq!(within([3840, 2160], [1000, 1400]), [1000, 562]);
        assert_eq!(within([0, 0], [100, 100]), [0, 0]);
        let at = |r: RECT| [r.left, r.top, r.right, r.bottom];
        // In the middle of what the taskbar leaves; the frame comes on top of the picture.
        assert_eq!(at(place([1280, 720], &rect(0, 0, 2560, 1400), [16, 40])), [632, 320, 1928, 1080]);
        // As large as the screen: smaller, with its shape kept.
        assert_eq!(at(place([2560, 1440], &rect(100, 0, 2660, 1400), [16, 40])), [163, 0, 2596, 1400]);
    }

    #[test]
    fn a_place_no_screen_shows_is_none_to_go_back_to() {
        let all = screen(std::ptr::null_mut(), MONITOR_DEFAULTTOPRIMARY).1;
        assert!(on_a_screen(&rect(all.left + 10, all.top + 10, all.left + 700, all.top + 500)));
        assert!(!on_a_screen(&rect(-30_000, -30_000, -29_000, -29_500)));
    }

    /// (Only questions.)
    #[test]
    fn the_screen_with_a_number_is_named_as_windows_names_it() {
        let names: Vec<_> = (1..=screens().len()).map(|number| name_of(Some(&number.to_string()))).collect();
        assert!(names.iter().all(|name| name.as_ref().is_some_and(|name| name.starts_with(r"\\.\DISPLAY"))), "{names:?}");
        // Without a number, or with one there is no screen for, it is the main one: none is named.
        assert_eq!([None, Some("default"), Some("0"), Some("99")].map(name_of), [const { None }; 4]);
    }

    #[test]
    fn a_screen_is_asked_for_by_its_number() {
        assert_eq!(screen_number("1"), Some(1));
        assert_eq!(screen_number(" 2 "), Some(2));
        for none in ["default", "", "0", "-1", "1.5", "two"] {
            assert_eq!(screen_number(none), None, "{none:?}");
        }
    }

    #[test]
    fn screens_count_from_the_primary_one_then_from_the_left_and_the_top() {
        let listed = |id: usize, left, top, primary| {
            let at = rect(left, top, left + 1920, top + 1080);
            Listed { monitor: id as HMONITOR, rc_monitor: at, rc_work: at, primary }
        };
        let mut screens = [listed(1, 1920, 0, false), listed(2, -1920, 1080, false), listed(3, 0, 0, true), listed(4, -1920, 0, false)];
        count_off(&mut screens);
        assert_eq!(screens.map(|s| s.monitor as usize), [3, 4, 2, 1]);
        assert_eq!(numbered(&screens, 1).map(|s| s.monitor as usize), Some(3));
        assert_eq!(numbered(&screens, 4).map(|s| s.monitor as usize), Some(1));
        // Not there (any more), or no number at all: none, and the primary one is taken.
        assert!(numbered(&screens, 5).is_none());
        assert!(numbered(&screens, 0).is_none());
        assert!(numbered(&[], 1).is_none());
    }

    #[test]
    fn messages_are_told_apart() {
        const ALT: isize = 1 << 29;
        let of = |message, wparam: u32, lparam| wish(message, wparam as usize, lparam);
        assert_eq!(of(WM_CLOSE, 0, 0), Some(Wish::End));
        // (Windows uses the lowest four bits itself.)
        assert_eq!(of(WM_SYSCOMMAND, SC_CLOSE | 3, 0), Some(Wish::End));
        assert_eq!(of(WM_SYSCOMMAND, SC_KEYMENU, 0), Some(Wish::Nothing));
        assert_eq!(of(WM_SYSCOMMAND, SC_MINIMIZE, 0), None);
        // What holds the thread until a key or a click ends it.
        assert_eq!(of(WM_SYSCOMMAND, SC_MOUSEMENU | 3, 0), Some(Wish::Nothing));
        assert_eq!((of(WM_NCRBUTTONUP, HTCAPTION, 0), of(WM_NCLBUTTONDOWN, HTSYSMENU, 0)), (Some(Wish::Nothing), Some(Wish::Nothing)));
        assert_eq!((of(WM_NCLBUTTONDOWN, HTCAPTION, 0), of(WM_NCLBUTTONDOWN, HTCLOSE, 0)), (None, None));
        assert_eq!(of(WM_SYSKEYDOWN, 13, ALT), Some(Wish::Change));
        assert_eq!(of(WM_SYSKEYDOWN, 13, ALT | 1 << 30), Some(Wish::Nothing));
        assert_eq!(of(WM_SYSCHAR, 13, ALT), Some(Wish::Nothing));
        assert_eq!(of(WM_SYSKEYDOWN, 13, 0), None);
        assert_eq!(of(WM_KEYDOWN, 13, ALT), None);
    }
}
