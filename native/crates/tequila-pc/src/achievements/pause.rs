//! Entries of ours in the game's pause menu. (Darner's `achievements/pause.rs`, GPL-3.0-or-later.)
//!
//! "Exit Game" is the last row of the sidebar and asks the game's own "QUIT GAME?" ([`native_exit`]); it is there unless `LARP_EXIT_GAME=0`.
//! Before the Settings row, only with `LARP_PAUSE_ENTRIES=1`: "Achievements" opens their page ([`super::page`]), "Darner menu" the settings'.
//! Without achievements only the second.
//!
//! Mods hold some of the same places. Ours go in after theirs and in front of them: what was in a place is called first, so their rows are there
//! when ours is added behind them.
//!
//! Each entry is a copy that the engine's own code makes of the Settings row, with its own memory in place of what it shares with that row and its
//! text key changed to one of ours; the engine's text lookup, looked at on its way in, answers our two keys. Two callbacks of the page (pointers in
//! its table) show us its sidebar on the engine's own thread for it. When one of ours is chosen, [`first_look`] keeps the press that confirms it from
//! the game, which would open its Settings.
//!
//! Every function, pointer and table used is compared with the program's before anything is changed ([`layout_ok`]), and whatever is not as
//! expected while copying leaves the menu alone for the rest of the run. Pointers out of the game's memory go through `ReadProcessMemory`: a
//! bad one only fails.

use std::collections::HashSet;

use std::ffi::{CString, c_char, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use tequila_input::Look;

use windows_sys::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualProtect, VirtualQuery};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

mod native_exit;
mod quit_text;
mod trophy;

const O: Ordering = Ordering::SeqCst;

/// The image size of 1.0.2.1.
const SIZE: usize = 0xB06_D000;
/// The pause landing page's id (at +0x188 of the page object).
const LANDING: u32 = 0xEC21_20BE;
/// The landing page's enter and exit callbacks: their pointer slots, the
/// functions there, and those functions' first bytes.
const SLOTS: [usize; 2] = [0x062F_6DA8, 0x062F_6DB0];
const TARGETS: [usize; 2] = [0x057E_5680, 0x057E_5970];
const TARGET_CODE: [&str; 2] = [
    "41 56 56 57 53 48 83 EC 38 48 89 CF 8B 89 48 01",
    "56 57 48 83 EC 38 48 8B 01 48 8D 7C 24 28 48 89",
];
/// The text lookup `(context, key, flag) -> UTF-8 text`, and the whole
/// instructions the detour moves (`push rsi; push rdi; push rbx; sub rsp, 40h`).
const TEXT: usize = 0x0375_D280;
const TEXT_CODE: &str = "56 57 53 48 83 EC 40 45 31 C9 31 F6";
const TEXT_DISPLACED: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40];
/// Read-only helpers: a page key from an id, the live view of a key, a
/// widget's container, and a focus path's key.
const RESOLVE: usize = 0x0001_9DA0;
const VIEW: usize = 0x0169_DA90;
const CONTAINER: usize = 0x0059_3240;
const PATH_KEY: usize = 0x01A3_F210;
const LOOKUPS: [(usize, &str); 4] = [
    (RESOLVE, "89 0A C3 CC CC CC CC CC CC CC CC CC CC CC CC CC"),
    (VIEW, "56 48 83 EC 30 48 8D 54 24 2C 48 8D 74 24 28 89"),
    (CONTAINER, "56 57 48 83 EC 28 48 8D 7C 24 24 48 89 CE 48 89"),
    (PATH_KEY, "56 57 48 83 EC 28 49 C7 00 00 00 00 00 48 85 D2"),
];
/// Widget code that changes the menu: clone, init, id assignment, child
/// insertion, text refresh and focus flag.
const CLONE: usize = 0x019D_49E0;
const INIT: usize = 0x0195_C2C0;
const ASSIGN_ID: usize = 0x0066_BD60;
const INSERT: usize = 0x0199_8580;
const REFRESH: usize = 0x00B8_51E0;
const SET_FOCUS: usize = 0x0230_B020;
const MUTATION: [(usize, &str); 6] = [
    (CLONE, "56 57 48 83 EC 28 49 8B 00 4C 89 C6 4C 89 4C 24"),
    (INIT, "56 48 83 EC 50 48 8D 54 24 30 48 8D 44 24 2F 4C"),
    (ASSIGN_ID, "41 57 41 56 56 57 55 53 48 83 EC 28 8B A9 34 01"),
    (INSERT, "41 57 41 56 56 57 55 53 48 83 EC 48 44 89 C3 44"),
    (REFRESH, "56 48 83 EC 20 48 89 CE E8 43 00 00 00 48 89 F1"),
    (SET_FOCUS, "56 57 55 53 48 83 EC 28 40 8A 69 40 89 D3 40 38"),
];
/// A button's clone descriptor (the third entry of the button's table).
const DESCRIPTOR: usize = 0x0067_EE90;
/// The global the clone function takes its registry from.
const CLONE_REGISTRY: usize = 0x0697_35F0;
/// Widget and behaviour tables (class identities).
const LIST: usize = 0x0631_AD00;
const BUTTON: usize = 0x0631_0470;
const TEXT_WIDGET: usize = 0x061A_2C90;
const GROUP: usize = 0x061B_9F10;
const FOCUSABLE: usize = 0x061B_9AE0;
const ICON: usize = 0x0619_DBA0;
/// The sidebar list's id, the Settings row's text key and path id.
const PANEL_ID: u32 = 0x2482_E34C;
const SETTINGS_LABEL: u32 = 0x2226_FB22;
const SETTINGS_ID: u32 = 0xFAD7_56AB;
/// The focus path of a sidebar row, up to the sidebar.
const PATH_PREFIX: [u32; 10] = [
    0x770F_1A11, 0x2CAE_0838, 0x0EFA_3D24, 0x8C61_D597, 0xBB74_F894, 0xDE87_BB8C, 0x6316_6C4B, 0xB0E3_0C26,
    0x0632_3067, PANEL_ID,
];
/// Behaviour destructors known to free only their own object.
const RESET_DTOR: usize = 0x0233_4030;
const RESET_DIRECT_DTOR: usize = 0x0233_E060;
const RESET_THUNK: usize = 0x0232_D3E0;
const RESET_LEAF: usize = 0x01B6_D2C0;
const RESET_DTOR_CODE: &str = "56 57 48 83 EC 28 89 D7 48 89 CE E8 A0 93 FF FF 85 FF 74 0D BA 48 00 00 00 48 89 F1 E8 DF 80 A6 02 48 89 F0 48 83 C4 28 5F 5E C3";
const RESET_DIRECT_CODE: &str = "56 57 48 83 EC 28 89 D7 48 89 CE E8 50 F2 82 FF 85 FF 74 0D BA 90 00 00 00 48 89 F1 E8 AF E0 A5 02 48 89 F0 48 83 C4 28 5F 5E C3";
const RESET_THUNK_CODE: &str = "E9 DB FE 83 FF";
const RESET_LEAF_CODE: &str = "48 8D 05 D9 C9 63 04 48 8D 15 6A CA 63 04 4C 8D 05 73 CA 63 04 48 89 01 48 89 51 08 48 8D 15 75 CA 63 04 4C 89 41 10 4C 8D 05 7A CA 63 04 48 89 51 18 48 8D 15 7F CA 63 04 4C 89 41 20 48 89 51 28 C3";

/// Our text keys (no text of the title's has them).
const ACH_LABEL: u32 = 0x4D52_4C41;
const MENU_LABEL: u32 = 0x4452_4E52;
const EXIT_LABEL: u32 = 0x4558_4954;
/// How many times a page is looked at before giving up on it.
const MAX_TRIES: usize = 24;

/// What a confirmed entry asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Achievements,
    DarnerMenu,
    ExitGame,
}

impl Entry {
    fn label(self) -> u32 {
        match self {
            Entry::Achievements => ACH_LABEL,
            Entry::DarnerMenu => MENU_LABEL,
            Entry::ExitGame => EXIT_LABEL,
        }
    }
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static ENABLED: AtomicBool = AtomicBool::new(false);
/// Which entries were asked for when they went in.
static PAUSE_ROWS: AtomicBool = AtomicBool::new(false);
static EXIT_ROW: AtomicBool = AtomicBool::new(false);
static ORIGINAL: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
static ORIGINAL_TEXT: AtomicUsize = AtomicUsize::new(0);
/// The landing page now entered (its object), `0` when none.
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
static TRIES: AtomicUsize = AtomicUsize::new(0);
/// Set after a failed copy: no further change to the menu this run.
static CLONE_DISABLED: AtomicBool = AtomicBool::new(false);
static SCENE: Mutex<Option<Scene>> = Mutex::new(None);
static SAID: AtomicU32 = AtomicU32::new(0);

#[derive(Clone)]
struct FocusRef {
    owner: usize,
    owner_kind: usize,
    set: usize,
    index: usize,
    behaviour: usize,
}

#[derive(Clone)]
struct Row {
    index: usize,
    label: u32,
    node: usize,
    text: usize,
    focus: Vec<FocusRef>,
    /// All button-action behaviours belonging to the row.
    actions: Vec<usize>,
}

#[derive(Clone)]
struct Scene {
    host: usize,
    panel: usize,
    /// The sidebar's children when it was read.
    count: usize,
    group: usize,
    rows: Vec<Row>,
    /// The row that the path and the flags of the focus last both said was selected.
    agreed: Option<usize>,
}

fn read<const N: usize>(at: usize) -> Option<[u8; N]> {
    if at < 0x10000 || at.checked_add(N).is_none() {
        return None;
    }
    let mut data = [0u8; N];
    let mut got = 0usize;
    // SAFETY: a read of our own process; a bad address only fails.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const c_void, data.as_mut_ptr().cast(), N, &mut got) };
    (ok != 0 && got == N).then_some(data)
}

fn ptr(p: usize, offset: usize) -> Option<usize> {
    read::<8>(p.checked_add(offset)?).map(|x| u64::from_le_bytes(x) as usize)
}

fn word(p: usize, offset: usize) -> Option<u32> {
    read::<4>(p.checked_add(offset)?).map(u32::from_le_bytes)
}

fn half(p: usize, offset: usize) -> Option<u16> {
    read::<2>(p.checked_add(offset)?).map(u16::from_le_bytes)
}

/// The protection of `len` committed bytes at `at` in one region.
fn protection(at: usize, len: usize) -> Option<u32> {
    if at < 0x10000 || len == 0 {
        return None;
    }
    // SAFETY: plain data, filled by VirtualQuery.
    let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a query of our own address space.
    if unsafe { VirtualQuery(at as *const c_void, &mut mbi, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
        return None;
    }
    let start = mbi.BaseAddress as usize;
    if mbi.State != 0x1000 || mbi.Protect & 0x101 != 0 || at.checked_add(len)? > start.checked_add(mbi.RegionSize)? {
        return None;
    }
    Some(mbi.Protect)
}

fn executable(at: usize) -> bool {
    let base = BASE.load(O);
    if base != 0 {
        static CODE: std::sync::OnceLock<Vec<std::ops::Range<usize>>> = std::sync::OnceLock::new();
        if CODE.get_or_init(|| executable_ranges(base, base + SIZE)).iter().any(|r| r.contains(&at)) {
            return true;
        }
    }
    runs(at)
}

/// Whether the system says code may run at `at`. Slow in a large image: it goes over every page
/// from there to the region's end (hundreds of these made the pause menu open 0.1 to 0.3 s late).
fn runs(at: usize) -> bool {
    protection(at, 1).is_some_and(|p| matches!(p & 0xFF, 0x20 | 0x40 | 0x80))
}

/// The parts of `from..to` code may run in, asked once a region.
fn executable_ranges(from: usize, to: usize) -> Vec<std::ops::Range<usize>> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    let mut at = from;
    while at < to {
        // SAFETY: plain data, filled by VirtualQuery.
        let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a query of our own address space.
        let got = unsafe { VirtualQuery(at as *const c_void, &mut mbi, size_of::<MEMORY_BASIC_INFORMATION>()) };
        let end = (mbi.BaseAddress as usize).saturating_add(mbi.RegionSize).min(to);
        if got == 0 || end <= at {
            break;
        }
        if mbi.State == 0x1000 && mbi.Protect & 0x101 == 0 && matches!(mbi.Protect & 0xFF, 0x20 | 0x40 | 0x80) {
            match out.last_mut() {
                Some(last) if last.end == at => last.end = end,
                _ => out.push(at..end),
            }
        }
        at = end;
    }
    out
}

/// Whether `pattern` (hex bytes) is at `at`, in executable memory.
fn code(at: usize, pattern: &str) -> bool {
    executable(at)
        && pattern
            .split_whitespace()
            .enumerate()
            .all(|(i, t)| u8::from_str_radix(t, 16).ok().is_some_and(|want| read::<1>(at + i) == Some([want])))
}

fn in_image(base: usize, p: usize) -> bool {
    p >= base && p - base < SIZE
}

/// A widget's class: its table, as an offset in the image.
fn class(base: usize, p: usize) -> Option<usize> {
    let vt = ptr(p, 0)?;
    if !in_image(base, vt) {
        return None;
    }
    let entry = ptr(vt, 0)?;
    (in_image(base, entry) && executable(entry)).then(|| vt - base)
}

/// Whether the code at `at` is as 1.0.2.1 has it, or begins with a jump a mod put there (which is then called through).
fn code_or_jump(at: usize, pattern: &str) -> bool {
    code(at, pattern) || (executable(at) && matches!(read::<2>(at), Some([0xE9, _] | [0xFF, 0x25])))
}

fn helpers_ok(base: usize) -> bool {
    // (A few may be another's; were all of them, nothing would be left that shows which build this is.)
    LOOKUPS.iter().chain(MUTATION.iter()).all(|&(rva, c)| code_or_jump(base + rva, c))
        && LOOKUPS.iter().chain(MUTATION.iter()).filter(|&&(rva, c)| code(base + rva, c)).count() >= 7
        && [LIST, BUTTON, TEXT_WIDGET, GROUP, FOCUSABLE]
            .iter()
            .all(|rva| (0..4).all(|i| ptr(base + rva, i * 8).is_some_and(|v| in_image(base, v) && executable(v))))
        && ptr(base + BUTTON, 16) == Some(base + DESCRIPTOR)
        && executable(base + DESCRIPTOR)
}

/// Every place this module uses has the bytes 1.0.2.1 has.
fn layout_ok(base: usize, size: usize) -> bool {
    size == SIZE
        && code_or_jump(base + TEXT, TEXT_CODE)
        && helpers_ok(base)
        && code(base + RESET_LEAF, RESET_LEAF_CODE)
        && (0..SLOTS.len()).all(|i| code_or_jump(base + TARGETS[i], TARGET_CODE[i]) && ptr(base + SLOTS[i], 0).is_some_and(executable))
}

/// Puts `new` in the pointer slot at `at` if it holds `old`.
fn swap_slot(at: usize, old: usize, new: usize) -> bool {
    if !at.is_multiple_of(8) || ptr(at, 0) != Some(old) {
        return false;
    }
    let mut was = 0u32;
    // SAFETY: an aligned pointer slot of the title's image, checked above.
    unsafe {
        if VirtualProtect(at as *const c_void, 8, 0x04, &mut was) == 0 {
            return false;
        }
        let done = (*(at as *const AtomicUsize)).compare_exchange(old, new, O, O).is_ok();
        let mut ignored = 0u32;
        VirtualProtect(at as *const c_void, 8, was, &mut ignored);
        done
    }
}

/// The image [`install`] waits for.
static LATER: Mutex<Option<(usize, usize)>> = Mutex::new(None);

/// [`install`] once the title makes its window. A title watcher changes the text lookup as the title begins, and only if it finds the title's own bytes
/// there; ours then goes in front of it.
///
/// # Safety
/// As [`install`], and the image stays mapped.
pub(crate) unsafe fn install_later(base: usize, size: usize) {
    *LATER.lock().unwrap_or_else(|e| e.into_inner()) = Some((base, size));
}

/// The title is about to make a window, on the thread it began on.
pub(crate) fn window_coming() {
    let later = LATER.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some((base, size)) = later {
        // SAFETY: promised to `install_later`. The title has no window yet, so it asks for no text of the menu's.
        unsafe { install(base, size) };
    }
}

/// Puts ours in place; without it the game's menu stays as it is.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
/// `size`: of the game's program as it was; the one that runs has something of ours behind it, which its own head counts too.
pub(crate) unsafe fn install(base: usize, size: usize) {
    if !layout_ok(base, size) {
        return tracing::warn!("pause menu entries: none: the program is another one here, as a mod's changes would make it");
    }
    BASE.store(base, O);
    PAUSE_ROWS.store(asked(), O);
    EXIT_ROW.store(exit_wanted(), O);
    // SAFETY: the bytes were compared; nothing of the title runs yet.
    if let Err(e) = unsafe { hook_text(base + TEXT) } {
        return tracing::warn!("pause menu entries: none: the text lookup: {e}");
    }
    let hooks = [enter as Callback as usize, exit as Callback as usize];
    let mut theirs = [0; 2];
    for i in 0..SLOTS.len() {
        theirs[i] = ptr(base + SLOTS[i], 0).unwrap_or(0);
        ORIGINAL[i].store(theirs[i], O);
    }
    for i in 0..SLOTS.len() {
        if !swap_slot(base + SLOTS[i], theirs[i], hooks[i]) {
            for j in (0..i).rev() {
                swap_slot(base + SLOTS[j], hooks[j], theirs[j]);
            }
            // (The lookup stays ours: it only answers keys nobody asks for.)
            return tracing::warn!("pause menu entries: none: the page's callback {i}");
        }
    }
    ENABLED.store(true, O);
    if EXIT_ROW.load(O) {
        // SAFETY: by contract.
        unsafe { native_exit::install(base) };
    }
    let chained = (0..SLOTS.len()).filter(|&i| theirs[i] != base + TARGETS[i]).count();
    tracing::info!(chained, "pause menu entries: ready");
}

/// Puts [`text_lookup`] in place of the title's, or in front of a mod's that is there already.
///
/// # Safety
/// `at` is the start of the text lookup, and no thread is running it.
unsafe fn hook_text(at: usize) -> Result<(), String> {
    let hook = text_lookup as TextFn as usize;
    let entry = read::<5>(at).ok_or("unreadable")?;
    if entry[0] != 0xE9 {
        // SAFETY: by contract; `detour` compares the bytes itself.
        return unsafe { larp_loader::detour(at, &TEXT_DISPLACED, &[], hook, &ORIGINAL_TEXT) }.map_err(|e| e.to_string());
    }
    let to = (at + 5).wrapping_add_signed(i32::from_le_bytes([entry[1], entry[2], entry[3], entry[4]]) as isize);
    if !runs(to) {
        return Err("another's jump leads nowhere".into());
    }
    ORIGINAL_TEXT.store(to, O);
    // SAFETY: a five-byte jump, compared again before it is written.
    unsafe { larp_loader::jmp_site(at, &entry, hook) }.map_err(|e| e.to_string())
}

type Callback = unsafe extern "system" fn(*mut c_void, usize, usize, usize) -> usize;
type TextFn = unsafe extern "system" fn(*mut c_void, u32, u32) -> *const c_char;

unsafe fn forward(index: usize, p: *mut c_void, a: usize, b: usize, c: usize) -> usize {
    // SAFETY: stored before the slot was changed.
    let f: Callback = unsafe { std::mem::transmute(ORIGINAL[index].load(O)) };
    // SAFETY: the title's own callback, with its arguments.
    unsafe { f(p, a, b, c) }
}

unsafe extern "system" fn enter(p: *mut c_void, a: usize, b: usize, c: usize) -> usize {
    // SAFETY: forwarded as called.
    let result = unsafe { forward(0, p, a, b, c) };
    let page = p as usize;
    if word(page, 0x188) == Some(LANDING) {
        if ACTIVE.swap(page, O) != page {
            TRIES.store(0, O);
            if let Ok(mut s) = SCENE.try_lock() {
                *s = None;
            }
            native_exit::disarm();
        }
        if read::<1>(page + 0x181).is_some_and(|[ready]| ready != 0) && ENABLED.load(O) {
            // SAFETY: on the title's UI thread, in its page callback.
            unsafe { inspect_page(page) };
        }
    }
    result
}

unsafe extern "system" fn exit(p: *mut c_void, a: usize, b: usize, c: usize) -> usize {
    let page = p as usize;
    if page != 0 && word(page, 0x188) == Some(LANDING) {
        let _ = ACTIVE.compare_exchange(page, 0, O, O);
    }
    // SAFETY: forwarded as called.
    let result = unsafe { forward(1, p, a, b, c) };
    // (The second callback comes when the page is complete, after whatever mods add in the first.)
    if page != 0 && word(page, 0x188) == Some(LANDING) && ENABLED.load(O) {
        // SAFETY: on the title's UI thread, in its page callback.
        unsafe { inspect_page(page) };
    }
    result
}

/// Our two texts in the player's language, with a nought at the end; kept for good.
fn label_text(label: u32) -> *const c_char {
    static TEXTS: OnceLock<[CString; 3]> = OnceLock::new();
    let of = |key: &str| CString::new(super::text(key).replace('\0', "")).unwrap_or_default();
    let texts = TEXTS.get_or_init(|| ["achievements.pause_entry", "achievements.pause_menu_entry", "exit_game.row"].map(of));
    let which = match label {
        ACH_LABEL => 0,
        MENU_LABEL => 1,
        _ => 2,
    };
    texts[which].as_ptr()
}

unsafe extern "system" fn text_lookup(ctx: *mut c_void, key: u32, flag: u32) -> *const c_char {
    if matches!(key, ACH_LABEL | MENU_LABEL | EXIT_LABEL) {
        return label_text(key);
    }
    // SAFETY: the detour's copy of the title's function.
    let f: TextFn = unsafe { std::mem::transmute(ORIGINAL_TEXT.load(Ordering::Relaxed)) };
    // SAFETY: the title's arguments.
    let original = unsafe { f(ctx, key, flag) };
    // SAFETY: forwarded result of the title's text lookup.
    unsafe { quit_text::append(original) }
}

/// A widget's children (through the title's container cast; UI thread only).
unsafe fn kids(base: usize, node: usize) -> Option<Vec<usize>> {
    class(base, node)?;
    type Convert = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
    // SAFETY: checked in `layout_ok`.
    let convert: Convert = unsafe { std::mem::transmute(base + CONTAINER) };
    // SAFETY: a live widget of a known class, on the UI thread.
    let c = unsafe { convert(node as *mut c_void) } as usize;
    if c == 0 {
        return Some(Vec::new());
    }
    class(base, c)?;
    let n = word(c, 0x16C)? as usize;
    if n > 256 {
        return None;
    }
    if n == 0 {
        return Some(Vec::new());
    }
    let array = ptr(c, 0x170)?;
    (0..n).map(|i| ptr(array, i * 8).filter(|&p| p != 0)).collect()
}

/// The widgets under `root` with their classes (bounded; a malformed tree is `None`).
unsafe fn walk(base: usize, root: usize, limit: usize, depth_limit: usize) -> Option<Vec<(usize, usize)>> {
    let mut todo = vec![(root, 0usize)];
    let mut seen: Vec<(usize, usize)> = Vec::new();
    while let Some((node, depth)) = todo.pop() {
        if seen.iter().any(|&(p, _)| p == node) {
            continue;
        }
        if seen.len() >= limit || depth > depth_limit {
            return None;
        }
        let kind = class(base, node)?;
        // SAFETY: forwarded.
        let children = unsafe { kids(base, node) }?;
        if todo.len() + children.len() > limit {
            return None;
        }
        seen.push((node, kind));
        todo.extend(children.into_iter().rev().map(|p| (p, depth + 1)));
    }
    Some(seen)
}

/// The sidebar list under the live view.
unsafe fn locate_panel(base: usize, root: usize) -> Option<usize> {
    let mut todo = std::collections::VecDeque::from([(root, 0usize)]);
    let mut seen = Vec::new();
    while let Some((node, depth)) = todo.pop_front() {
        if seen.contains(&node) {
            continue;
        }
        if seen.len() >= 768 {
            return None;
        }
        seen.push(node);
        if class(base, node) == Some(LIST) && word(node, 0x134) == Some(PANEL_ID) {
            return Some(node);
        }
        if depth >= 16 {
            continue;
        }
        // SAFETY: forwarded.
        if let Some(children) = unsafe { kids(base, node) } {
            if todo.len() + children.len() > 768 {
                return None;
            }
            todo.extend(children.into_iter().map(|p| (p, depth + 1)));
        }
    }
    None
}

fn own_focus(base: usize, owner: usize, kind: usize) -> Vec<FocusRef> {
    let mut out = Vec::new();
    let Some(set) = ptr(owner, 0x78).filter(|&s| s != 0) else { return out };
    let (Some(arr), Some(n)) = (ptr(set, 0), half(set, 8)) else { return out };
    if arr == 0 || n > 64 {
        return out;
    }
    for i in 0..usize::from(n) {
        if let Some(b) = ptr(arr, 8 * i) {
            if b != 0 && ptr(b, 0) == Some(base + FOCUSABLE) {
                out.push(FocusRef { owner, owner_kind: kind, set, index: i, behaviour: b });
            }
        }
    }
    out
}

/// All behaviours among `owners` that act when a button is confirmed.
fn own_actions(base: usize, owners: &[(usize, usize)]) -> Vec<usize> {
    owners
        .iter()
        .flat_map(|&(owner, _)| {
            let set = ptr(owner, 0x78).filter(|&s| s != 0);
            let array = set.and_then(|set| ptr(set, 0)).filter(|&a| a != 0);
            let count = set.and_then(|set| half(set, 8)).filter(|&n| n <= 64).unwrap_or(0);
            (0..usize::from(count)).filter_map(move |i| ptr(array?, 8 * i)).filter(|&b| b != 0 && ptr(b, 0) == Some(base + native_exit::BUTTON_ACTION))
        })
        .collect()
}

/// The game's own Settings row. A mod's copy of it may keep its text key; the row's id tells the game's apart.
fn settings_row(rows: &[Row]) -> Option<&Row> {
    let labelled: Vec<&Row> = rows.iter().filter(|r| r.label == SETTINGS_LABEL).collect();
    if let [only] = labelled[..] {
        return Some(only);
    }
    let mut own = labelled.into_iter().filter(|r| word(r.node, 0x134) == Some(SETTINGS_ID));
    own.next().filter(|_| own.next().is_none())
}

/// Which entries go in, in the order they are added.
fn wanted_labels(pause_rows: bool, achievements: bool, exit: bool) -> Vec<u32> {
    let mut wanted = Vec::new();
    if pause_rows {
        // (Without achievements only the second.)
        if achievements {
            wanted.push(ACH_LABEL);
        }
        wanted.push(MENU_LABEL);
    }
    if exit {
        wanted.push(EXIT_LABEL);
    }
    wanted
}

/// Where in a sidebar of `count` rows an entry goes: Exit Game last, behind every mod's row; the others before Settings.
fn place(label: u32, settings: usize, count: usize) -> usize {
    if label == EXIT_LABEL { count } else { settings }
}

/// Whether the page is still as it was read.
fn unchanged(base: usize, scene: &Scene) -> bool {
    word(scene.panel, 0x16C).map(|n| n as usize) == Some(scene.count) && scene.rows.iter().all(|r| row_is_live(base, scene, r))
}

/// The landing page's sidebar rows and focus group.
unsafe fn scan(base: usize, host: usize) -> Result<Scene, &'static str> {
    if !helpers_ok(base) {
        return Err("helper code changed");
    }
    type Resolve = unsafe extern "system" fn(u32, *mut u32);
    type Lookup = unsafe extern "system" fn(u32) -> *mut c_void;
    // SAFETY: checked in `helpers_ok`.
    let (resolve, lookup): (Resolve, Lookup) = unsafe { (std::mem::transmute(base + RESOLVE), std::mem::transmute(base + VIEW)) };
    let mut key = 0;
    // SAFETY: the title's read-only lookups, on its UI thread.
    unsafe { resolve(LANDING, &mut key) };
    if key == 0 {
        return Err("page key not resolved");
    }
    // SAFETY: as above.
    let view = unsafe { lookup(key) } as usize;
    if view == 0 {
        return Err("no live view");
    }
    // SAFETY: forwarded.
    let panel = unsafe { locate_panel(base, view) }.ok_or("no sidebar")?;
    // SAFETY: forwarded.
    let children = unsafe { kids(base, panel) }.ok_or("sidebar unreadable")?;
    let count = children.len();
    let mut rows = Vec::new();
    for (index, node) in children.into_iter().enumerate() {
        if class(base, node) != Some(BUTTON) {
            continue;
        }
        // SAFETY: forwarded.
        let sub = unsafe { walk(base, node, 128, 8) }.ok_or("row tree incomplete")?;
        let labels: Vec<u32> = sub.iter().filter_map(|&(p, c)| (c == TEXT_WIDGET).then(|| word(p, 0x198)).flatten()).collect();
        let label = [ACH_LABEL, MENU_LABEL, EXIT_LABEL, SETTINGS_LABEL]
            .into_iter()
            .find(|l| labels.contains(l))
            .unwrap_or_else(|| labels.first().copied().unwrap_or(0));
        let text = sub.iter().find(|&&(p, c)| c == TEXT_WIDGET && word(p, 0x198) == Some(label)).map_or(0, |&(p, _)| p);
        let focus = sub.iter().flat_map(|&(owner, kind)| own_focus(base, owner, kind)).collect();
        let actions = own_actions(base, &sub);
        rows.push(Row { index, label, node, text, focus, actions });
    }
    if settings_row(&rows).is_none() {
        return Err("Settings row missing or twice");
    }
    let set = ptr(panel, 0x78).ok_or("no behaviour set")?;
    let values = ptr(set, 0).ok_or("no behaviour array")?;
    let n = half(set, 8).ok_or("no behaviour count")? as usize;
    if n == 0 || n > 64 {
        return Err("behaviour count out of bounds");
    }
    let groups: Vec<usize> = (0..n).filter_map(|i| ptr(values, i * 8)).filter(|&p| p != 0 && class(base, p) == Some(GROUP)).collect();
    if groups.len() != 1 {
        return Err("focus group missing or twice");
    }
    Ok(Scene { host, panel, count, group: groups[0], rows, agreed: None })
}

unsafe fn inspect_page(host: usize) {
    let base = BASE.load(O);
    let Ok(mut current) = SCENE.try_lock() else { return };
    // (Read again if a row came or went since, as a mod's late one does.)
    if current.as_ref().is_some_and(|s| s.host == host && unchanged(base, s)) {
        return;
    }
    let attempt = TRIES.fetch_add(1, O);
    if attempt >= MAX_TRIES {
        return;
    }
    let began = std::time::Instant::now();
    // SAFETY: on the UI thread (the caller's promise).
    let mut scene = match unsafe { scan(base, host) } {
        Ok(s) => s,
        Err(why) => {
            if attempt + 1 == MAX_TRIES {
                tracing::info!(why, "pause menu entries: page not readable");
                native_exit::give_up();
            }
            return;
        }
    };
    for label in wanted_labels(PAUSE_ROWS.load(O), super::kept(), EXIT_ROW.load(O)) {
        if scene.rows.iter().any(|r| r.label == label) || CLONE_DISABLED.load(O) {
            continue;
        }
        // SAFETY: as above.
        let added = unsafe { add_entry(base, &scene, label) };
        match added.and_then(|()| unsafe { scan(base, host) }.map_err(String::from)) {
            Ok(fresh) => scene = fresh,
            Err(why) => {
                tracing::warn!(why, "pause menu entries: not added");
                CLONE_DISABLED.store(true, O);
                break;
            }
        }
    }
    if SAID.fetch_add(1, O) < 4 {
        tracing::info!(rows = scene.rows.len(), ms = began.elapsed().as_secs_f32() * 1000.0, "pause menu entries: page read");
    }
    native_exit::arm(&scene);
    *current = Some(scene);
}

fn row_is_live(base: usize, scene: &Scene, r: &Row) -> bool {
    let Some(count) = word(scene.panel, 0x16C) else { return false };
    let Some(arr) = ptr(scene.panel, 0x170) else { return false };
    count <= 256
        && r.index < count as usize
        && ptr(arr, r.index * 8) == Some(r.node)
        && ptr(r.node, 0) == Some(base + BUTTON)
        // (A mod's row may have no text of the game's.)
        && (r.text == 0 || ptr(r.text, 0) == Some(base + TEXT_WIDGET) && word(r.text, 0x198) == Some(r.label))
}

/// A focus behaviour's flags, read twice around to refuse a torn sample.
fn sample_flag(base: usize, f: &FocusRef) -> Option<[u8; 2]> {
    if ptr(f.owner, 0) != Some(base + f.owner_kind) || ptr(f.owner, 0x78) != Some(f.set) {
        return None;
    }
    let count = half(f.set, 8)? as usize;
    if count > 64 || f.index >= count {
        return None;
    }
    let array = ptr(f.set, 0)?;
    if ptr(array, f.index * 8) != Some(f.behaviour) || ptr(f.behaviour, 0) != Some(base + FOCUSABLE) {
        return None;
    }
    let bytes = read::<2>(f.behaviour + 0x40)?;
    (ptr(f.behaviour, 0) == Some(base + FOCUSABLE) && ptr(array, f.index * 8) == Some(f.behaviour)).then_some(bytes)
}

// --- Copying the Settings row ------------------------------------------------

#[derive(Clone, Copy)]
enum Alias {
    /// Shared with the stock row: the copy is refused.
    Reject,
    /// Shared: cleared in the copy (the copy makes its own on use).
    Clear,
    /// Shared array: cleared with its count at the given offset.
    ClearArray(usize),
}

struct Owned {
    address: usize,
    owner: usize,
    offset: usize,
    value: usize,
    policy: Alias,
}

struct Tree {
    nodes: Vec<(usize, usize)>,
    identities: HashSet<usize>,
    slots: Vec<Owned>,
    keys: Vec<(usize, usize)>,
    description: Vec<usize>,
}

fn add_owned(tree: &mut Tree, p: usize, offset: usize, policy: Alias) -> Result<(), String> {
    let address = p.checked_add(offset).ok_or("overflow")?;
    let value = ptr(address, 0).ok_or_else(|| format!("field +{offset:#x} unreadable"))?;
    tree.slots.push(Owned { address, owner: p, offset, value, policy });
    Ok(())
}

fn reset_only_behaviour(base: usize, kind: usize) -> bool {
    if kind >= SIZE || !code(base + RESET_LEAF, RESET_LEAF_CODE) {
        return false;
    }
    match ptr(base + kind, 0) {
        Some(d) if d == base + RESET_DTOR => code(d, RESET_DTOR_CODE) && code(base + RESET_THUNK, RESET_THUNK_CODE),
        Some(d) if d == base + RESET_DIRECT_DTOR => code(d, RESET_DIRECT_CODE),
        _ => false,
    }
}

/// Every widget, behaviour and owned field of a row, by the audited classes.
unsafe fn inventory(base: usize, root: usize) -> Result<Tree, String> {
    use Alias::*;
    // SAFETY: forwarded.
    let nodes = unsafe { walk(base, root, 128, 8) }.ok_or("incomplete widget tree")?;
    let mut tree = Tree { nodes: nodes.clone(), identities: HashSet::new(), slots: Vec::new(), keys: Vec::new(), description: Vec::new() };
    for &(node, kind) in &nodes {
        if !tree.identities.insert(node) {
            return Err("widget twice".into());
        }
        tree.description.push(kind);
        for off in [0x78, 0x90, 0xB8, 0xE8, 0xF0, 0xF8, 0x100, 0x140] {
            add_owned(&mut tree, node, off, Reject)?;
        }
        tree.keys.push((node + 0x80, ptr(node, 0x80).ok_or("widget key unreadable")?));
        match kind {
            BUTTON | ICON => {}
            TEXT_WIDGET => {
                for off in [0x168, 0x1B8] {
                    add_owned(&mut tree, node, off, Reject)?;
                }
                for off in [0x190, 0x1B0] {
                    add_owned(&mut tree, node, off, Clear)?;
                }
            }
            0x0631_00A0 => {
                add_owned(&mut tree, node, 0x1C8, ClearArray(0x1C0))?;
                add_owned(&mut tree, node, 0x1D8, ClearArray(0x1D0))?;
            }
            0x061A_0F90 => {
                for off in [0x168, 0x170, 0x178] {
                    add_owned(&mut tree, node, off, Clear)?;
                }
            }
            0x061A_7660 => {
                for off in [0x168, 0x170] {
                    add_owned(&mut tree, node, off, Clear)?;
                }
            }
            _ => return Err(format!("widget class {kind:#x} not audited")),
        }
        type Convert = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
        // SAFETY: checked in `layout_ok`; on the UI thread.
        let convert: Convert = unsafe { std::mem::transmute(base + CONTAINER) };
        // SAFETY: a live widget of an audited class.
        let c = unsafe { convert(node as *mut c_void) } as usize;
        if c != 0 {
            if class(base, c).is_none() {
                return Err("container class unreadable".into());
            }
            for off in [0x160, 0x170, 0x1B0] {
                add_owned(&mut tree, c, off, Reject)?;
            }
        }
        let set = ptr(node, 0x78).ok_or("behaviour set unreadable")?;
        if set == 0 {
            continue;
        }
        if !tree.identities.insert(set) {
            return Err("behaviour set shared in the row".into());
        }
        add_owned(&mut tree, set, 0, Reject)?;
        let array = ptr(set, 0).ok_or("behaviour array unreadable")?;
        let count = half(set, 8).ok_or("behaviour count unreadable")? as usize;
        if count > 64 {
            return Err("behaviour count out of bounds".into());
        }
        if count == 0 {
            continue;
        }
        if array == 0 || !tree.identities.insert(array) {
            return Err("behaviour array shared or missing".into());
        }
        for i in 0..count {
            let b = ptr(array, i * 8).ok_or("behaviour unreadable")?;
            if b == 0 {
                continue;
            }
            if !tree.identities.insert(b) {
                return Err("behaviour shared in the row".into());
            }
            let k = class(base, b).ok_or("behaviour class unreadable")?;
            tree.description.push(k);
            match k {
                FOCUSABLE => {}
                k if reset_only_behaviour(base, k) => {}
                0x061B_ED90 => {
                    add_owned(&mut tree, b, 0x80, Clear)?;
                    for off in [0x60, 0x68, 0x70] {
                        add_owned(&mut tree, b, off, Reject)?;
                    }
                }
                0x061B_D1E0 => {
                    for off in [0x80, 0x1C0] {
                        add_owned(&mut tree, b, off, Clear)?;
                    }
                    add_owned(&mut tree, b, 0xB8, Reject)?;
                }
                0x061B_0380 => add_owned(&mut tree, b, 0x50, Clear)?,
                0x061A_9EF0 => add_owned(&mut tree, b, 0x70, Reject)?,
                0x061B_3B00 => add_owned(&mut tree, b, 0x150, Clear)?,
                _ => return Err(format!("behaviour class {k:#x} not audited")),
            }
        }
    }
    Ok(tree)
}

fn replace_word(at: usize, old: usize, new: usize) -> bool {
    replace(at, &(old as u64).to_le_bytes(), &(new as u64).to_le_bytes())
}

fn replace_u32(at: usize, old: u32, new: u32) -> bool {
    replace(at, &old.to_le_bytes(), &new.to_le_bytes())
}

fn replace(at: usize, old: &[u8], new: &[u8]) -> bool {
    let mut now = [0u8; 8];
    let now = &mut now[..old.len()];
    let mut got = 0usize;
    // SAFETY: reads and writes of our own process (heap objects of the title's
    // widgets); a bad address only fails.
    unsafe {
        if ReadProcessMemory(GetCurrentProcess(), at as *const c_void, now.as_mut_ptr().cast(), old.len(), &mut got) == 0
            || now != old
        {
            return false;
        }
        let mut written = 0usize;
        WriteProcessMemory(GetCurrentProcess(), at as *const c_void, new.as_ptr().cast(), new.len(), &mut written) != 0
            && written == new.len()
    }
}

/// Clears in the copy what it shares with the stock row; refuses a copy that
/// shares anything not known to be safe to clear.
fn separate(base: usize, stock: &Tree, copy: &Tree) -> Result<usize, String> {
    use Alias::*;
    if stock.description != copy.description || stock.nodes.len() != copy.nodes.len() {
        return Err("copy differs from the stock row".into());
    }
    if !stock.identities.is_disjoint(&copy.identities) {
        return Err("copy shares an object with the stock row".into());
    }
    let mut owned = stock.identities.clone();
    owned.extend(stock.slots.iter().filter_map(|f| (f.value != 0).then_some(f.value)));
    let mut edits: Vec<(usize, usize)> = Vec::new();
    for f in &copy.slots {
        if f.value == 0 || !owned.contains(&f.value) {
            continue;
        }
        match f.policy {
            Reject => {
                let owner = ptr(f.owner, 0).filter(|&p| in_image(base, p)).map(|p| p - base);
                return Err(format!("copy shares a protected field +{:#x} (class {owner:x?})", f.offset));
            }
            Clear => edits.push((f.address, f.value)),
            ClearArray(count_at) => {
                let object = f.address.checked_sub(count_at + 8).ok_or("bad array field")?;
                let count_addr = object.checked_add(count_at).ok_or("bad count field")?;
                edits.push((count_addr, ptr(count_addr, 0).ok_or("array count unreadable")?));
                edits.push((f.address, f.value));
            }
        }
    }
    let stock_keys: HashSet<usize> = stock.keys.iter().map(|k| k.1).filter(|&v| v != 0).collect();
    edits.extend(copy.keys.iter().filter(|&&(_, k)| k != 0 && stock_keys.contains(&k)).copied());
    edits.sort_unstable_by_key(|e| e.0);
    edits.dedup_by_key(|e| e.0);
    if edits.iter().any(|&(at, old)| ptr(at, 0) != Some(old)) {
        return Err("copy changed before it was separated".into());
    }
    if !edits.iter().all(|&(at, old)| replace_word(at, old, 0)) {
        return Err("a separating write failed".into());
    }
    Ok(edits.len())
}

/// Adds one copy of the Settings row, labelled `label`, at its [`place`].
unsafe fn add_entry(base: usize, scene: &Scene, label: u32) -> Result<(), String> {
    if !helpers_ok(base) {
        return Err("helper code changed".into());
    }
    let stock = settings_row(&scene.rows).ok_or("no Settings row")?;
    if !row_is_live(base, scene, stock) || word(stock.node, 0x134) != Some(SETTINGS_ID) {
        return Err("Settings row not as 1.0.2.1 has it".into());
    }
    // SAFETY: forwarded (UI thread).
    let before = unsafe { kids(base, scene.panel) }.ok_or("sidebar unreadable")?;
    if before.is_empty() || before.len() > 64 || word(scene.panel, 0x16C) != Some(before.len() as u32) {
        return Err("sidebar count out of bounds".into());
    }
    if scene.rows.iter().any(|r| before.get(r.index) != Some(&r.node) || !row_is_live(base, scene, r)) {
        return Err("sidebar does not match its rows".into());
    }
    // SAFETY: forwarded.
    let stock_tree = unsafe { inventory(base, stock.node) }?;
    let registry = ptr(base + CLONE_REGISTRY, 0).ok_or("clone registry unreadable")?;
    if registry == 0 || ptr(registry, 0).is_none() {
        return Err("clone registry not ready".into());
    }
    type Descriptor = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
    type CloneFn = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void, *mut c_void) -> u8;
    type Init = unsafe extern "system" fn(*mut c_void);
    type Assign = unsafe extern "system" fn(*mut c_void, *mut c_void, u32);
    type Insert = unsafe extern "system" fn(*mut c_void, *mut c_void, i32) -> u8;
    type Refresh = unsafe extern "system" fn(*mut c_void) -> u8;
    type SetFocus = unsafe extern "system" fn(*mut c_void, u8) -> u8;
    // SAFETY: every one checked in `helpers_ok`; called on the UI thread with
    // the arguments the title passes them.
    unsafe {
        let descriptor: Descriptor = std::mem::transmute(base + DESCRIPTOR);
        let clone_fn: CloneFn = std::mem::transmute(base + CLONE);
        let init: Init = std::mem::transmute(base + INIT);
        let desc = descriptor(stock.node as *mut c_void);
        if desc.is_null() {
            return Err("no clone descriptor".into());
        }
        let mut clone = std::ptr::null_mut();
        let made = clone_fn(stock.node as *mut c_void, desc, &mut clone, registry as *mut c_void);
        let c = clone as usize;
        // A failed copy is left alone (not destroyed): its ownership is not known.
        if made == 0 || c == 0 || stock_tree.identities.contains(&c) {
            return Err("clone failed".into());
        }
        if class(base, c) != Some(BUTTON) {
            return Err("copy of another class".into());
        }
        let pre = walk(base, c, 128, 8).ok_or("copy unreadable")?;
        if pre.iter().any(|&(p, _)| stock_tree.identities.contains(&p)) {
            return Err("copy shares a widget before init".into());
        }
        // Achievements and Exit Game show pictures of their own, not the Settings' ([`trophy`]).
        if let Some(picture) = trophy::of(label) {
            trophy::retarget(base, picture, &pre, &stock_tree.identities);
        }
        init(clone);
        let copy_tree = inventory(base, c)?;
        let separated = separate(base, &stock_tree, &copy_tree)?;
        let rebuilt = inventory(base, c)?;
        let mut stock_owned = stock_tree.identities.clone();
        stock_owned.extend(stock_tree.slots.iter().filter_map(|f| (f.value != 0).then_some(f.value)));
        if !stock_tree.identities.is_disjoint(&rebuilt.identities)
            || rebuilt.slots.iter().any(|f| f.value != 0 && stock_owned.contains(&f.value))
        {
            return Err("copy still shares with the stock row".into());
        }
        let texts: Vec<usize> = copy_tree
            .nodes
            .iter()
            .filter_map(|&(p, k)| (k == TEXT_WIDGET && word(p, 0x198) == Some(SETTINGS_LABEL)).then_some(p))
            .collect();
        let [text] = texts[..] else {
            return Err("copy's label not found once".into());
        };
        if ptr(text, 0x190) != Some(0) {
            return Err("copy has its own text buffer".into());
        }
        if !replace_u32(text + 0x198, SETTINGS_LABEL, label) {
            return Err("label write failed".into());
        }
        let assign: Assign = std::mem::transmute(base + ASSIGN_ID);
        let insert: Insert = std::mem::transmute(base + INSERT);
        let refresh: Refresh = std::mem::transmute(base + REFRESH);
        let set_focus: SetFocus = std::mem::transmute(base + SET_FOCUS);
        if class(base, scene.panel) != Some(LIST) || word(scene.panel, 0x134) != Some(PANEL_ID) {
            return Err("sidebar changed".into());
        }
        let after = kids(base, scene.panel).ok_or("sidebar unreadable")?;
        let count = word(scene.panel, 0x16C).ok_or("sidebar count unreadable")?;
        if before != after || count as usize != after.len() || after.contains(&c) || scene.rows.iter().any(|r| !row_is_live(base, scene, r)) {
            return Err("sidebar changed before the insert".into());
        }
        let slot = place(label, stock.index, count as usize);
        assign(scene.panel as *mut c_void, clone, count);
        let id = word(c, 0x134).ok_or("copy id unreadable")?;
        if id == 0 || scene.rows.iter().any(|r| word(r.node, 0x134) == Some(id)) {
            return Err("copy id not unique".into());
        }
        if insert(scene.panel as *mut c_void, clone, slot as i32) == 0 {
            return Err("insert failed".into());
        }
        let mut expected = before.clone();
        expected.insert(slot, c);
        if kids(base, scene.panel).as_ref() != Some(&expected) || word(scene.panel, 0x16C) != Some(count + 1) {
            return Err("insert left another order".into());
        }
        let _ = refresh(text as *mut c_void);
        for &(p, k) in &copy_tree.nodes {
            for f in own_focus(base, p, k) {
                if sample_flag(base, &f).is_some_and(|v| v[0] != 0) {
                    let _ = set_focus(f.behaviour as *mut c_void, 0);
                }
            }
        }
        tracing::info!(label = format_args!("{label:#010x}"), slot, separated, "pause menu entries: entry added");
    }
    Ok(())
}

// --- Confirm -------------------------------------------------------------------

/// The id of the selected sidebar row, from the focus group's path.
fn selected_id(base: usize, scene: &Scene) -> Option<u32> {
    let path = || (ptr(scene.group, 0) == Some(base + GROUP) && ptr(scene.group, 0x80) == Some(11)).then(|| ptr(scene.group, 0x78)).flatten();
    let at = path()?;
    let ids = read::<44>(at)?;
    let id = |i: usize| u32::from_le_bytes([ids[i * 4], ids[i * 4 + 1], ids[i * 4 + 2], ids[i * 4 + 3]]);
    (PATH_PREFIX.iter().enumerate().all(|(i, v)| id(i) == *v) && path() == Some(at)).then(|| id(10))
}

/// The one row the focus group's path leads to.
fn selected_row(base: usize, scene: &Scene) -> Result<usize, &'static str> {
    let id = selected_id(base, scene).ok_or("selection unreadable")?;
    let mut rows = scene.rows.iter().filter(|r| word(r.node, 0x134) == Some(id));
    let row = rows.next().ok_or("selected row not found")?;
    if rows.next().is_some() {
        return Err("row id not unique");
    }
    Ok(row.index)
}

/// The rows whose focus flag is up (`None`: a row or a flag is unreadable).
fn focused_rows(base: usize, scene: &Scene) -> Option<Vec<usize>> {
    let mut focused = Vec::new();
    for r in &scene.rows {
        if !row_is_live(base, scene, r) {
            return None;
        }
        let mut up = false;
        for f in &r.focus {
            up |= sample_flag(base, f)?[0] != 0;
        }
        if up {
            focused.push(r.index);
        }
    }
    Some(focused)
}

/// Remembers the selection while the path and the flags say the same. Every frame, so that a press in the middle of a move
/// can tell where it goes; the flags are only read when the path is another one than before.
fn note_selection(base: usize, scene: &mut Scene) {
    if let Ok(path) = selected_row(base, scene)
        && scene.agreed != Some(path)
        && focused_rows(base, scene).is_some_and(|up| up == [path])
    {
        scene.agreed = Some(path);
    }
}

/// The row a press goes to. The path and the flags follow a move one after the other: when they differ, the one that no longer says what both said last
/// (`agreed`) is the newer. `None` if they do not tell, as when the focus has left the sidebar.
fn chosen(agreed: Option<usize>, path: usize, up: &[usize]) -> Option<usize> {
    if up == [path] {
        return Some(path);
    }
    if agreed? != path {
        return Some(path);
    }
    let mut others = up.iter().copied().filter(|&row| row != path);
    others.next().filter(|_| others.next().is_none())
}

/// Whether the landing page's list still holds its focus group, once (the page
/// is still up: the enter and exit callbacks only bracket a short part of its life).
fn group_still_owned(base: usize, scene: &Scene) -> bool {
    if ptr(scene.panel, 0) != Some(base + LIST) || word(scene.panel, 0x134) != Some(PANEL_ID) || ptr(scene.group, 0) != Some(base + GROUP) {
        return false;
    }
    let Some(set) = ptr(scene.panel, 0x78) else { return false };
    let Some(array) = ptr(set, 0) else { return false };
    let Some(n) = half(set, 8) else { return false };
    if n == 0 || n > 64 {
        return false;
    }
    let mut unique = 0;
    for i in 0..n as usize {
        let Some(p) = ptr(array, i * 8) else { return false };
        if p == scene.group {
            unique += 1;
        }
    }
    unique == 1 && ptr(scene.panel, 0x78) == Some(set) && ptr(set, 0) == Some(array)
}

/// Which of our entries is selected on the landing page that is up now, or why none is.
fn selected_entry() -> Result<Entry, &'static str> {
    if !ENABLED.load(O) {
        return Err("entries off");
    }
    let scene = SCENE.try_lock().map_err(|_| "page busy")?;
    entry_in(BASE.load(O), scene.as_ref().ok_or("no page read")?)
}

fn entry_in(base: usize, scene: &Scene) -> Result<Entry, &'static str> {
    if word(scene.host, 0x188) != Some(LANDING) {
        return Err("not the landing page");
    }
    if !group_still_owned(base, scene) {
        return Err("page gone");
    }
    // (Read again if it moved meanwhile.)
    for _ in 0..4 {
        let path = selected_row(base, scene)?;
        let up = focused_rows(base, scene).ok_or("focus unreadable")?;
        if selected_row(base, scene) != Ok(path) {
            continue;
        }
        let index = chosen(scene.agreed, path, &up).ok_or("focus differs")?;
        let row = scene.rows.iter().find(|r| r.index == index).ok_or("selected row not found")?;
        return [Entry::Achievements, Entry::DarnerMenu, Entry::ExitGame].into_iter().find(|e| e.label() == row.label).ok_or("not our row");
    }
    Err("selection moved")
}

/// The entry that is chosen, for a press that confirms.
fn confirm() -> Option<Entry> {
    static SAID: AtomicUsize = AtomicUsize::new(0);
    match selected_entry() {
        Ok(entry) => {
            tracing::info!("pause menu entries: {entry:?} is confirmed");
            Some(entry)
        }
        Err(why) => {
            // (The first presses of a run, wherever they are, say why they were not ours.)
            if SAID.fetch_add(1, O) < 24 {
                tracing::info!("pause menu entries: a press is the game's: {why}");
            }
            None
        }
    }
}

/// How the settings' menu opens from here: the press is let go, the game gets Menu and leaves its pause menu, and has a moment for that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resume {
    LetGo,
    Press(Instant),
    Settle(Instant),
}

const PRESS: Duration = Duration::from_millis(120);
const SETTLE: Duration = Duration::from_millis(400);

impl Resume {
    /// What the frame at `now` gets, and what comes after; none: the menu opens.
    fn step(self, held: bool, now: Instant) -> (Look, Option<Resume>) {
        match self {
            Resume::LetGo if held => (Look::Ours, Some(self)),
            Resume::LetGo => (Look::Menu, Some(Resume::Press(now + PRESS))),
            Resume::Press(until) if now < until => (Look::Menu, Some(self)),
            Resume::Press(_) => (Look::Games, Some(Resume::Settle(now + SETTLE))),
            Resume::Settle(until) if now < until => (Look::Games, Some(self)),
            Resume::Settle(_) => (Look::Games, None),
        }
    }
}

struct First {
    confirmed: bool,
    resume: Option<Resume>,
}

impl First {
    const NEW: Self = Self { confirmed: false, resume: None };

    /// What the frame at `now` gets, and what opens in it. `entry` is the one of ours that is selected, asked for only when a press begins.
    fn step(&mut self, confirms: bool, held: bool, now: Instant, entry: impl FnOnce() -> Option<Entry>) -> (Look, Option<Entry>) {
        // (In every frame: one without a press is what the next press begins after.)
        let before = std::mem::replace(&mut self.confirmed, confirms);
        let new = confirms && !before;
        if let Some(step) = self.resume {
            let (look, next) = step.step(held, now);
            self.resume = next;
            if next.is_none() {
                return (look, Some(Entry::DarnerMenu));
            }
            // The game is leaving its menu, and ours can still be selected there.
            let ours = look == Look::Games && new && entry().is_some();
            return (if ours { Look::Ours } else { look }, None);
        }
        match if new { entry() } else { None } {
            Some(now @ (Entry::Achievements | Entry::ExitGame)) => (Look::Ours, Some(now)),
            Some(Entry::DarnerMenu) => {
                self.resume = Some(Resume::LetGo);
                (Look::Ours, None)
            }
            None => (Look::Games, None),
        }
    }
}

/// A frame's input before the game has it ([`tequila_input::Host::first_look`]): a press that confirms one of our entries is ours.
pub(crate) fn first_look(confirms: bool, held: bool) -> Look {
    static FIRST: Mutex<First> = Mutex::new(First::NEW);
    let mut first = FIRST.lock().unwrap_or_else(PoisonError::into_inner);
    let ready = ENABLED.load(Ordering::Relaxed) && !crate::panels::open();
    if ready
        && let Ok(mut scene) = SCENE.try_lock()
        && let Some(scene) = scene.as_mut()
    {
        note_selection(BASE.load(O), scene);
    }
    // (A press on Exit Game is the game's where its own button asks.)
    let ours = || confirm().filter(|&entry| entry != Entry::ExitGame || !native_exit::takes_the_press());
    let (look, opens) = first.step(confirms, held, Instant::now(), || if ready { ours() } else { None });
    match opens {
        Some(Entry::Achievements) => super::page::open(),
        Some(Entry::DarnerMenu) => crate::panels::open_menu(),
        // (Only asks; the player's answer ends the game, or does not.)
        Some(Entry::ExitGame) => crate::panels::leave::open(),
        None => {}
    }
    look
}

/// Whether "Exit Game" is wanted: unless `LARP_EXIT_GAME=0` or `NativeQuit.asi` is installed.
pub(crate) fn exit_wanted() -> bool {
    crate::engine::exit_game::wanted()
}

/// Whether the entries before Settings were asked for with `LARP_PAUSE_ENTRIES`.
pub(crate) fn asked() -> bool {
    entries_on(std::env::var("LARP_PAUSE_ENTRIES").ok().as_deref())
}

fn entries_on(value: Option<&str>) -> bool {
    value.is_some_and(|value| matches!(value.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pause_menu_is_the_games_own_unless_asked_otherwise() {
        assert_eq!([None, Some(""), Some(" 0 "), Some("off"), Some("false"), Some("2")].map(entries_on), [false; 6]);
        assert_eq!([Some("1"), Some(" ON "), Some("true")].map(entries_on), [true; 3]);
    }

    #[test]
    fn the_code_ranges_say_what_the_system_says() {
        let at = the_code_ranges_say_what_the_system_says as fn() as usize;
        let near = at & !0xFFFF;
        let ranges = executable_ranges(near, near + 0x20000);
        assert!(runs(at) && ranges.iter().any(|r| r.contains(&at)));
        assert!(ranges.windows(2).all(|w| w[0].end < w[1].start));
        // none of a page of data
        let data = [0u8; 16];
        let page = data.as_ptr() as usize & !0xFFF;
        assert!(!runs(page) && executable_ranges(page, page + 0x1000).is_empty());
    }

    #[test]
    fn the_menu_opens_once_the_game_has_left_its_own() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        assert_eq!(Resume::LetGo.step(true, t), (Look::Ours, Some(Resume::LetGo)));
        let (look, next) = Resume::LetGo.step(false, t);
        assert_eq!((look, next), (Look::Menu, Some(Resume::Press(at(120)))));
        let (look, next) = next.unwrap().step(false, at(120));
        assert_eq!((look, next), (Look::Games, Some(Resume::Settle(at(520)))));
        assert_eq!(next.unwrap().step(true, at(519)).1, next);
        assert_eq!(next.unwrap().step(false, at(520)), (Look::Games, None));
    }

    const PLAY: usize = 0;
    const TROPHY: usize = 1;
    const TEQUILA: usize = 2;
    const SETTINGS: usize = 3;

    #[test]
    fn every_press_is_looked_at_and_not_only_the_first() {
        let now = Instant::now();
        let mut first = First::NEW;
        for _ in 0..3 {
            // Presses of the game's come before ours: on its start screen, on its own rows.
            assert_eq!(first.step(true, true, now, || None), (Look::Games, None));
            assert_eq!(first.step(true, true, now, || unreachable!()), (Look::Games, None), "held on");
            assert_eq!(first.step(false, false, now, || unreachable!()), (Look::Games, None));
            assert_eq!(first.step(true, true, now, || Some(Entry::Achievements)), (Look::Ours, Some(Entry::Achievements)));
            assert_eq!(first.step(false, false, now, || unreachable!()), (Look::Games, None));
        }
    }

    #[test]
    fn the_tequila_menu_opens_every_time_and_no_press_gets_past_it() {
        let begin = Instant::now();
        let mut first = First::NEW;
        for round in 0..2 {
            let at = |ms: u64| begin + Duration::from_millis(round * 10_000 + ms);
            assert_eq!(first.step(true, true, at(0), || Some(Entry::DarnerMenu)), (Look::Ours, None));
            assert_eq!(first.step(false, true, at(16), || unreachable!()), (Look::Ours, None));
            assert_eq!(first.step(false, false, at(32), || unreachable!()), (Look::Menu, None));
            assert_eq!(first.step(false, false, at(160), || unreachable!()), (Look::Games, None));
            // Pressed again while the game leaves its menu.
            assert_eq!(first.step(true, true, at(176), || Some(Entry::DarnerMenu)), (Look::Ours, None));
            assert_eq!(first.step(false, false, at(192), || unreachable!()), (Look::Games, None));
            assert_eq!(first.step(true, true, at(208), || None), (Look::Games, None));
            assert_eq!(first.step(false, false, at(600), || unreachable!()), (Look::Games, Some(Entry::DarnerMenu)));
        }
    }

    #[test]
    fn a_press_in_the_middle_of_a_move_goes_where_the_move_goes() {
        for (from, to) in [(SETTINGS, TROPHY), (TROPHY, SETTINGS), (TEQUILA, SETTINGS), (PLAY, TEQUILA)] {
            assert_eq!(chosen(Some(from), to, &[to]), Some(to));
            assert_eq!(chosen(None, to, &[to]), Some(to));
            // The path is ahead of the flags, or the flags of the path.
            assert_eq!(chosen(Some(from), to, &[from]), Some(to));
            assert_eq!(chosen(Some(from), to, &[]), Some(to));
            assert_eq!(chosen(Some(from), to, &[from, to]), Some(to));
            assert_eq!(chosen(Some(from), from, &[to]), Some(to));
            assert_eq!(chosen(Some(from), from, &[from, to]), Some(to));
            // The focus is elsewhere, or nothing tells which is the newer.
            assert_eq!(chosen(Some(to), to, &[]), None);
            assert_eq!(chosen(None, to, &[from]), None);
        }
    }

    /// A pause menu in memory of ours, as far as a press looks at it.
    struct Page {
        /// Where the program would be; nothing is read there.
        base: usize,
        scene: Scene,
        blocks: Vec<*mut [u64; 64]>,
        path: usize,
        flags: Vec<usize>,
    }

    impl Drop for Page {
        fn drop(&mut self) {
            // SAFETY: each is from `Box::into_raw`, and freed once.
            self.blocks.iter().for_each(|&block| drop(unsafe { Box::from_raw(block) }));
        }
    }

    fn put<T>(at: usize, offset: usize, value: T) {
        // SAFETY: within a block of a `Page`, which nothing else refers to.
        unsafe { ((at + offset) as *mut T).write_unaligned(value) }
    }

    impl Page {
        fn new() -> Self {
            let base = 0x1_4000_0000;
            let mut blocks = Vec::new();
            let mut block = || {
                let block = Box::into_raw(Box::new([0u64; 64]));
                blocks.push(block);
                block as usize
            };
            let [host, panel, group, set, groups, path, children] = std::array::from_fn(|_| block());
            put(host, 0x188, LANDING);
            put(panel, 0, base + LIST);
            put(panel, 0x134, PANEL_ID);
            put(panel, 0x78, set);
            put(panel, 0x16C, 4u32);
            put(panel, 0x170, children);
            put(set, 0, groups);
            put(set, 8, 1u16);
            put(groups, 0, group);
            put(group, 0, base + GROUP);
            put(group, 0x78, path);
            put(group, 0x80, 11usize);
            PATH_PREFIX.iter().enumerate().for_each(|(i, &id)| put(path, i * 4, id));
            let mut flags = Vec::new();
            let mut rows = Vec::new();
            for (index, label) in [0x1234, ACH_LABEL, MENU_LABEL, SETTINGS_LABEL].into_iter().enumerate() {
                let [node, text, set, array, behaviour] = std::array::from_fn(|_| block());
                put(children, index * 8, node);
                put(node, 0, base + BUTTON);
                put(node, 0x78, set);
                put(node, 0x134, 100 + index as u32);
                put(text, 0, base + TEXT_WIDGET);
                put(text, 0x198, label);
                put(set, 0, array);
                put(set, 8, 1u16);
                put(array, 0, behaviour);
                put(behaviour, 0, base + FOCUSABLE);
                flags.push(behaviour + 0x40);
                rows.push(Row { index, label, node, text, focus: vec![FocusRef { owner: node, owner_kind: BUTTON, set, index: 0, behaviour }], actions: Vec::new() });
            }
            Self { base, scene: Scene { host, panel, count: 4, group, rows, agreed: None }, blocks, path, flags }
        }

        fn path(&self, row: usize) {
            put(self.path, 40, 100 + row as u32);
        }

        fn flag(&self, row: usize) {
            self.flags.iter().enumerate().for_each(|(i, &at)| put(at, 0, u8::from(i == row)));
        }

        /// The frame begins, and a press with it.
        fn press(&mut self) -> Result<Entry, &'static str> {
            note_selection(self.base, &mut self.scene);
            entry_in(self.base, &self.scene)
        }
    }

    #[test]
    fn a_press_on_the_page_is_ours_on_our_rows_and_the_games_on_settings() {
        let says = [(PLAY, Err("not our row")), (TROPHY, Ok(Entry::Achievements)), (TEQUILA, Ok(Entry::DarnerMenu)), (SETTINGS, Err("not our row"))];
        for path_first in [true, false] {
            for (from, at_from) in says {
                for (to, at_to) in says.into_iter().filter(|&(to, _)| to != from) {
                    let mut page = Page::new();
                    page.path(from);
                    page.flag(from);
                    assert_eq!(page.press(), at_from);
                    if path_first { page.path(to) } else { page.flag(to) }
                    assert_eq!(page.press(), at_to, "{from} to {to}, the path first: {path_first}");
                    if path_first { page.flag(to) } else { page.path(to) }
                    assert_eq!(page.press(), at_to);
                    assert_eq!(page.scene.agreed, Some(to));
                }
            }
        }
    }

    #[test]
    fn a_press_beside_the_sidebar_or_on_another_page_is_the_games() {
        let mut page = Page::new();
        page.path(TROPHY);
        page.flag(TROPHY);
        assert_eq!(page.press(), Ok(Entry::Achievements));
        page.flag(usize::MAX);
        assert_eq!(page.press(), Err("focus differs"));
        page.flag(TROPHY);
        put(page.scene.group, 0x80, 10usize);
        assert_eq!(page.press(), Err("selection unreadable"));
        put(page.scene.host, 0x188, 0u32);
        assert_eq!(page.press(), Err("not the landing page"));
    }

    #[test]
    fn a_rows_actions_are_the_behaviours_that_do_something() {
        let base = 0x10_0000;
        let (acts, acts2, focus) = ([(base + native_exit::BUTTON_ACTION) as u64], [(base + native_exit::BUTTON_ACTION) as u64], [(base + FOCUSABLE) as u64]);
        let (acts, acts2, focus) = (acts.as_ptr() as usize, acts2.as_ptr() as usize, focus.as_ptr() as usize);
        let of = |behaviours: &[usize]| {
            let set = [behaviours.as_ptr() as usize, behaviours.len()];
            let mut node = [0usize; 16];
            node[0x78 / 8] = set.as_ptr() as usize;
            own_actions(base, &[(node.as_ptr() as usize, BUTTON)])
        };
        assert_eq!(of(&[focus, acts]), vec![acts]);
        assert_eq!(of(&[focus]), Vec::<usize>::new());
        assert_eq!(of(&[acts, acts2]), vec![acts, acts2]);
    }

    #[test]
    fn exit_game_is_there_unless_switched_off() {
        let exit_on = |v| crate::engine::exit_game::exit_wanted_for(v, false);
        assert_eq!([Some("0"), Some("0 "), Some(" OFF"), Some("false")].map(exit_on), [false; 4]);
        assert_eq!([None, Some(""), Some("1"), Some("on")].map(exit_on), [true; 4]);
        assert!(!crate::engine::exit_game::exit_wanted_for(None, true));
        assert!(crate::engine::exit_game::exit_wanted_for(Some("1"), true));
        assert!(wanted_labels(false, true, false).is_empty());
    }

    #[test]
    fn exit_game_is_the_last_row_behind_every_mods() {
        assert_eq!(wanted_labels(false, true, true), [EXIT_LABEL]);
        assert_eq!(wanted_labels(true, true, true), [ACH_LABEL, MENU_LABEL, EXIT_LABEL]);
        assert_eq!(wanted_labels(true, false, false), [MENU_LABEL]);
        // Map, Game, Store, Help, Photo Studio, Settings, Wardrobe Studio, VISF Settings.
        let (settings, count) = (5, 8);
        assert_eq!(place(EXIT_LABEL, settings, count), 8);
        assert_eq!([ACH_LABEL, MENU_LABEL].map(|label| place(label, settings, count)), [5; 2]);
    }

    #[test]
    fn a_press_on_exit_game_only_asks_and_the_game_does_not_get_it() {
        let mut page = Page::new();
        put(page.scene.rows[PLAY].text, 0x198, EXIT_LABEL);
        page.scene.rows[PLAY].label = EXIT_LABEL;
        page.path(PLAY);
        page.flag(PLAY);
        assert_eq!(page.press(), Ok(Entry::ExitGame));
        let mut first = First::NEW;
        let now = Instant::now();
        assert_eq!(first.step(true, true, now, || Some(Entry::ExitGame)), (Look::Ours, Some(Entry::ExitGame)));
        assert_eq!(first.step(true, true, now, || unreachable!()), (Look::Games, None));
    }

    #[test]
    fn a_mods_row_without_a_focus_of_its_own_does_not_stop_ours() {
        let mut page = Page::new();
        page.scene.rows[PLAY].focus.clear();
        page.path(TROPHY);
        page.flag(TROPHY);
        assert_eq!(page.press(), Ok(Entry::Achievements));
    }

    #[test]
    fn a_row_that_came_since_has_the_page_read_again() {
        let page = Page::new();
        assert!(unchanged(page.base, &page.scene));
        put(page.scene.panel, 0x16C, 5u32);
        assert!(!unchanged(page.base, &page.scene));
    }

    #[test]
    fn the_games_settings_row_is_told_from_a_mods_copy_of_it() {
        let mut page = Page::new();
        assert_eq!(settings_row(&page.scene.rows).map(|r| r.index), Some(SETTINGS));
        page.scene.rows[PLAY].label = SETTINGS_LABEL;
        assert!(settings_row(&page.scene.rows).is_none(), "neither has the id");
        put(page.scene.rows[SETTINGS].node, 0x134, SETTINGS_ID);
        assert_eq!(settings_row(&page.scene.rows).map(|r| r.index), Some(SETTINGS));
    }

    #[test]
    fn a_mods_text_lookup_stays_behind_ours() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
        // SAFETY: a page of the test's own, kept until the process ends.
        let at = unsafe { VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
        assert_ne!(at, 0);
        put(at, 0, 0xE9u8);
        put(at, 1, 0x100i32 - 5);
        put(at, 0x100, 0xC3u8);
        // SAFETY: the test's own code, which no thread runs.
        unsafe { hook_text(at) }.unwrap();
        assert_eq!(ORIGINAL_TEXT.load(O), at + 0x100);
        assert_eq!(read::<1>(at), Some([0xE9]));
        assert_ne!(read::<4>(at + 1), Some((0x100i32 - 5).to_le_bytes()));
        assert!(code_or_jump(at, "56 57"), "a jump is called through");
        assert!(!code_or_jump(at + 0x100, "56 57"));
    }
}
