//! The drive the game's files are on, as Windows counts it and as it speaks of itself: what the whole PC reads and writes there, and when it has something
//! to do and finishes none of it. No read of ours is needed for that, and none is made: these are questions without rights to the drive's content.
//!
//! In such a stop the drive is asked how it is. If that is answered as fast as ever, it is there and only its reads and writes stand still.
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tequila_journal::kinds::{DriveStop, DriveWork};
use tequila_journal::{UNKNOWN, fact, is_on, note, put, wants};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

/// From one look at its counts to the next: some twenty microseconds each.
const EVERY: Duration = Duration::from_millis(20);
/// It stands still if it finishes nothing for so long though it has something to do.
const STILL: Duration = Duration::from_millis(100);
const SECOND: Duration = Duration::from_secs(1);
/// How often it is asked how it is while all is well. (Seldom, for that question goes to the drive itself.)
const HEALTH: Duration = Duration::from_secs(60);

// What Windows is asked (`winioctl.h`): counts, which drive a volume is on, and what a drive says of itself.
const PERFORMANCE: u32 = 0x0007_0020;
const DEVICE_NUMBER: u32 = 0x002D_1080;
const PROPERTY: u32 = 0x002D_1400;

/// What it has done since Windows counts. Times in 100 nanoseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counts {
    read: u64,
    written: u64,
    reading: u64,
    writing: u64,
    idle: u64,
    reads: u32,
    writes: u32,
    /// What it has been given and not finished.
    waiting: u32,
}

impl Counts {
    /// `DISK_PERFORMANCE`.
    fn of(said: &[u8]) -> Option<Counts> {
        let [read, written, reading, writing, idle] = [0, 8, 16, 24, 32].map(|at| large(said, at));
        let [reads, writes, waiting] = [40, 44, 48].map(|at| small(said, at));
        Some(Counts { read: read?, written: written?, reading: reading?, writing: writing?, idle: idle?, reads: reads?, writes: writes?, waiting: waiting? })
    }
}

fn small(said: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(said.get(at..at + 4)?.try_into().ok()?))
}

fn large(said: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(said.get(at..at + 8)?.try_into().ok()?))
}

/// A drive or a volume, opened only to ask about it.
struct Drive(HANDLE);

impl Drive {
    fn open(name: &str) -> Option<Drive> {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: a name that ends; no rights are asked for, so nothing can be read or written with it.
        let handle = unsafe { CreateFileW(name.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut()) };
        (handle != INVALID_HANDLE_VALUE).then_some(Drive(handle))
    }

    fn ask<'a>(&self, what: u32, with: &[u32], room: &'a mut [u64]) -> Option<&'a [u8]> {
        let mut n = 0;
        let with_at = if with.is_empty() { std::ptr::null() } else { with.as_ptr().cast::<c_void>() };
        // SAFETY: a question with as many bytes and as much room as it is told; it is over when this returns.
        let ok = unsafe { DeviceIoControl(self.0, what, with_at, size_of_val(with) as u32, room.as_mut_ptr().cast(), size_of_val(room) as u32, &mut n, std::ptr::null_mut()) };
        // SAFETY: the same memory as bytes.
        let bytes = unsafe { std::slice::from_raw_parts(room.as_ptr().cast::<u8>(), size_of_val(room)) };
        (ok != 0).then(|| &bytes[..(n as usize).min(bytes.len())])
    }

    fn counts(&self) -> Option<Counts> {
        Counts::of(self.ask(PERFORMANCE, &[], &mut [0; 16])?)
    }

    /// How it says it is, and how long that took. (Only of drives that speak NVMe.)
    fn health(&self) -> (Option<Health>, Duration) {
        /// `StorageDeviceProtocolSpecificProperty`; NVMe, a log page, the one of its health, of the whole drive.
        const HEAD: usize = 8;
        const SPECIFIC: u32 = 40;
        const LOG: u32 = 512;
        let with = [50, 0, 3, 2, 2, 0, SPECIFIC, LOG, 0, 0, 0, 0];
        let (began, mut room) = (Instant::now(), [0; 80]);
        let said = self.ask(PROPERTY, &with, &mut room);
        let took = began.elapsed();
        (said.and_then(|said| Health::of(said.get(HEAD + SPECIFIC as usize..)?)), took)
    }

    /// Its name, that of its own program, and how it is connected. (Its serial number is in the answer too. That is nobody's business.)
    fn name(&self) -> Option<String> {
        let mut room = [0; 256];
        let said = self.ask(PROPERTY, &[0, 0, 0], &mut room)?;
        let text = |at| {
            let from = small(said, at).filter(|from| *from != 0)? as usize;
            let text: Vec<u8> = said.get(from..)?.iter().copied().take_while(|b| *b != 0).collect();
            Some(String::from_utf8_lossy(&text).trim().to_owned()).filter(|text| !text.is_empty())
        };
        let connected = match small(said, 28)? {
            3 | 11 => "SATA",
            7 => "USB",
            8 => "RAID",
            16 => "Windows' own pool of drives",
            17 => "NVMe",
            _ => "connected in another way",
        };
        let mut seeks = [0; 2];
        let turns = self.ask(PROPERTY, &[7, 0, 0], &mut seeks).and_then(|said| said.get(8).copied());
        let kind = match turns {
            Some(0) => "an SSD",
            Some(_) => "a hard disk that turns",
            None => "of a kind it does not tell",
        };
        let maker = text(12).map_or(String::new(), |maker| maker + " ");
        Some(format!("{maker}{}, {kind}, {connected}, its own program {}", text(16).unwrap_or_else(|| "?".into()), text(20).unwrap_or_else(|| "?".into())))
    }
}

impl Drop for Drive {
    fn drop(&mut self) {
        // SAFETY: we opened it.
        unsafe { CloseHandle(self.0) };
    }
}

/// What a drive says of itself (NVMe's log page 2).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Health {
    warning: u64,
    temperature: f64,
    spare: f64,
    used: f64,
    errors: u64,
}

impl Health {
    fn of(log: &[u8]) -> Option<Health> {
        const KELVIN: f64 = 273.0;
        let warm = f64::from(u16::from_le_bytes(log.get(1..3)?.try_into().ok()?));
        // (One that knows none says nought.)
        let temperature = if warm > 0.0 { warm - KELVIN } else { f64::NAN };
        Some(Health { warning: u64::from(log[0]), temperature, spare: f64::from(*log.get(3)?), used: f64::from(*log.get(5)?), errors: large(log, 160)? })
    }
}

/// When it has something to do and finishes none of it.
#[derive(Default)]
struct Stands {
    /// How much it had finished, since when, and the most that waited meanwhile.
    of: Option<((u32, u32), Instant, u32)>,
    /// What it said when it was asked in this stop: how long that took, and how warm it is.
    said: Option<(u64, f64)>,
}

impl Stands {
    /// Another look. A stop that is over: how long it was, how much waited, and what the drive said in it.
    fn look(&mut self, counts: &Counts, now: Instant, ask: impl FnOnce() -> (u64, f64)) -> Option<(Duration, u32, (u64, f64))> {
        let done = (counts.reads, counts.writes);
        if let Some((before, since, waiting)) = &mut self.of
            && *before == done
            && counts.waiting > 0
        {
            *waiting = (*waiting).max(counts.waiting);
            if now.duration_since(*since) >= STILL && self.said.is_none() {
                self.said = Some(ask());
            }
            return None;
        }
        let over = self.of.replace((done, now, counts.waiting));
        // (One that has nothing to do finishes nothing either.)
        self.said.take().and_then(|said| over.map(|(_, since, waiting)| (now.duration_since(since), waiting, said)))
    }
}

/// Where the game's files are.
fn folder() -> Option<PathBuf> {
    let named = std::env::var_os("LARP_GAME_DIR").filter(|name| !name.is_empty()).map(PathBuf::from);
    named.or_else(|| Some(std::env::current_exe().ok()?.parent()?.to_owned()))
}

/// The volume a folder is on: for its room (with a stroke at the end), and to ask it (without).
fn volume(folder: &Path) -> Option<(Vec<u16>, String)> {
    use std::os::windows::ffi::OsStrExt;
    let folder: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let (mut root, mut name) = ([0u16; 300], [0u16; 64]);
    // SAFETY: names that end, with as much room for the answers as is said.
    let known = unsafe { GetVolumePathNameW(folder.as_ptr(), root.as_mut_ptr(), root.len() as u32) != 0 && GetVolumeNameForVolumeMountPointW(root.as_ptr(), name.as_mut_ptr(), name.len() as u32) != 0 };
    let length = name.iter().position(|c| *c == 0)?;
    known.then(|| (root.to_vec(), String::from_utf16_lossy(&name[..length]).trim_end_matches('\\').to_owned()))
}

/// The drive under a folder, and the room on its volume.
fn find(folder: &Path) -> Option<(Drive, String)> {
    let (root, name) = volume(folder)?;
    let volume = Drive::open(&name)?;
    let (mut free, mut all) = (0u64, 0u64);
    // SAFETY: a name that ends, and room for the numbers.
    unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut all, std::ptr::null_mut()) };
    // (A volume over several drives has no such number, and is asked itself.)
    let number = volume.ask(DEVICE_NUMBER, &[], &mut [0; 2]).and_then(|said| small(said, 4));
    let drive = number.and_then(|n| Drive::open(&format!(r"\\.\PhysicalDrive{n}"))).filter(|drive| drive.counts().is_some()).unwrap_or(volume);
    let room = format!("{} of {} GiB free", free >> 30, all >> 30);
    Some((drive, room))
}

/// Begins, if anything of this is wanted.
pub(super) fn install() {
    if !(wants::<DriveWork>() || wants::<DriveStop>()) {
        return;
    }
    if let Err(why) = std::thread::Builder::new().name("pc-journal-drive".into()).spawn(work) {
        super::not_available(&format!("what the drive does: {why}"));
    }
}

fn work() {
    let Some((drive, room)) = folder().and_then(|folder| find(&folder)) else {
        super::not_available("what the drive with the game's files does: Windows does not say which it is");
        return;
    };
    let Some(first) = drive.counts() else {
        super::not_available("what the drive with the game's files does: Windows does not count it");
        return;
    };
    fact("the drive with the game's files", &format!("{}, {room}", drive.name().unwrap_or_else(|| "it does not tell its name".into())));
    let (mut stands, mut second, mut health) = (Stands::default(), None::<Instant>, None::<Instant>);
    while is_on() {
        std::thread::sleep(EVERY);
        let Some(now) = drive.counts() else { continue };
        let ask = || {
            let (said, took) = drive.health();
            said.map_or((UNKNOWN, f64::NAN), |said| (took.as_nanos() as u64, said.temperature))
        };
        if let Some((took, waiting, (answered, temperature))) = stands.look(&now, Instant::now(), ask) {
            note!(DriveStop { took: took.as_nanos() as u64, waiting: waiting.into(), answered, temperature });
        }
        if second.is_none_or(|at| at.elapsed() >= SECOND) {
            second = Some(Instant::now());
            put(&since(&first, &now));
        }
        // (Not in a stop: there it has been asked already.)
        if stands.said.is_none() && health.is_none_or(|at| at.elapsed() >= HEALTH) {
            health = Some(Instant::now());
            if let (Some(Health { warning, temperature, spare, used, errors }), asked) = drive.health() {
                note!(DriveHealth { temperature, warning, spare, used, errors, asked: asked.as_nanos() as u64 });
            }
        }
    }
}

fn since(first: &Counts, now: &Counts) -> DriveWork {
    let time = |now: u64, first: u64| now.saturating_sub(first) * 100;
    DriveWork {
        read: now.read.saturating_sub(first.read),
        written: now.written.saturating_sub(first.written),
        reads: now.reads.wrapping_sub(first.reads).into(),
        writes: now.writes.wrapping_sub(first.writes).into(),
        reading: time(now.reading, first.reading),
        writing: time(now.writing, first.writing),
        idle: time(now.idle, first.idle),
        waiting: now.waiting.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stands_still_only_with_something_to_do() {
        let (mut stands, began, mut asked) = (Stands::default(), Instant::now(), 0);
        let mut look = |ms, reads, waiting| {
            let ask = || {
                asked += 1;
                (5, 40.0)
            };
            stands.look(&Counts { reads, waiting, ..Counts::default() }, began + Duration::from_millis(ms), ask)
        };
        // Nothing to do for a second, then two short waits.
        assert_eq!([look(0, 1, 0), look(1000, 1, 0), look(1020, 2, 3), look(1080, 2, 4), look(1100, 3, 1)], [None; 5]);
        // Then four tenths of a second in which none of its reads ends. It is asked once.
        assert_eq!([look(1200, 3, 6), look(1300, 3, 8), look(1480, 3, 8)], [None; 3]);
        assert_eq!(look(1500, 9, 2), Some((Duration::from_millis(400), 8, (5, 40.0))));
        assert_eq!(look(1520, 10, 0), None);
        assert_eq!(asked, 1);
    }

    #[test]
    fn a_drive_says_how_it_is_in_the_places_nvme_gives() {
        let mut log = [0u8; 512];
        (log[0], log[1], log[2], log[3], log[5], log[160]) = (4, 0x37, 1, 100, 2, 7);
        assert_eq!(Health::of(&log), Some(Health { warning: 4, temperature: 38.0, spare: 100.0, used: 2.0, errors: 7 }));
        assert!(Health::of(&log[..100]).is_none());
    }

    #[test]
    fn the_drive_under_a_folder_counts_what_is_written_there() {
        let folder = std::env::temp_dir();
        let (drive, room) = find(&folder).unwrap();
        let name = drive.name().unwrap();
        assert!(name.contains("its own program") && room.contains("GiB free"), "{name}, {room}");
        // (Not every drive answers that.)
        let (health, took) = drive.health();
        println!("{name}, {room}: {health:?} in {took:?}");
        assert!(health.is_none_or(|h| (h.temperature.is_nan() || (-20.0..120.0).contains(&h.temperature)) && h.spare <= 100.0), "{health:?}");
        let first = drive.counts().unwrap();
        let file = folder.join(format!("tequila-journal-drive-{}", std::process::id()));
        let mut to = std::fs::File::create(&file).unwrap();
        std::io::Write::write_all(&mut to, &[7; 1 << 20]).unwrap();
        to.sync_all().unwrap();
        drop(to);
        std::fs::remove_file(&file).unwrap();
        let more = since(&first, &drive.counts().unwrap());
        assert!(more.written >= 1 << 20 && more.writes > 0 && more.writing > 0, "{more:?}");
    }
}
