//! The game's own photos: Photo Mode's, which the console's system took for it, and those of the phone, whose rows its readers have to find.
//!
//! **Photo Mode** asks the system for a screenshot, through an object of the console's (`system/services.rs`). Ours answers that one method: the next
//! picture of the window goes to `Pictures\Grand Theft Auto VI` ([`folder`]), also with HDR on. From Tequila's `larp-hle/src/modules/display.rs` (GPL-3.0-or-later).
//!
//! **The phone**: a finished photo comes back from the card with its rows at the distance a copy of the card's can write (a multiple of 256 bytes). The
//! three readers of such a picture (the export, the whole JPEG and the cut one) work with rows that have nothing between them. Where the two differ they
//! walked the wrong rows, and the photo was black or slanted. After a reader's own beginning the distances are set to those of the rows as they
//! lie; only for a picture whose rows were written here, and only if they are as many as the reader counts. `LARP_PHOTO_LAYOUT=0` leaves that out.
//! From VODKA 0.8.1 (GPL-3.0-or-later), by way of Tequila's `apps/larp/src/copyback.rs`.
use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};

use windows_sys::Win32::System::SystemInformation::GetLocalTime;

use crate::render::read_back::rows_in;
use crate::screenshot;

/// Where the game's program begins; nothing before [`install`].
static BASE: AtomicUsize = AtomicUsize::new(0);

/// What sets up a reader's layout (its object, the picture's description), and the three calls of it.
const LAYOUT: usize = 0x1F7_A220;
const READERS: [(usize, [u8; 5]); 3] =
    [(0x249_ABBA, [0xE8, 0x61, 0xF6, 0xAD, 0xFF]), (0x249_C28C, [0xE8, 0x8F, 0xDF, 0xAD, 0xFF]), (0x249_C75B, [0xE8, 0xC0, 0xDA, 0xAD, 0xFF])];

/// Before any code of the game's runs. If one of the calls is another than it should be, all three stay as they are.
///
/// # Safety
/// `base` is where the program of this build is mapped.
pub(crate) unsafe fn install(base: usize) {
    BASE.store(base, Release);
    let set = std::env::var("LARP_PHOTO_LAYOUT").ok();
    if !wanted(set.as_deref()) {
        tracing::info!("photos: the phone's readers keep their own rows (LARP_PHOTO_LAYOUT)");
        return;
    }
    // SAFETY: inside the program's code, by contract.
    let there = |&(rva, old): &(usize, [u8; 5])| unsafe { ((base + rva) as *const [u8; 5]).read_unaligned() } == old;
    if !READERS.iter().all(there) {
        tracing::warn!("photos: the phone's readers are not where they should be, and keep their own rows");
        return;
    }
    for (rva, old) in &READERS {
        // SAFETY: a call that was just compared; ours has the signature of what it called, and calls that itself.
        if let Err(e) = unsafe { larp_loader::call_site(base + rva, old, begin_reader as *const () as usize) } {
            tracing::warn!("photos: a reader of the phone's at +{rva:x} keeps its own rows: {e}");
        }
    }
}

fn wanted(set: Option<&str>) -> bool {
    !set.is_some_and(|set| ["0", "off", "false", "no"].iter().any(|no| set.trim().eq_ignore_ascii_case(no)))
}

// ---- The phone's photos ------------------------------------------------------------------------------------------------------------------

/// Rows the card was told to write for the processor: where, how far apart, how many. The latest ones.
static ROWS: Mutex<VecDeque<(usize, u32, u32)>> = Mutex::new(VecDeque::new());
const KEPT: usize = 256;

/// The renderer copies a picture for one of the engine's readers to `address`.
pub(crate) fn rows_go_to(address: u64, pitch: u32, rows: u32) {
    let mut all = ROWS.lock().unwrap_or_else(PoisonError::into_inner);
    let address = address as usize;
    all.retain(|known| known.0 != address);
    if all.len() == KEPT {
        all.pop_front();
    }
    all.push_back((address, pitch, rows));
}

fn rows_at(address: usize) -> Option<(u32, u32)> {
    let all = ROWS.lock().unwrap_or_else(PoisonError::into_inner);
    all.iter().find(|known| known.0 == address).map(|&(_, pitch, rows)| (pitch, rows))
}

unsafe extern "system" fn begin_reader(layout: usize, desc: usize) -> usize {
    // SAFETY: the engine's function, which this call went to, and its own arguments.
    unsafe {
        let engines: unsafe extern "system" fn(usize, usize) -> usize = std::mem::transmute(BASE.load(Acquire) + LAYOUT);
        let answer = engines(layout, desc);
        as_they_lie(layout, desc);
        answer
    }
}

/// Sets the distances of a reader's rows and slices to those of the rows as they lie.
///
/// # Safety
/// `layout` is the reader's layout, begun, and `desc` the description of the item it reads (eight bytes into the item), or null.
unsafe fn as_they_lie(layout: usize, desc: usize) {
    if layout == 0 || desc <= 8 {
        return;
    }
    // SAFETY: by contract. The item is read from the rows in the memory of its own only as long as that is there. (They begin behind the memory's
    // beginning, on their own step: the two addresses are seldom the same.)
    unsafe {
        let at = ((desc + 0x10) as *const usize).read_unaligned();
        let own = ((desc + 0x48) as *const usize).read_unaligned();
        if at == 0 || rows_in(own) != Some(at) {
            return;
        }
        let own = |offset: usize| ((layout + offset) as *const u32).read_unaligned();
        let Some([row, slice]) = rows_at(at).and_then(|lie| distances([own(0x18), own(0x20)], lie)) else { return };
        for offset in [0x08, 0x18] {
            ((layout + offset) as *mut [u32; 2]).write_unaligned([row, slice]);
        }
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::info!("photos: a picture is read with its rows {row} bytes apart"));
    }
}

/// The distances for a reader that counts `pitch` and `rows`, if the rows lie further apart and are as many.
fn distances([pitch, rows]: [u32; 2], (lie, there): (u32, u32)) -> Option<[u32; 2]> {
    (lie > pitch && rows == there && rows > 0).then(|| lie.checked_mul(rows).map(|slice| [lie, slice])).flatten()
}

// ---- Photo Mode --------------------------------------------------------------------------------------------------------------------------

type Guid = [u32; 4];
/// The system's part for screenshots and clips, and its methods as the game knows them.
const CAPTURE: [Guid; 2] = [[0xA4F1_AEE2, 0x4485_4BF1, 0xC2A7_08B0, 0x27AC_526D], [0x22E6_72D7, 0x406C_B4E3, 0x0D8F_50BD, 0x9E6F_2325]];

/// An object of the system's as the game calls it: its first word leads to its methods. It is always there, so counting who has it is nothing.
#[repr(C)]
struct Object {
    methods: &'static [Method; METHODS],
}
const METHODS: usize = 14;
type Method = extern "system" fn(*const Object, *const c_void, *mut c_void) -> i32;

const NOT_THERE: i32 = 0x8007_0032_u32 as i32;
const BAD_ARGUMENT: i32 = 0x8007_0057_u32 as i32;

extern "system" fn counted(_: *const Object, _: *const c_void, _: *mut c_void) -> i32 {
    1
}
extern "system" fn not_there(_: *const Object, _: *const c_void, _: *mut c_void) -> i32 {
    NOT_THERE
}

static OBJECT: Object = Object {
    methods: &{
        let mut methods: [Method; METHODS] = [not_there; METHODS];
        methods[1] = counted;
        methods[2] = counted;
        methods[5] = take; // 0x28
        methods
    },
};

/// The game asks the system for an object by two identifiers: ours, if it is the one for screenshots.
pub(crate) fn service(provider: usize, interface: usize) -> Option<usize> {
    let base = BASE.load(Acquire);
    if base == 0 {
        return None;
    }
    // (They stand in the program. Something else in these two is not looked at.)
    // SAFETY: a mapped program's header; then sixteen bytes inside that program.
    unsafe {
        let head = base + ((base + 0x3C) as *const u32).read_unaligned() as usize;
        let size = ((head + 0x50) as *const u32).read_unaligned() as usize;
        let read = |at: usize| (at >= base && at + 16 <= base + size).then(|| (at as *const Guid).read_unaligned());
        ([read(provider)?, read(interface)?] == CAPTURE).then_some(&raw const OBJECT as usize)
    }
}

/// `XAppCaptureTakeScreenshotResult`: the picture's name, and which kinds there are of it (1: an ordinary one).
#[repr(C)]
#[derive(Clone, Copy)]
struct Taken {
    name: [u8; 250],
    kinds: u16,
}

impl Taken {
    fn new(of: &str) -> Taken {
        let mut name = [0; 250];
        let bytes = &of.as_bytes()[..of.len().min(249)];
        name[..bytes.len()].copy_from_slice(bytes);
        Taken { name, kinds: 1 }
    }
}

extern "system" fn take(_: *const Object, _user: *const c_void, result: *mut c_void) -> i32 {
    if result.is_null() {
        return BAD_ARGUMENT;
    }
    let (name, path) = next();
    screenshot::photo(path);
    // SAFETY: the game's room for the answer.
    unsafe { result.cast::<Taken>().write_unaligned(Taken::new(&name)) };
    0
}

/// The name of a photo taken now, and its file among the player's pictures of this game.
pub(crate) fn next() -> (String, PathBuf) {
    // SAFETY: plain numbers, filled in by a plain question.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    let name = format!("{:04}-{:02}-{:02}_{:02}-{:02}-{:02}-{:03}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds);
    let path = folder().join(format!("{name}.png"));
    (name, path)
}

/// `pictures` in the folder a host launcher named (`larp_core::user_dir`), else `Pictures\Grand Theft Auto VI`, wherever Windows has the pictures.
fn folder() -> PathBuf {
    folder_in(larp_core::user_dir::folder("pictures"))
}

fn folder_in(named: Option<PathBuf>) -> PathBuf {
    if let Some(named) = named {
        return named;
    }
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Pictures, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    // SAFETY: a question; the answer is copied and given back.
    let pictures = unsafe {
        SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None).ok().and_then(|raw| {
            let path = raw.to_string().ok().map(PathBuf::from);
            CoTaskMemFree(Some(raw.0.cast()));
            path
        })
    };
    let own = || Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join("Pictures"));
    pictures.or_else(own).unwrap_or_else(|| PathBuf::from(".")).join("Grand Theft Auto VI")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_identifiers_are_the_ones_the_game_uses() {
        let bytes = |guid: Guid| guid.map(u32::to_le_bytes).concat();
        let of = |a: u32, b: u16, c: u16, d: [u8; 8]| [&a.to_le_bytes()[..], &b.to_le_bytes(), &c.to_le_bytes(), &d].concat();
        assert_eq!(bytes(CAPTURE[0]), of(0xa4f1_aee2, 0x4bf1, 0x4485, [0xb0, 0x08, 0xa7, 0xc2, 0x6d, 0x52, 0xac, 0x27]));
        assert_eq!(bytes(CAPTURE[1]), of(0x22e6_72d7, 0xb4e3, 0x406c, [0xbd, 0x50, 0x8f, 0x0d, 0x25, 0x23, 0x6f, 0x9e]));
    }

    #[test]
    fn a_photos_answer_has_its_name_and_its_kind() {
        assert_eq!(size_of::<Taken>(), 252);
        let taken = Taken::new("2026-12-22_12-34-56-789");
        assert_eq!((&taken.name[..24], taken.kinds), (&b"2026-12-22_12-34-56-789\0"[..], 1));
        let long = Taken::new(&"x".repeat(300));
        assert_eq!((long.name[248], long.name[249]), (b'x', 0));
        assert!(folder_in(None).ends_with("Grand Theft Auto VI"));
        assert_eq!(folder_in(Some("own".into())), PathBuf::from("own"));
        // What is not theirs gets no answer.
        assert_eq!(take(&OBJECT, std::ptr::null(), std::ptr::null_mut()), BAD_ARGUMENT);
        assert_eq!((OBJECT.methods[3])(&OBJECT, std::ptr::null(), std::ptr::null_mut()), NOT_THERE);
    }

    #[test]
    fn a_reader_gets_the_rows_as_they_lie() {
        assert_eq!(distances([3456, 536], (3584, 536)), Some([3584, 3584 * 536]));
        for (own, lie) in [([3584, 536], (3584, 536)), ([3456, 536], (3584, 535)), ([3456, 0], (3584, 0)), ([1, 2], (u32::MAX, 2))] {
            assert_eq!(distances(own, lie), None);
        }
        let mut layout = [0u32; 9];
        (layout[6], layout[8]) = (3456, 536);
        // The item: what it is read from at +0x18, its copy at +0x50.
        let mut item = [0usize; 11];
        let read = |layout: &mut [u32; 9], item: &[usize; 11]| {
            // SAFETY: both are as large as what is looked at.
            unsafe { as_they_lie(layout.as_mut_ptr() as usize, item.as_ptr() as usize + 8) };
            [layout[2], layout[3], layout[6], layout[7]]
        };
        (item[3], item[10]) = (0x7654_3000, 0x7654_3000);
        assert_eq!(read(&mut layout, &item), [0, 0, 3456, 0], "nobody wrote rows there");
        rows_go_to(0x7654_3000, 3584, 536);
        item[10] = 0;
        assert_eq!(read(&mut layout, &item), [0, 0, 3456, 0], "its copy is gone");
        item[10] = item[3];
        assert_eq!(read(&mut layout, &item), [3584, 3584 * 536, 3584, 3584 * 536]);
        // The engine's memory begins on 16 bytes, the rows in it on 512.
        for before in [16, 0x130, 496] {
            (layout[6], item[10]) = (3456, item[3] - before);
            assert_eq!(read(&mut layout, &item), [3584, 3584 * 536, 3584, 3584 * 536], "{before} bytes before the rows");
        }
        // Memory of another item's: its rows are elsewhere.
        for other in [item[3] - 512, item[3] + 16, usize::MAX] {
            ([layout[2], layout[3], layout[6], layout[7]], item[10]) = ([0, 0, 3456, 0], other);
            assert_eq!(read(&mut layout, &item), [0, 0, 3456, 0], "{other:#x}");
        }
        for off in ["0", " off ", "FALSE", "no"] {
            assert!(!wanted(Some(off)));
        }
        assert!(wanted(None) && wanted(Some("")) && wanted(Some("1")));
    }

    #[test]
    fn the_calls_lead_where_they_should() {
        for (rva, old) in READERS {
            let by = i32::from_le_bytes(old[1..].try_into().unwrap()) as isize;
            assert_eq!((rva + 5).checked_add_signed(by), Some(LAYOUT));
        }
    }
}
