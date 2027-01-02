//! The game's files (docs/PC_SYSTEM.md, "Files"): where its drives are on this machine, how a file is opened and read, and what lies where in a
//! packed one.
//!
//! The engine keeps every file open it has once opened, and knows it by an object ([`GameFile`]) that is made here. A packed file is cut into
//! blocks, each packed for itself; a table at its beginning says where they are.
//!
//! Reads past Windows' copy in memory ([`File::from_drive`]) are from Darner 6c3248b9 (GPL-3.0-or-later).

mod dgtex;

use std::collections::HashMap;
use std::ffi::{CStr, c_char};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_HANDLE_EOF, GENERIC_READ, GetLastError, HANDLE, INVALID_HANDLE_VALUE, SetLastError};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_FLAG_NO_BUFFERING, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileAttributesW,
    GetFileInformationByHandle, INVALID_FILE_ATTRIBUTES, OPEN_EXISTING, ReadFile,
};
use windows_sys::Win32::System::IO::OVERLAPPED;
use windows_sys::Win32::System::Threading::SetEvent;

use super::imports::Ours;
use super::reads::{self, Packing, Read, Source};

/// What the engine calls a drive, and the folder in its place.
pub(super) struct Drive {
    letter: u8,
    folder: Vec<u16>,
}

impl Drive {
    pub(super) fn new(letter: u8, folder: &Path) -> Drive {
        let mut folder: Vec<u16> = folder.as_os_str().encode_wide().collect();
        while folder.last().is_some_and(|&end| end == u16::from(b'\\') || end == u16::from(b'/')) {
            folder.pop();
        }
        Drive { letter: letter.to_ascii_lowercase(), folder }
    }
}

/// The game's files, its temporary files and the player's persistent local storage. These letters belong only to the game.
static DRIVES: OnceLock<[Drive; 3]> = OnceLock::new();
pub(super) const STORAGE: &str = r"R:\";

fn mounts(folder: &Path, temporary: &Path, storage: &Path) -> [Drive; 3] {
    // Startup has made these folders. Their absolute, verbatim Windows names also work beyond MAX_PATH.
    let mount = |letter, folder: &Path| match folder.canonicalize() {
        Ok(root) => Drive::new(letter, &root),
        Err(why) => {
            tracing::warn!("files: cannot resolve {}, using it as given: {why}", folder.display());
            Drive::new(letter, folder)
        }
    };
    [mount(b'g', folder), mount(b't', temporary), mount(STORAGE.as_bytes()[0], storage)]
}

/// How many words the engine has room for in a path, with its end.
const ROOM: usize = 256;

/// `path` without a leading `\\?\`, for telling which of the engine's drives it is on.
fn bare(path: &str) -> &str {
    match path.as_bytes() {
        [b'\\' | b'/', b'\\' | b'/', b'?', b'\\' | b'/', ..] => &path[4..],
        _ => path,
    }
}

/// A path of the engine's in the way the console spells it.
fn spelled(path: &str) -> String {
    // (`xg:` and `xd:` are `g:` and `d:`.)
    let rest = bare(path);
    let other = rest.get(..3).is_some_and(|start| start.eq_ignore_ascii_case("xg:") || start.eq_ignore_ascii_case("xd:"));
    if other {
        let drive = rest.as_bytes()[1].to_ascii_lowercase() as char;
        format!("{drive}{}", rest[2..].replace('/', "\\"))
    } else {
        path.replace('/', "\\")
    }
}

/// The rebuilt packed files of `mods\rpf`, by their lower-case place on `g:`.
type Rebuilt = HashMap<String, PathBuf>;

/// The file in `mods\rpf` that is read in place of the engine's `path`. The folders are listed once: with nothing in them, asking costs nothing.
/// `LARP_MODS_RPF=0`, `LARP_NO_MODS=1` or `all-off.txt` turn them off.
fn rebuilt(path: &str) -> Option<&'static Path> {
    static FOUND: OnceLock<Rebuilt> = OnceLock::new();
    let found = FOUND.get_or_init(|| {
        let off = rebuilt_off(larp_modman::env_off(), std::env::var("LARP_MODS_RPF").ok().as_deref());
        let exe = std::env::current_exe().ok().filter(|_| !off);
        exe.as_deref()
            .and_then(Path::parent)
            .map(all_rebuilt)
            .unwrap_or_default()
    });
    if found.is_empty() {
        return None;
    }
    found.get(&place(path)?).map(PathBuf::as_path)
}

/// Whether `LARP_NO_MODS` or `LARP_MODS_RPF` (`rpf`) turns the rebuilt files off.
fn rebuilt_off(no_mods: bool, rpf: Option<&str>) -> bool {
    no_mods || rpf.is_some_and(|value| value.trim() == "0")
}

/// The place of `path` on `g:`, in small letters. Nothing: it is elsewhere, or could lead out of a folder.
fn place(path: &str) -> Option<String> {
    let spelled = spelled(path);
    let (drive, rel) = bare(&spelled).split_at_checked(3)?;
    let p: Vec<_> = rel.split('\\').filter(|&s| s != ".").collect();
    let inside = drive.eq_ignore_ascii_case(r"g:\")
        && !rel.contains([':', '\0'])
        && !p.is_empty()
        && !p.iter().any(|&s| s.is_empty() || s == "..");
    inside.then(|| p.join("\\").to_lowercase())
}

/// What lies in the `mods\rpf` folders for the program in the folder `program`: Tequila's folder, or `native` in it.
fn all_rebuilt(program: &Path) -> Rebuilt {
    let native = program
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("native"));
    let root = native
        .then(|| program.parent())
        .flatten()
        .unwrap_or(program);
    let mods = [root.join("mods"), root.join("native").join("mods")];
    let mut found = Rebuilt::new();
    if !mods.iter().any(|dir| larp_modman::is_all_off(dir)) {
        // (Where both have a file, the first one's counts.)
        for dir in &mods {
            list_rebuilt(&dir.join("rpf"), "", &mut found);
        }
    }
    found
}

fn list_rebuilt(dir: &Path, under: &str, found: &mut Rebuilt) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = format!(
            "{under}{}",
            entry.file_name().to_string_lossy().to_lowercase()
        );
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            if under.is_empty() && larp_modman::is_disabled_dir(&name) {
                continue;
            }
            list_rebuilt(&path, &format!("{name}\\"), found);
        } else if (name.ends_with(".rpf") || name.ends_with(".ttpf")) && path.is_file() {
            found.entry(name).or_insert(path);
        }
    }
}

/// Resolve a drive exactly once, at the call to Windows. The engine appends '*' to the gallery root *after* widening it (+5BB757F).
/// Expanding the root any earlier can exhaust either of its 256-character buffers before FindFirstFileW sees the search.
fn mapped(drives: &[Drive], path: &[u16]) -> Option<Vec<u16>> {
    const SLASH: u16 = b'\\' as u16;
    const Q: u16 = b'?' as u16;
    const DOT: u16 = b'.' as u16;
    let bare = match path {
        [SLASH, Q, Q, SLASH, rest @ ..] | [SLASH, SLASH, Q, SLASH, rest @ ..] | [SLASH, Q, SLASH, rest @ ..] => rest,
        _ => path,
    };
    let [letter, colon, tail @ ..] = bare else { return None };
    if *colon != u16::from(b':') {
        return None;
    }
    let letter = u8::try_from(*letter).ok()?.to_ascii_lowercase();
    let drive = drives.iter().find(|drive| drive.letter == letter)?;
    let root = drive.folder.len();
    let mut out = Vec::with_capacity(root + tail.len() + 2);
    out.extend_from_slice(&drive.folder);
    // Verbatim paths need normalized separators. A parent at the root stays on the same virtual drive.
    let separator = |&c: &u16| c == SLASH || c == u16::from(b'/');
    for part in tail.split(separator) {
        match part {
            [] | [DOT] => {}
            [DOT, DOT] => out.truncate(root + out[root..].iter().rposition(|&c| c == SLASH).unwrap_or(0)),
            _ => {
                out.push(SLASH);
                out.extend_from_slice(part);
            }
        }
    }
    if out.len() == root || tail.last().is_some_and(separator) {
        out.push(SLASH);
    }
    Some(out)
}

fn real(drives: &[Drive], spelled: &str) -> Vec<u16> {
    let path: Vec<_> = spelled.encode_utf16().collect();
    mapped(drives, &path).unwrap_or(path)
}

/// A wide Windows import gets the engine's own pointer unless the path is on one of its drives.
///
/// # Safety
/// The path is null or NUL-terminated, and remains valid throughout the call.
pub(super) unsafe fn with_path<T>(path: *const u16, call: impl FnOnce(*const u16) -> T) -> T {
    if path.is_null() {
        return call(path);
    }
    // SAFETY: by contract.
    let name = unsafe { std::slice::from_raw_parts(path, (0..).take_while(|&i| *path.add(i) != 0).count()) };
    let Some(mut host) = mapped(drives(), name) else { return call(path) };
    host.push(0);
    let result = call(host.as_ptr());
    // SAFETY: keep the file call's last error across the release of its temporary name.
    unsafe {
        let error = GetLastError();
        drop(host);
        SetLastError(error);
    }
    result
}

fn drives() -> &'static [Drive] {
    DRIVES.get().map_or(&[], |drives| drives)
}

// Darner 4fa35c6 (GPL-3.0-or-later).
/// A file that is open for reading at any place, by any number of threads at once.
pub(super) struct File {
    /// Handles nobody reads with just now. They are not for overlapped reads, so that the reading thread itself waits for the drive: with an
    /// overlapped one Windows leaves that to threads of its own if it has not got the bytes in memory, and on a busy processor such a read took five
    /// times as long. Keep the two priority classes separate because the rank belongs to the handle.
    /// (With one such handle Windows makes one read wait for the other, so there are as many as there were reads at once.)
    free: [Mutex<Vec<Handle>>; 2],
    ahead: super::ahead::Ahead,
    textures: OnceLock<&'static dgtex::View>,
    /// What mods lay over its bytes ([`crate::mods::overlays`]).
    pub(super) overlay: Option<crate::mods::overlays::Patches>,
    /// Where it is, for Windows; it ends with a nought.
    path: Box<[u16]>,
    /// As the engine spells it, in small letters.
    pub(super) name: Box<str>,
    pub(super) storage_view: OnceLock<Option<usize>>,
    pub(super) bytes: u64,
    /// When it was last written.
    pub(super) time: u64,
}

/// A handle of our own.
struct Handle(HANDLE);
// SAFETY: Windows' handle, which any thread may use.
unsafe impl Send for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: its own.
        unsafe { CloseHandle(self.0) };
    }
}

impl File {
    /// Where it is, for Windows; it ends with a nought.
    pub(super) fn host_path(&self) -> &[u16] {
        &self.path
    }

    /// `path` ends with a nought.
    pub(super) fn open(path: &[u16], name: &str) -> io::Result<File> {
        let handle = Self::opened(path, 0)?;
        let (bytes, time) = Self::about(&handle)?;
        Ok(File {
            free: [Mutex::new(vec![handle]), Mutex::default()],
            ahead: Default::default(),
            textures: OnceLock::new(),
            overlay: None,
            path: path.into(),
            name: name.to_lowercase().into(),
            storage_view: OnceLock::new(),
            bytes,
            time,
        })
    }

    /// How many bytes it has, and when it was last written.
    fn about(handle: &Handle) -> io::Result<(u64, u64)> {
        // SAFETY: a structure of numbers.
        let mut about: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: the file's handle, and room for the answer.
        if unsafe { GetFileInformationByHandle(handle.0, &mut about) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let long = |high: u32, low: u32| u64::from(high) << 32 | u64::from(low);
        Ok((
            long(about.nFileSizeHigh, about.nFileSizeLow),
            long(about.ftLastWriteTime.dwHighDateTime, about.ftLastWriteTime.dwLowDateTime),
        ))
    }

    fn opened(path: &[u16], how: u32) -> io::Result<Handle> {
        assert_eq!(path.last(), Some(&0));
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        // SAFETY: a path with its end.
        let handle = unsafe {
            CreateFileW(path.as_ptr(), GENERIC_READ, share, std::ptr::null(), OPEN_EXISTING, how, std::ptr::null_mut())
        };
        if handle == INVALID_HANDLE_VALUE { Err(io::Error::last_os_error()) } else { Ok(Handle(handle)) }
    }

    /// Opens it once more. A handle for a drive that went stays dead, though the drive is back and has the same letter. (Others may be reading with the
    /// old one just now: it stays open. That is seldom.)
    fn anew(&self) {
        match File::open(&self.path, &self.name) {
            Ok(same) if (same.bytes, same.time) == (self.bytes, self.time) => {
                for (pool, fresh) in self.free.iter().zip(same.free) {
                    *pool.lock().unwrap_or_else(|e| e.into_inner()) = fresh.into_inner().unwrap_or_else(|e| e.into_inner());
                }
                tracing::info!("files: {} is opened anew", self.name);
            }
            Ok(_) => tracing::warn!("files: {} is another file by now", self.name),
            Err(why) => tracing::info!(%why, "files: {} cannot be opened anew yet", self.name),
        }
    }

    /// All of `out`, from the file's byte `at` on. What cannot be read now is tried again for some seconds ([`PAUSES`]).
    pub(super) fn read(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        if let Some(view) = self.textures.get() {
            return view.read(self, at, out);
        }
        self.read_disk(at, out)
    }

    fn read_disk(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        self.read_stock(at, out)?;
        self.lay_over(at, out);
        Ok(())
    }

    /// Every read of the file's bytes ends here or in [`File::from_drive`].
    fn lay_over(&self, at: u64, out: &mut [u8]) {
        if let Some(ranges) = &self.overlay {
            crate::mods::overlays::apply(ranges, at, out);
        }
    }

    fn read_stock(&self, mut at: u64, mut out: &mut [u8]) -> io::Result<()> {
        let mut pauses = PAUSES.into_iter();
        while !out.is_empty() {
            match super::shield::disk(|| self.some(at, out)) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => {
                    out = &mut out[n..];
                    at += n as u64;
                }
                Err(why) => {
                    let Some(pause) = pauses.next().filter(|&pause| pause <= PASSES || is_gone(&why)) else { return Err(why) };
                    if AGAIN.fetch_add(1, Relaxed) == 0 {
                        tracing::warn!(%why, "files: {} at {at:#x} cannot be read just now; it is tried again (counted from here on)", self.name);
                    }
                    super::shield::end();
                    std::thread::sleep(Duration::from_millis(pause));
                    if pause >= ANEW {
                        self.anew();
                        // Retry a missing drive at normal priority.
                        super::quiet::next(true, false);
                    }
                }
            }
        }
        Ok(())
    }

    /// These bytes will be read next.
    pub(super) fn soon(&self, at: u64, bytes: u64) {
        if at < self.bytes && super::ahead::on() {
            let _ = self.with_handle(false, |handle| {
                self.ahead.ask(handle, self.bytes, at, bytes);
                Ok(())
            });
        }
    }

    /// Only the checkout and return take the lock. Drop failed handles so the retry gets a fresh one.
    fn with_handle<T>(&self, low: bool, read: impl FnOnce(HANDLE) -> io::Result<T>) -> io::Result<T> {
        let free = || self.free[usize::from(low)].lock().unwrap_or_else(|e| e.into_inner());
        let idle = free().pop();
        let one = match idle {
            Some(handle) => handle,
            None => {
                let handle = Self::opened(&self.path, 0)?;
                if low {
                    super::quiet::lower(handle.0);
                }
                handle
            }
        };
        let result = read(one.0)?;
        free().push(one);
        Ok(result)
    }

    /// `bytes` of them from `at` on as the drive has them, past what Windows keeps of the file in memory: a copy there that went bad stays bad however
    /// often it is read.
    pub(super) fn from_drive(&self, at: u64, bytes: usize) -> io::Result<FromDrive> {
        let one = Self::opened(&self.path, FILE_FLAG_NO_BUFFERING)?;
        // The path may lead to another file by now, whose bytes are not the ones that were asked for.
        if Self::about(&one)? != (self.bytes, self.time) {
            return Err(io::Error::other("it is another file by now"));
        }
        if at.checked_add(bytes as u64).is_none_or(|end| end > self.bytes) {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let before = (at % SECTOR as u64) as usize;
        let count = (before + bytes).div_ceil(SECTOR);
        let mut sectors = Vec::new();
        sectors.try_reserve_exact(count).map_err(|_| io::ErrorKind::OutOfMemory)?;
        sectors.resize(count, Sector([0; SECTOR]));
        // SAFETY: the sectors, which are bytes.
        let all = unsafe { std::slice::from_raw_parts_mut(sectors.as_mut_ptr().cast::<u8>(), count * SECTOR) };
        let mut had = 0;
        while had < all.len() {
            let n = Self::read_at(one.0, at - before as u64 + had as u64, &mut all[had..])?;
            had += n;
            // (Only the file's end is no whole sector.)
            if n == 0 || !n.is_multiple_of(SECTOR) {
                break;
            }
        }
        if had < before + bytes {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if self.overlay.is_some() {
            self.lay_over(at, &mut all[before..][..bytes]);
        }
        Ok(FromDrive { sectors, before, bytes })
    }

    fn some(&self, at: u64, out: &mut [u8]) -> io::Result<usize> {
        self.with_handle(super::quiet::now(), |handle| {
            if crate::engine::fast_startup::active() && self.name.ends_with("shaders.rpf")
                && crate::engine::fast_startup::shaders::copy(handle, at, out)
            {
                return Ok(out.len());
            }
            Self::read_at(handle, at, out)
        })
    }

    /// `handle` is nobody else's just now, and not for overlapped reads.
    fn read_at(handle: HANDLE, at: u64, out: &mut [u8]) -> io::Result<usize> {
        const MOST: usize = 1 << 30;
        // Only the two offset fields are used with a synchronous file handle.
        let mut place = OVERLAPPED::default();
        place.Anonymous.Anonymous.Offset = at as u32;
        place.Anonymous.Anonymous.OffsetHigh = (at >> 32) as u32;
        let mut n = 0;
        // SAFETY: exclusive handle, opened without FILE_FLAG_OVERLAPPED. The read ends before ReadFile returns.
        if unsafe { ReadFile(handle, out.as_mut_ptr(), out.len().min(MOST) as u32, &mut n, &mut place) } != 0 {
            return Ok(n as usize);
        }
        let why = io::Error::last_os_error();
        if why.raw_os_error() == Some(ERROR_HANDLE_EOF as i32) { Ok(0) } else { Err(why) }
    }
}

/// A read past Windows' memory begins and ends with a sector of the drive, and so does its place in memory. No drive has larger ones.
#[repr(C, align(4096))]
#[derive(Clone, Copy)]
struct Sector([u8; SECTOR]);
const SECTOR: usize = 4096;

/// What [`File::from_drive`] has read.
pub(super) struct FromDrive {
    sectors: Vec<Sector>,
    before: usize,
    bytes: usize,
}

impl std::ops::Deref for FromDrive {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        // SAFETY: the sectors, which are bytes.
        let all = unsafe { std::slice::from_raw_parts(self.sectors.as_ptr().cast::<u8>(), self.sectors.len() * SECTOR) };
        &all[self.before..][..self.bytes]
    }
}

/// How long it waits before it reads again what could not be read, in milliseconds, each time: a drive wakes up, a cable was touched, or Windows had
/// no memory for the read just then (error 1450). The engine takes noughts for data, so one such moment would be a hole in the world, or its end.
const PAUSES: [u64; 7] = [0, 20, 100, 400, 1500, 3000, 5000];
/// Behind a pause as long as this, the file is opened anew as well.
const ANEW: u64 = 400;
/// A longer pause than this is only for a drive that went: it may come back. What a drive cannot read it will not read in five seconds either.
const PASSES: u64 = 1500;

fn is_gone(why: &io::Error) -> bool {
    // (Windows' names: INVALID_HANDLE, NOT_READY, DEV_NOT_EXIST, NETNAME_DELETED, NO_SUCH_DEVICE, FILE_INVALID, IO_DEVICE, DEVICE_NOT_CONNECTED.)
    [6, 21, 55, 64, 433, 1006, 1117, 1167].map(Some).contains(&why.raw_os_error())
}

/// How often that was.
pub(super) static AGAIN: AtomicU64 = AtomicU64::new(0);

/// Whether any `.ttpf` texture pool opened in this session was replaced, overlaid, or extended by a DGTX mod.
static MODDED_TTPF: AtomicBool = AtomicBool::new(false);

pub(crate) fn has_modded_ttpf() -> bool {
    MODDED_TTPF.load(Relaxed)
}

/// Whether loose DGTX files go into `.ttpf` pools, as far as is known before one is opened.
pub(crate) fn has_loose_textures() -> bool {
    dgtex::present()
}

/// A file of the game's, as the engine knows it.
#[repr(C)]
pub(super) struct GameFile {
    file: &'static File,
    /// How many bytes it has, unpacked.
    bytes: u64,
    time: u64,
    /// Where the engine reads next.
    next: u64,
    /// Of a packed one: a word for each block, and one for where the last one ends.
    table: *const u64,
    entries: u32,
    _0: u32,
    /// (The console's handle of one that is not packed: nobody but the engine's reading function had it.)
    handle: HANDLE,
    /// The file's first bytes, or what stands behind a packed one's table: not how it begins.
    mark: [u8; 16],
}

// SAFETY: made once and never changed but for `next`, which is the engine's; the table is there for good.
unsafe impl Send for GameFile {}
unsafe impl Sync for GameFile {}

/// How a packed file begins.
const PACKED: &[u8; 4] = b"RDS5";
/// What is before its table.
const BEFORE: usize = 16;
/// The engine counts places in files by so many bytes, and places in what is unpacked by so many.
const STEP: u64 = 256;
const PART: u64 = 4096;

/// One block of a packed file: where it lies, how many bytes that are, and what they are once unpacked: from which byte of the whole on, how many.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Block {
    place: u64,
    stored: u64,
    first: u64,
    bytes: u64,
    packing: Option<Packing>,
}

impl Block {
    /// The one between two words of the table.
    fn between(word: u64, next: u64) -> Block {
        let place = |word: u64| (word & 0x3FF_FFFF) * STEP;
        let first = |word: u64| (word >> 30 & 0x3F_FFFF) * PART;
        let packing = match word >> 26 & 0xF {
            0 => Some(Packing::None),
            blocks @ 1..=7 => Some(Packing::Blocks(blocks as u8)),
            8 | 10 | 14 | 15 => Some(Packing::Stream),
            // (With something else done to the bytes before. No file of the game's has any.)
            _ => None,
        };
        // (The last bytes a packed one has room for may be none of it.)
        let unused = if packing == Some(Packing::None) { 0 } else { word >> 52 };
        Block {
            place: place(word),
            stored: place(next).saturating_sub(place(word)).saturating_sub(unused),
            first: first(word),
            bytes: first(next).saturating_sub(first(word)),
            packing,
        }
    }
}

/// How much of a file that is not packed is read at once.
const PIECE: u64 = 128 << 20;

impl GameFile {
    /// Makes the engine's object of a file.
    pub(super) fn new(file: File) -> io::Result<GameFile> {
        let pool = dgtex::for_file(&file.name);
        Self::with_pool(file, pool)
    }

    fn with_pool(file: File, pool: Option<&'static dgtex::Pool>) -> io::Result<GameFile> {
        let mut start = vec![0; file.bytes.min(PART) as usize];
        file.read(0, &mut start)?;
        let sixteen = |bytes: &[u8]| {
            let mut first = [0; 16];
            first[..bytes.len().min(16)].copy_from_slice(&bytes[..bytes.len().min(16)]);
            first
        };
        let (bytes, time) = (file.bytes, file.time);
        let file: &'static File = Box::leak(Box::new(file));
        let mut made =
            GameFile { file, bytes, time, next: 0, table: std::ptr::null(), entries: 0, _0: 0, handle: INVALID_HANDLE_VALUE, mark: sixteen(&start) };
        if start.len() >= BEFORE && start.starts_with(PACKED) {
            let word = |at: usize| u64::from_le_bytes(start[at..at + 8].try_into().unwrap_or_default());
            let entries = (word(0) >> 32) as u32;
            let table = BEFORE + entries as usize * 8;
            if entries < 2 || (table + 16) as u64 > bytes {
                return Err(io::Error::new(io::ErrorKind::InvalidData, format!("a table of {entries} blocks does not fit into it")));
            }
            let mut head = vec![0; table + 16];
            made.file.read(0, &mut head)?;
            let words: Box<[u64]> = head[BEFORE..table].chunks_exact(8).map(|word| u64::from_le_bytes(word.try_into().unwrap_or_default())).collect();
            made.bytes = word(8) & 0xFF_FFFF_FFFF;
            if let Some(view) = pool.and_then(|pool| pool.open(file, &words, made.bytes)) {
                MODDED_TTPF.store(true, Relaxed);
                // Both read paths now see the same directory and immutable tail.
                let _ = file.textures.set(view);
                made.bytes = view.bytes;
                made.entries = view.table.len() as u32;
                made.table = view.table.as_ptr();
            } else {
                made.entries = entries;
                made.table = Box::leak(words).as_ptr();
            }
            made.mark = sixteen(&head[table..]);
        }
        Ok(made)
    }

    /// Where each of its blocks lies, and what stands behind that, for a name of the file's ([`super::pools`]).
    pub(super) fn hash_head(&self, hasher: &mut blake3::Hasher) {
        for word in self.table() {
            hasher.update(&word.to_le_bytes());
        }
        hasher.update(&self.mark);
    }

    /// So many bytes of it from `at` on, and what is packed together with the last of them: [`GameFile::reads`] has those.
    pub(super) fn whole(&self, at: u64, bytes: u64) -> Option<u64> {
        let table = self.table();
        let last = at.checked_add(bytes)?.checked_sub(1)?;
        if table.is_empty() {
            return (last < self.bytes).then_some(bytes);
        }
        let i = table.partition_point(|word| (word >> 30 & 0x3F_FFFF) <= last / PART).checked_sub(1)?;
        let block = Block::between(*table.get(i)?, *table.get(i + 1)?);
        let end = block.first + block.bytes;
        if last >= end {
            return None;
        }
        Some(if block.packing == Some(Packing::None) { bytes } else { end - at })
    }

    fn table(&self) -> &[u64] {
        if self.table.is_null() {
            return &[];
        }
        // SAFETY: made with so many words, for good.
        unsafe { std::slice::from_raw_parts(self.table, self.entries as usize) }
    }

    /// What has to be read for the bytes of it from `at` on, to go to `to`. Nothing if the file does not have them, or not in that way: what is
    /// packed can only be had whole.
    pub(super) fn reads(&self, mut at: u64, to: usize, bytes: u64) -> Option<Vec<Read>> {
        let (from, end) = (at, at.checked_add(bytes)?);
        let mut reads = Vec::new();
        let table = self.table();
        if table.is_empty() {
            if end > self.bytes {
                return None;
            }
            while at < end {
                let n = (end - at).min(PIECE);
                reads.push(Read { from: Source::File(self.file, at), stored: n as u32, packing: Packing::None, to: to + (at - from) as usize, bytes: n as u32 });
                at += n;
            }
            return Some(reads);
        }
        // The last block that does not begin behind it.
        let mut i = table.partition_point(|word| (word >> 30 & 0x3F_FFFF) <= at / PART).checked_sub(1)?;
        while at < end {
            let block = Block::between(*table.get(i)?, *table.get(i + 1)?);
            let within = at.checked_sub(block.first)?;
            let n = (end - at).min(block.bytes.checked_sub(within)?);
            let packing = block.packing?;
            let whole = within == 0 && n == block.bytes;
            if n == 0 || packing != Packing::None && !whole {
                return None;
            }
            let (place, stored) = if packing == Packing::None { (block.place + within, n) } else { (block.place, block.stored) };
            reads.push(Read {
                from: Source::File(self.file, place),
                stored: u32::try_from(stored).ok()?,
                packing,
                to: to + (at - from) as usize,
                bytes: u32::try_from(n).ok()?,
            });
            at += n;
            i += 1;
        }
        Some(reads)
    }

    pub(super) fn file(&self) -> &'static File {
        self.file
    }
}

/// Said about a file, but not without end.
fn said(what: std::fmt::Arguments) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if SAID.fetch_add(1, Relaxed) < 32 {
        tracing::error!("files: {what}");
    }
}

/// With `LARP_PC_FILES=1` the log says which files are opened, and which would be.
fn listed(what: std::fmt::Arguments) {
    static WANTED: OnceLock<bool> = OnceLock::new();
    if *WANTED.get_or_init(|| std::env::var("LARP_PC_FILES").is_ok_and(|value| value == "1")) {
        tracing::info!("files: {what}");
    }
}

/// A path of the engine's.
///
/// # Safety
/// `path` is nothing or a text with an end.
unsafe fn path_of(path: *const c_char) -> Option<String> {
    // SAFETY: by the contract.
    (!path.is_null()).then(|| spelled(&unsafe { CStr::from_ptr(path) }.to_string_lossy()))
}

/// Widen the engine's path into its room of [`ROOM`] words. The drive is expanded by the file imports in [`super::opens`].
extern "system" fn path(out: *mut u16, path: *const c_char) -> *mut u16 {
    // SAFETY: the engine's text.
    let mut there: Vec<u16> = unsafe { path_of(path) }.unwrap_or_default().encode_utf16().collect();
    if there.len() >= ROOM {
        said(format_args!("a path is too long for the engine: {}", String::from_utf16_lossy(&there)));
        there.clear();
    }
    there.push(0);
    // SAFETY: the engine's room.
    unsafe { out.copy_from_nonoverlapping(there.as_ptr(), there.len()) };
    out
}

/// What the program asks others for.
pub(super) fn imports() -> Vec<Ours> {
    const NAMES: &str = "api-ms-win-crt-filesystem-l1-1-0.dll";
    const STREAMS: &str = "api-ms-win-crt-stdio-l1-1-0.dll";
    vec![
        ("api-ms-win-core-file-l1-1-0.dll", "GetFileAttributesA", attributes as *const () as usize),
        (NAMES, "_wstat64", about as *const () as usize),
        (NAMES, "remove", remove as *const () as usize),
        (STREAMS, "fopen", open_stream as *const () as usize),
        (STREAMS, "_wfopen", open_wide as *const () as usize),
    ]
}

// (A few parts of the game use files past the engine, as any program in C does, by the engine's names for them. The functions are those of
// Windows' own library for C, for what they give goes to others of it.)

/// A function of Windows' library for C.
macro_rules! of_c {
    ($name:literal: $kind:ty) => {{
        static AT: OnceLock<usize> = OnceLock::new();
        let at = *AT.get_or_init(|| {
            let symbol = larp_pe::ImportSymbol::Name { hint: 0, name: $name.into() };
            super::program::of_windows("ucrtbase.dll", &symbol).expect(concat!("Windows' library for C has ", $name))
        });
        // SAFETY: the function of that name.
        unsafe { std::mem::transmute::<usize, $kind>(at) }
    }};
}

/// Where a file with this name is, with an end.
fn there(name: &str) -> Vec<u16> {
    let there = real(drives(), &spelled(name));
    listed(format_args!("{name}, past the engine: {}", String::from_utf16_lossy(&there)));
    there.into_iter().chain([0]).collect()
}

/// # Safety
/// Nothing, or a text with an end.
unsafe fn wide(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: the caller's.
    unsafe { String::from_utf16_lossy(std::slice::from_raw_parts(text, (0..).take_while(|&i| *text.add(i) != 0).count())) }
}

extern "C" fn about(name: *const u16, out: *mut std::ffi::c_void) -> i32 {
    // SAFETY: the game's text.
    of_c!("_wstat64": extern "C" fn(*const u16, *mut std::ffi::c_void) -> i32)(there(&unsafe { wide(name) }).as_ptr(), out)
}

extern "C" fn remove(name: *const c_char) -> i32 {
    of_c!("_wremove": extern "C" fn(*const u16) -> i32)(there(&super::text(name).unwrap_or_default()).as_ptr())
}

type Stream = *mut std::ffi::c_void;

extern "C" fn open_wide(name: *const u16, how: *const u16) -> Stream {
    // SAFETY: the game's text.
    of_c!("_wfopen": extern "C" fn(*const u16, *const u16) -> Stream)(there(&unsafe { wide(name) }).as_ptr(), how)
}

extern "C" fn open_stream(name: *const c_char, how: *const c_char) -> Stream {
    let how: Vec<u16> = super::text(how).unwrap_or_default().encode_utf16().chain([0]).collect();
    of_c!("_wfopen": extern "C" fn(*const u16, *const u16) -> Stream)(there(&super::text(name).unwrap_or_default()).as_ptr(), how.as_ptr())
}

/// Whether a file is there: what the engine's settings ask for one by its name in the engine's own way.
extern "system" fn attributes(path: *const c_char) -> u32 {
    // SAFETY: the engine's text.
    let Some(path) = (unsafe { path_of(path) }) else { return INVALID_FILE_ATTRIBUTES };
    let there: Vec<u16> = match rebuilt(&path) {
        Some(host) => host.as_os_str().encode_wide().chain([0]).collect(),
        None => real(drives(), &path).into_iter().chain([0]).collect(),
    };
    // SAFETY: a path with its end.
    unsafe { GetFileAttributesW(there.as_ptr()) }
}

/// Opens a file for good. Nothing: there is none.
fn opened(path: *const c_char) -> *const GameFile {
    // SAFETY: the engine's text.
    let Some(path) = (unsafe { path_of(path) }) else { return std::ptr::null() };
    let there: Vec<u16> = real(drives(), &path).into_iter().chain([0]).collect();
    let replacement = crate::mods::profiles::replacement(bare(&path)).and_then(|p| {
        use std::os::windows::ffi::OsStrExt;
        let wide:Vec<_> = p.as_os_str().encode_wide().chain([0]).collect();
        File::open(&wide, &p.to_string_lossy()).map_err(|why|tracing::warn!("mod content {path}: {why}")).ok()
    });
    let replacement = replacement.or_else(|| {
        let host = rebuilt(&path)?;
        let wide: Vec<_> = host.as_os_str().encode_wide().chain([0]).collect();
        // (Under the engine's name: it is the same file to everything that asks by name.)
        let file = File::open(&wide, &path)
            .map_err(|why| tracing::warn!("mods: {}: {why}", host.display()))
            .ok()?;
        tracing::info!("mods: {path} is read from {}", host.display());
        Some(file)
    });
    // (Either kind counts: the Fast-Stream Cache must not serve the stock pool in a mod's place.)
    let replaced = replacement.is_some();
    // (A mod's own copy of a file is read as it is: the patches name places in the stock one.)
    let file = match replacement.map_or_else(|| File::open(&there, &path).map(|file| File { overlay: crate::mods::overlays::of(&path), ..file }), Ok) {
        Ok(file) => file,
        // (It asks for many that are not there, by names a part of the game may have.)
        Err(why) => {
            listed(format_args!("{path} is not opened: {why}"));
            return std::ptr::null();
        }
    };
    if (replaced || file.overlay.is_some()) && path.to_ascii_lowercase().ends_with(".ttpf") {
        MODDED_TTPF.store(true, Relaxed);
    }
    listed(format_args!("{path} has {} bytes", file.bytes));
    match GameFile::new(file) {
        Ok(file) => {
            let file: &'static GameFile = Box::leak(Box::new(file));
            if crate::render::gdeflate_loader::on() {
                super::pools::opened(file);
            }
            file
        }
        Err(why) => {
            said(format_args!("{path} cannot be read: {why}"));
            std::ptr::null()
        }
    }
}

/// The engine has not opened a file before.
extern "system" fn open(_files: usize, path: *const c_char) -> *const GameFile {
    opened(path)
}

/// A part of many files the engine opens at once: the names, how many, the count of parts that are not done (negative: somebody waits), which of
/// all of them the first one is, and where the files go.
#[repr(C)]
struct Many {
    _0: [u64; 4],
    paths: *const *const c_char,
    count: usize,
    left: *const Left,
    first: usize,
    files: *mut *const GameFile,
}

#[repr(C)]
struct Left {
    parts: std::sync::atomic::AtomicU32,
    _0: u32,
    done: HANDLE,
}

extern "system" fn open_many(many: *const Many) -> u8 {
    // SAFETY: the engine's order to one of its threads, with room for as many files as there are names.
    unsafe {
        let many = &*many;
        for i in 0..many.count {
            many.files.add(many.first + i).write(opened(many.paths.add(i).read()));
        }
        // (Whoever waits goes on once the last part is done, and then this order is gone.)
        let done = (*many.left).done;
        if (*many.left).parts.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) == 0x8000_0001 {
            SetEvent(done);
        }
    }
    1
}

/// The engine reads a part of a file, and waits for it.
extern "system" fn read(file: *const GameFile, at: u64, out: *mut u8, bytes: u32) {
    // SAFETY: the engine's object, which is there for good.
    let Some(file) = (unsafe { file.as_ref() }) else { return };
    match file.reads(at, out as usize, u64::from(bytes)) {
        // (What did not work is said there, and noughts.)
        Some(reads) => _ = reads::now(reads),
        None => said(format_args!("{}: {bytes} bytes from {at:#x} on cannot be read", file.file.name)),
    }
}

/// The engine starts on the game's files. On the console it asked for the system's service for them here.
extern "system" fn begin() {
    let base = super::base();
    // SAFETY: the engine's object for them gets its functions, and its list of files is made ready by the engine's own function.
    unsafe {
        ((base + DEVICE) as *mut usize).write(base + DEVICE_FUNCTIONS);
        std::mem::transmute::<usize, extern "system" fn()>(base + 0x5A5_AE50)();
    }
}
const DEVICE: usize = 0x78F_5E80;
const DEVICE_FUNCTIONS: usize = 0x62F_C550;

/// (The files stay open until the program is gone.)
extern "system" fn end() {}

/// # Safety
/// `base` is where the game's program is mapped, of the build this is for, and nothing of it runs yet.
pub(super) unsafe fn install(base: usize, folder: &Path, temporary: &Path, storage: &Path) -> Result<(), String> {
    if DRIVES.set(mounts(folder, temporary, storage)).is_err() {
        return Err("the game's files are installed already".into());
    }
    let replace = |what: &str, rva: usize, entry: &[u8], ours: usize| {
        // SAFETY: a function of the build's, compared with how it begins, and ours takes what it takes.
        unsafe { larp_loader::replace(base + rva, entry, ours) }.map_err(|e| format!("the game's files, {what} at +{rva:x}: {e}"))
    };
    const MANY: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
    replace("paths", 0x113_48F0, &[0x56, 0x57, 0x48, 0x81, 0xEC, 0x38, 0x01, 0x00, 0x00], path as *const () as usize)?;
    replace("the beginning", 0x1D8_E4D0, &[0x48, 0x83, 0xEC, 0x28, 0x48, 0x8D, 0x05, 0x75, 0xE0, 0x56, 0x04], begin as *const () as usize)?;
    replace("the end", 0x28C_B1E0, &[0x48, 0x83, 0xEC, 0x28, 0x48, 0x8D, 0x0D, 0x35, 0xAC, 0x02, 0x05], end as *const () as usize)?;
    replace("a file", 0x28C_8BE0, &[0x56, 0x48, 0x81, 0xEC, 0x30, 0x02, 0x00, 0x00], open as *const () as usize)?;
    replace("many files", 0x28C_9CD0, &MANY, open_many as *const () as usize)?;
    replace("reading", 0x31_3FC0, &MANY, read as *const () as usize)
}

#[cfg(test)]
#[path = "files_tests.rs"]
pub(super) mod tests;

#[cfg(test)]
mod spelled_tests {
    use super::{bare, spelled};

    #[test]
    fn the_other_spellings_of_a_drive_are_taken_in_any_case() {
        for name in ["xg:/a/b", "XG:/a/b", r"Xg:\a\b", r"\\?\XG:\a\b"] {
            assert_eq!(spelled(name), r"g:\a\b", "{name}");
        }
        assert_eq!(spelled("XD:/a"), r"d:\a");
        assert_eq!(spelled(r"\\?\C:\a"), r"\\?\C:\a");
        assert_eq!(bare(r"\\?\g:\a"), r"g:\a");
        assert_eq!(bare("x"), "x");
    }
}

#[cfg(test)]
mod rebuilt_tests {
    use super::{all_rebuilt, place, rebuilt_off};

    #[test]
    fn dot_parts_are_skipped() {
        for (name, at) in [
            (r"g:\.\common.rpf", "common.rpf"),
            ("g:/./data/./a.rpf", r"data\a.rpf"),
            (r"\\?\XG:\.\data\a.rpf", r"data\a.rpf"),
        ] {
            assert_eq!(place(name).as_deref(), Some(at), "{name}");
        }
        for name in [r"g:\.", r"g:\.\", r"g:\.\\a", r"g:\.\..\a", r"g:\a\", r"platform:\data.rpf"] {
            assert_eq!(place(name), None, "{name:?}");
        }
    }

    #[test]
    fn disabled_folders_and_all_off_count_for_nothing() {
        let root = std::env::temp_dir().join(format!("tequila-rebuilt-off-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let write = |name: &str| {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "x").unwrap();
        };
        write("mods/rpf/Disabled/c.rpf");
        write("native/mods/rpf/disabled/d.ttpf");
        write("mods/rpf/.disabled/e.rpf");
        write("mods/rpf/a.rpf");
        let found = all_rebuilt(&root);
        assert_eq!(found.keys().collect::<Vec<_>>(), ["a.rpf"]);
        write("mods/all-off.txt");
        assert!(all_rebuilt(&root).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn either_switch_turns_the_rebuilt_files_off() {
        assert!(!rebuilt_off(false, None) && !rebuilt_off(false, Some("1")));
        assert!(rebuilt_off(true, None) && rebuilt_off(false, Some(" 0 ")));
    }

    #[test]
    fn only_places_inside_the_drive_are_taken() {
        for name in [
            r"g:\A\b.rpf",
            "g:/a/B.rpf",
            r"\\?\g:\a\b.rpf",
            "xg:/a/b.rpf",
        ] {
            assert_eq!(place(name).as_deref(), Some(r"a\b.rpf"), "{name}");
        }
        for name in [
            r"t:\a",
            "g:",
            r"g:\",
            r"g:\\a",
            r"g:\..\a",
            "g:/a/../b",
            r"g:\c:\a",
            "g:\\a\0",
            "a.rpf",
        ] {
            assert_eq!(place(name), None, "{name:?}");
        }
    }

    #[test]
    fn rebuilt_files_are_found_from_either_program_folder_until_all_is_off() {
        let root = std::env::temp_dir().join(format!("tequila-rebuilt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let write = |name: &str| {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "x").unwrap();
            path
        };
        let first = write("mods/rpf/Sub/A.rpf");
        write("native/mods/rpf/sub/a.rpf");
        let second = write("native/mods/rpf/b.ttpf");
        write("mods/rpf/notes.txt");
        for program in [root.clone(), root.join("native")] {
            let found = all_rebuilt(&program);
            assert_eq!(found.len(), 2);
            assert_eq!(found[r"sub\a.rpf"], first);
            assert_eq!(found["b.ttpf"], second);
        }
        write("native/mods/all-off.txt");
        assert!(all_rebuilt(&root).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
