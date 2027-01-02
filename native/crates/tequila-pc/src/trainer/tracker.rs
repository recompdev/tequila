//! Takes the title's trackers off the vehicle the player is in (Remove tracker, and every
//! vehicle the trainer spawns). A vehicle's items come from its id: their count at +0x304,
//! their pointers at +0x308; an item's key at +0x20 and its handle at +0xc of the object at
//! +0x10. An item is taken off with (items, handle), and the title told with (items + 0x10,
//! vehicle, 0xb, items + 0x60). Which item keys are trackers the title keeps in its type
//! objects (one of two vtables; the key at +8, the type at +0xc), so they are looked for in
//! its memory once, on a thread of our own. Every place is the one 1.0.2.1 has and is used
//! only once its code bytes match.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use super::direct::{base, code_at, plausible, read};

const VEHICLE_ITEMS: usize = 0x4e6_8150;
const VEHICLE_ITEMS_CODE: &str = "89 C8 25 00 00 3E 00 3D 00 00 04 00 75";
const REMOVE_ITEM: usize = 0x46_91a0;
const REMOVE_ITEM_CODE: &str = "41 57 41 56 41 55 41 54 56 57 55 53 48 83 EC 68 44 8B A1 04 03 00 00";
const ITEMS_CHANGED: usize = 0x82_c970;
const ITEMS_CHANGED_CODE: &str = "55 41 57 41 56 41 55 41 54 56 57 53 B8 38 10 00 00 E8";
/// The function that records the vehicle the player is in; the global it records it in is
/// named 12 bytes in (`lea rcx, [global]`).
const PLAYER_VEHICLE_FN: usize = 0xca_4de0;
const PLAYER_VEHICLE_CODE: &str = "56 57 48 83 EC 38 48 89 CE 48 8D 0D ?? ?? ?? ?? 48 89 F2 E8";
/// The type objects' vtables.
const TYPE_VTABLES: [usize; 2] = [0x63e_2240, 0x63e_21f0];
/// The type of an advanced tracker.
const TRACKER_TYPE: u32 = 0x8c57_0222;
const ITEM_COUNT_AT: usize = 0x304;
const ITEMS_AT: usize = 0x308;

/// Whether the code matched (0 not checked, 1 yes, 2 no).
static OK: AtomicU8 = AtomicU8::new(0);
/// The tracker item keys, once found.
static KEYS: Mutex<Vec<u32>> = Mutex::new(Vec::new());
static LOOKING: AtomicBool = AtomicBool::new(false);
/// The counts last logged (so that a retry logs only what changed).
static LAST_SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

fn ok() -> bool {
    if OK.load(Ordering::Relaxed) == 0 && base() != 0 {
        let good = code_at(VEHICLE_ITEMS, VEHICLE_ITEMS_CODE)
            && code_at(REMOVE_ITEM, REMOVE_ITEM_CODE)
            && code_at(ITEMS_CHANGED, ITEMS_CHANGED_CODE)
            && code_at(PLAYER_VEHICLE_FN, PLAYER_VEHICLE_CODE);
        OK.store(if good { 1 } else { 2 }, Ordering::Relaxed);
        tracing::info!(matched = good, "trainer: tracker removal");
    }
    OK.load(Ordering::Relaxed) == 1
}

/// The vehicle the player is in (the title's object), else none.
fn player_vehicle() -> Option<usize> {
    let at = base() + PLAYER_VEHICLE_FN + 9;
    let global = (at + 7).wrapping_add_signed(read::<i32>(at + 3)? as isize);
    read::<usize>(global).filter(|&v| plausible(v))
}

/// Whether the tracker keys are known; if not, a look for them is started (on its own
/// thread, a few seconds) unless one runs.
pub(super) fn keys_known() -> bool {
    if !KEYS.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
        return true;
    }
    if !LOOKING.swap(true, Ordering::AcqRel) {
        let b = base();
        let _ = std::thread::Builder::new().name("tequila-tracker-types".into()).spawn(move || {
            let started = std::time::Instant::now();
            // (Whatever a frame needs comes first: the look has time.)
            // SAFETY: a rank for this thread alone.
            unsafe {
                use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST};
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
            }
            let look = find_keys(b, LOOK_FOR, all_asked());
            tracing::info!(
                found = look.keys.len(),
                mb = look.read >> 20,
                ms = started.elapsed().as_millis() as u64,
                whole = look.whole,
                never_written_mb = look.never >> 20,
                second_pass_mb = look.later >> 20,
                exact = look.exact,
                at = ?look.at.iter().map(|at| format!("{at:#x}")).collect::<Vec<_>>(),
                "trainer: tracker item types looked for"
            );
            *KEYS.lock().unwrap_or_else(|e| e.into_inner()) = look.keys;
            LOOKING.store(false, Ordering::Release);
        });
    }
    false
}

/// `LARP_TRAINER_TRACKER_ALL=1`: the look reads what nothing was ever written to as well, as it did, in its second pass and for as long as
/// the PC has memory to spare ([`find_keys`]).
fn all_asked() -> bool {
    std::env::var("LARP_TRAINER_TRACKER_ALL").is_ok_and(|asked| asked.trim() == "1")
}

/// How long a look for the tracker types may take.
const LOOK_FOR: std::time::Duration = std::time::Duration::from_secs(45);
const PAGE: usize = 4096;
/// Pages Windows is asked about at a time, and bytes read at a time.
const ASKED: usize = 1024;
const PIECE: usize = 1 << 20;
/// A nap of a millisecond after so many bytes: the look shares the memory's lock and the processors' caches with the frame.
const NAP_EVERY: u64 = 16 << 20;
/// What the second pass may cost the PC of its free memory, and what it leaves free at the least ([`find_keys`]).
const SECOND_PASS_SPENDS: u64 = 1 << 30;
const SECOND_PASS_LEAVES: u64 = 2 << 30;

/// What a look for the type objects found.
#[derive(Debug, Default)]
struct Look {
    /// The keys of the tracker types, and where the first few type objects lay.
    keys: Vec<u32>,
    at: Vec<usize>,
    /// Bytes read; bytes of pages left out because nothing was ever written to them; bytes read of such pages all the same (the second pass).
    read: u64,
    never: u64,
    later: u64,
    /// All of it was looked at (not stopped by the clock or for want of memory).
    whole: bool,
    /// Windows tells a page nothing was ever written to from one it has put away ([`tells_written`]): there is no second pass.
    exact: bool,
}

/// Type objects among words as they are read: a vtable, and the key and the type in the word behind it. The two words may lie in two reads,
/// if one follows the other without a gap.
struct Pairs {
    vtables: [u64; 2],
    keys: Vec<u32>,
    at: Vec<usize>,
    /// The address behind a read whose last word was a vtable.
    open: Option<usize>,
}

impl Pairs {
    fn new(vtables: [u64; 2]) -> Pairs {
        Pairs { vtables, keys: Vec::new(), at: Vec::new(), open: None }
    }

    fn feed(&mut self, at: usize, words: &[u64]) {
        let Some(&first) = words.first() else { return };
        if self.open.take() == Some(at) {
            self.second(at - 8, first);
        }
        for (i, &word) in words.iter().enumerate() {
            if word == self.vtables[0] || word == self.vtables[1] {
                match words.get(i + 1) {
                    Some(&next) => self.second(at + i * 8, next),
                    None => self.open = Some(at + words.len() * 8),
                }
            }
        }
    }

    fn second(&mut self, object: usize, word: u64) {
        let (key, ty) = (word as u32, (word >> 32) as u32);
        if ty == TRACKER_TYPE && !self.keys.contains(&key) {
            self.keys.push(key);
            if self.at.len() < 8 {
                self.at.push(object);
            }
        }
    }
}

/// Whether something was written to a page at some time, by what Windows says of it (`QueryWorkingSetEx`): it is in the working set (bit 0),
/// or it is not but lies somewhere (bits 22 and 23: in memory still, or in the page file). A page that has memory promised and nothing of
/// either was never written to, and holds no object: to read it would only make Windows find a page of noughts for it.
fn written(flags: usize) -> bool {
    flags & 1 != 0 || flags >> 22 & 3 != 0
}

/// Runs of pages that are `wanted`: the first of each and how many.
fn runs(flags: impl Iterator<Item = usize>, wanted: bool) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (i, _) in flags.enumerate().filter(|&(_, f)| written(f) == wanted) {
        match runs.last_mut() {
            Some((first, n)) if *first + *n == i => *n += 1,
            _ => runs.push((i, 1)),
        }
    }
    runs
}

/// What Windows says of `said.len()` pages from `at` on; `false`: nothing.
fn ask(at: usize, said: &mut [windows::Win32::System::ProcessStatus::PSAPI_WORKING_SET_EX_INFORMATION]) -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::ProcessStatus::K32QueryWorkingSetEx;
    for (i, page) in said.iter_mut().enumerate() {
        page.VirtualAddress = (at + i * PAGE) as *mut _;
        page.VirtualAttributes.Flags = 0;
    }
    // SAFETY: a question about this process, with room for the answers; it does not touch the pages.
    unsafe { K32QueryWorkingSetEx(HANDLE(windows_sys::Win32::System::Threading::GetCurrentProcess()), said.as_mut_ptr().cast(), size_of_val(said) as u32) }.as_bool()
}

/// Whether Windows tells a page nothing was ever written to from one it took out of the working set, tried on two pages of our own: one is
/// written and sent out, the other left alone. (Wine says of both that they are not there: it is not asked.)
fn tells_written() -> bool {
    use windows::Win32::System::ProcessStatus::PSAPI_WORKING_SET_EX_INFORMATION;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree, VirtualUnlock};
    if crate::panels::f1::base::rig::on_wine() {
        return false;
    }
    // SAFETY: two pages of our own, written, asked about and given back here.
    unsafe {
        let at = VirtualAlloc(std::ptr::null(), 2 * PAGE, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as *mut u64;
        if at.is_null() {
            return false;
        }
        at.write_volatile(1);
        // (Of a page that is not held this takes it out of the working set, and says that it was not held.)
        VirtualUnlock(at.cast(), PAGE);
        let mut said = [PSAPI_WORKING_SET_EX_INFORMATION::default(); 2];
        let known = ask(at as usize, &mut said);
        let [sent_out, untouched] = said.map(|page| page.VirtualAttributes.Flags);
        VirtualFree(at.cast(), 0, MEM_RELEASE);
        known && sent_out & 1 == 0 && written(sent_out) && !written(untouched)
    }
}

/// How much memory the PC has free.
fn free_memory() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: a query into local storage of the size it names.
    unsafe {
        let mut all: MEMORYSTATUSEX = std::mem::zeroed();
        all.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut all) != 0 { all.ullAvailPhys } else { 0 }
    }
}

/// Reads stretches of memory in pieces and looks for the type objects in them, until its time is up.
struct Reader {
    buf: Vec<u64>,
    pairs: Pairs,
    until: std::time::Instant,
    read: u64,
    since_nap: u64,
}

impl Reader {
    /// `false`: the time is up.
    fn stretch(&mut self, mut from: usize, to: usize) -> bool {
        while from < to {
            if std::time::Instant::now() >= self.until {
                return false;
            }
            let want = (to - from).min(PIECE);
            let (got, all) = read_into(from, &mut self.buf, want);
            self.pairs.feed(from, &self.buf[..got / 8]);
            self.read += got as u64;
            // (A page that went meanwhile is passed over, and the look goes on behind it.)
            from = if all { from + want } else { (from + got) / PAGE * PAGE + PAGE };
            self.since_nap += got as u64;
            if self.since_nap >= NAP_EVERY {
                self.since_nap = 0;
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        true
    }
}

/// Every type object in the title's memory that is a tracker's: its key ([`Look`]).
///
/// What is looked at is memory a program asked Windows for itself (private, committed, read-write), as all of the title's allocators do:
/// its heaps are ranges of `VirtualAlloc2` ([`crate::system`], `memory::region`), its small blocks the C library's. Left out, because no
/// object of the title's can lie there:
/// - pages nothing was ever written to ([`written`]). An object that is there was written. These are most of what the process has: to
///   read them made Windows find a page of noughts for each, 40 GiB of them, which took the PC's free memory and a minute and a half;
/// - what is mapped (files, memory shared with other processes, and what Direct3D and the driver map of theirs) and the programs' own images;
/// - memory that is the graphics card's (write-combined or uncached, very slow to read) and guard pages;
/// - the range our own buffers lie in (our allocator's, where the title has nothing).
///
/// Where Windows does not tell a page never written to from one it has put away (Wine: both are "not there"), or with `all`, a second
/// pass reads those too, for as long as that costs the PC no memory to speak of.
fn find_keys(b: usize, may_take: std::time::Duration, all: bool) -> Look {
    use windows::Win32::System::ProcessStatus::PSAPI_WORKING_SET_EX_INFORMATION;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOCACHE, PAGE_READWRITE, PAGE_WRITECOMBINE, VirtualQuery,
    };
    let exact = !all && tells_written();
    let mut look = Look { whole: true, exact, ..Look::default() };
    let mut reader = Reader {
        buf: vec![0u64; PIECE / 8],
        pairs: Pairs::new(TYPE_VTABLES.map(|v| (b + v) as u64)),
        until: std::time::Instant::now() + may_take,
        read: 0,
        since_nap: 0,
    };
    let mut said = vec![PSAPI_WORKING_SET_EX_INFORMATION::default(); ASKED];
    let own = [reader.buf.as_ptr() as usize, said.as_ptr() as usize];
    // The first pass: what was written. The second, where the first cannot know all of it: the rest.
    'passes: for second in [false, true] {
        if second && exact {
            break;
        }
        let (free_at_first, mut free_asked_at) = (free_memory(), reader.read);
        let (mut at, mut asked) = (0x10000usize, 0u32);
        // SAFETY: noughts are fine for it.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a query of our own address space.
        while at < 0x7fff_ffff_0000 && unsafe { VirtualQuery(at as *const _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) } != 0 {
            let (start, end) = (info.BaseAddress as usize, info.BaseAddress as usize + info.RegionSize);
            if end <= at {
                break;
            }
            at = end;
            asked += 1;
            // (Each question takes a lock that others want as well.)
            if asked.is_multiple_of(64) {
                std::thread::yield_now();
            }
            if info.State != MEM_COMMIT
                || info.Type != MEM_PRIVATE
                || info.Protect & 0xff != PAGE_READWRITE
                || info.Protect & (PAGE_GUARD | PAGE_NOCACHE | PAGE_WRITECOMBINE) != 0
                || own.iter().any(|own| (start..end).contains(own))
            {
                continue;
            }
            let mut page = start;
            while page < end {
                let n = ((end - page) / PAGE).clamp(1, ASKED);
                let known = ask(page, &mut said[..n]);
                // SAFETY: a number throughout.
                let flags = said[..n].iter().map(|page| if known { unsafe { page.VirtualAttributes.Flags } } else { 0 });
                if !second {
                    look.never += (flags.clone().filter(|&f| !written(f)).count() * PAGE) as u64;
                    // (Nothing known of them: they count as never written, and it is said that something is missing.)
                    look.whole &= known || !exact;
                }
                for (first, count) in runs(flags, !second) {
                    if second && reader.read >= free_asked_at {
                        free_asked_at = reader.read + (64 << 20);
                        let free = free_memory();
                        if free < SECOND_PASS_LEAVES || free_at_first.saturating_sub(free) > SECOND_PASS_SPENDS {
                            look.whole = false;
                            break 'passes;
                        }
                    }
                    let before = reader.read;
                    let in_time = reader.stretch(page + first * PAGE, page + (first + count) * PAGE);
                    if second {
                        look.later += reader.read - before;
                    }
                    if !in_time {
                        look.whole = false;
                        break 'passes;
                    }
                }
                page += n * PAGE;
            }
        }
    }
    look.never -= look.later.min(look.never);
    look.read = reader.read;
    look.keys = reader.pairs.keys;
    look.at = reader.pairs.at;
    look
}

/// Reads up to `len` bytes at `from` into `buf`: how many were read, and whether that is all of them.
fn read_into(from: usize, buf: &mut [u64], len: usize) -> (usize, bool) {
    let mut got = 0usize;
    // SAFETY: a read of our own process into our buffer; a bad page only fails.
    let ok = unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory(
            windows_sys::Win32::System::Threading::GetCurrentProcess(),
            from as *const _,
            buf.as_mut_ptr().cast(),
            len.min(buf.len() * 8),
            &mut got,
        )
    };
    (got.min(len), ok != 0)
}

/// What removing the trackers of the vehicle the player is in did.
pub(super) enum Removed {
    /// Taken off (how many).
    Done(usize),
    /// None on it.
    None,
    /// Not yet possible: the tracker types are still being looked for.
    Later,
    /// The player is in no vehicle.
    NoVehicle,
    /// The title's code isn't 1.0.2.1's.
    NotMatched,
}

/// Takes the trackers off the vehicle the player is in. On the script thread.
pub(super) fn remove() -> Removed {
    if !ok() {
        return Removed::NotMatched;
    }
    let Some(vehicle) = player_vehicle() else { return Removed::NoVehicle };
    let keys = KEYS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let b = base();
    let vtables = TYPE_VTABLES.map(|v| b + v);
    let Some(id) = read::<u32>(vehicle + 0x9c) else { return Removed::None };
    // SAFETY: checked by its code bytes; on the script thread, as the title calls it.
    let items_of: extern "system" fn(u32) -> usize = unsafe { std::mem::transmute(b + VEHICLE_ITEMS) };
    let items = items_of(id);
    if !plausible(items) {
        return Removed::None;
    }
    let count = read::<u32>(items + ITEM_COUNT_AT).unwrap_or(0).min(0x200) as usize;
    let Some(list) = read::<usize>(items + ITEMS_AT).filter(|&l| plausible(l)) else { return Removed::None };
    // An item's type: its type object's (at +0x38, one of the two vtables), else by its key
    // among the tracker keys looked for.
    let items_list: Vec<usize> = (0..count).filter_map(|i| read::<usize>(list + i * 8).filter(|&it| plausible(it))).collect();
    let typed = |it: usize| -> Option<u32> {
        let ty = read::<usize>(it + 0x38).filter(|&t| plausible(t))?;
        read::<usize>(ty).filter(|v| vtables.contains(v))?;
        read::<u32>(ty + 0xc)
    };
    let with_type = items_list.iter().filter(|&&it| typed(it).is_some()).count();
    let is_tracker = |it: usize| match typed(it) {
        Some(ty) => ty == TRACKER_TYPE,
        None => read::<u32>(it + 0x20).is_some_and(|k| keys.contains(&k)),
    };
    // The handles first: each removal shifts the list.
    let handles: Vec<u32> = items_list
        .iter()
        .copied()
        .filter(|&it| is_tracker(it))
        .filter_map(|it| read::<usize>(it + 0x10).filter(|&inner| plausible(inner)))
        .filter_map(|inner| read::<u32>(inner + 0xc))
        .collect();
    let seen = (items_list.len() as u64) << 40 | (with_type as u64) << 24 | (keys.len() as u64) << 12 | handles.len() as u64;
    if LAST_SEEN.swap(seen, Ordering::Relaxed) != seen {
        tracing::info!(items = items_list.len(), with_type, keys = keys.len(), trackers = handles.len(), "trainer: the vehicle's items read");
    }
    if handles.is_empty() {
        // Items whose type can't be read, and no tracker keys yet: look for them, try again.
        if with_type < items_list.len() && !keys_known() {
            return Removed::Later;
        }
        return Removed::None;
    }
    // SAFETY: as above.
    let take: extern "system" fn(usize, u32) = unsafe { std::mem::transmute(b + REMOVE_ITEM) };
    for &h in &handles {
        take(items, h);
    }
    // SAFETY: as above.
    let changed: extern "system" fn(usize, usize, u32, usize) = unsafe { std::mem::transmute(b + ITEMS_CHANGED) };
    changed(items + 0x10, vehicle, 0xb, items + 0x60);
    Removed::Done(handles.len())
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::ProcessStatus::PSAPI_WORKING_SET_EX_INFORMATION;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree, VirtualUnlock};

    use super::*;

    const B: usize = 0x5ac3_0000_0000;
    /// (A second pass reads every page there is, the other test's too.)
    static ALONE: Mutex<()> = Mutex::new(());

    fn tracker(key: u32) -> u64 {
        u64::from(TRACKER_TYPE) << 32 | u64::from(key)
    }

    #[test]
    fn type_objects_are_found_within_a_read_and_over_two_that_follow_one_another() {
        let [first, second] = TYPE_VTABLES.map(|v| (B + v) as u64);
        let mut pairs = Pairs::new([first, second]);
        // (One of another type, one whose second word is not read, and a vtable at the very end.)
        pairs.feed(0x1000, &[0, first, tracker(7), second, 0x1234_5678_0000_0009, 5, first]);
        assert_eq!((pairs.keys.clone(), pairs.open), (vec![7], Some(0x1000 + 7 * 8)));
        // Its second word comes with the next read, if that begins where this one ended.
        pairs.feed(0x1000 + 7 * 8, &[tracker(8), second]);
        assert_eq!((pairs.keys.clone(), pairs.open), (vec![7, 8], Some(0x1000 + 9 * 8)));
        // (After a gap it does not count, and the same key is not said twice.)
        pairs.feed(0x3000, &[tracker(9), second, tracker(7), first]);
        pairs.feed(0x3000 + 4 * 8, &[]);
        pairs.feed(0x3000 + 4 * 8, &[tracker(10)]);
        assert_eq!((pairs.keys, pairs.at, pairs.open), (vec![7, 8, 10], vec![0x1008, 0x1030, 0x3018], None));
    }

    /// The words Windows 11 (build 26300) has for a page nothing was written to, one in the working set, and one taken out of it.
    #[test]
    fn a_page_counts_as_written_if_it_is_there_or_was_put_away() {
        assert!(!written(0) && written(0x0500_0041) && written(0x0d40_0000) && written(2 << 22));
        assert_eq!(runs([0, 1, 1, 0, 0x0d40_0000, 0, 1].into_iter(), true), [(1, 2), (4, 1), (6, 1)]);
        assert_eq!(runs([0, 1, 1, 0, 0x0d40_0000, 0, 1].into_iter(), false), [(0, 1), (3, 1), (5, 1)]);
        assert!(runs([].into_iter(), true).is_empty());
    }

    /// 64 MiB with memory promised and five type objects in it: all of them are found, one of them on a page Windows took out of the working
    /// set and one over two pages, and the pages nothing was written to are neither read nor there afterwards.
    #[test]
    fn what_was_never_written_is_neither_read_nor_made() {
        const BYTES: usize = 64 << 20;
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: memory of this test's, written inside its bounds and given back at the end.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), BYTES, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
            assert!(at != 0);
            let put = |offset: usize, vtable: usize, key: u32| {
                ((at + offset) as *mut u64).write((B + TYPE_VTABLES[vtable]) as u64);
                ((at + offset + 8) as *mut u64).write(tracker(key));
            };
            put(0, 0, 1);
            put(5 * PAGE + 0x7f0, 1, 2);
            // (Over two pages, and over two reads.)
            put(9 * PAGE - 8, 0, 3);
            put(16 * PIECE - 8, 1, 4);
            put(BYTES - 16, 0, 5);
            // (Not a tracker's.)
            ((at + 40 * PAGE) as *mut u64).write((B + TYPE_VTABLES[0]) as u64);
            ((at + 40 * PAGE + 8) as *mut u64).write(0x1111_1111_0000_0006);
            // One of them leaves the working set: it is put away, and has to be found all the same.
            VirtualUnlock((at + 5 * PAGE) as *const _, PAGE);
            let look = find_keys(B, std::time::Duration::from_secs(120), false);
            let mut keys = look.keys.clone();
            keys.sort_unstable();
            assert_eq!((keys, look.whole), (vec![1, 2, 3, 4, 5], true), "{look:?}");
            assert!(look.at.iter().all(|found| (at..at + BYTES).contains(found)), "{look:?}");
            let mut said = [PSAPI_WORKING_SET_EX_INFORMATION::default(); 4];
            if look.exact {
                // Eight pages of the 16384 were written.
                assert!(look.never >= (BYTES - 8 * PAGE) as u64 && look.later == 0, "{look:?}");
                for untouched in [PAGE, 2 * PIECE, 30 * PIECE, BYTES - 5 * PAGE] {
                    assert!(ask(at + untouched, &mut said));
                    assert!(said.iter().all(|page| !written(page.VirtualAttributes.Flags)), "a page nothing was written to is there after the look");
                }
            } else {
                assert!(crate::panels::f1::base::rig::on_wine() || look.later != 0, "{look:?}");
            }
            assert!(VirtualFree(at as *mut _, 0, MEM_RELEASE) != 0);
        }
    }

    /// Asked to read all of it (and where Windows is not trusted to know what was written), a second pass reads the pages the first left
    /// out: nothing of the keys depends on what Windows says of a page.
    #[test]
    fn a_second_pass_reads_what_the_first_left_out() {
        const BYTES: usize = 4 << 20;
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: memory of this test's, written inside its bounds and given back at the end.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), BYTES, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
            assert!(at != 0);
            ((at + 3 * PAGE) as *mut u64).write((B + TYPE_VTABLES[1]) as u64);
            ((at + 3 * PAGE + 8) as *mut u64).write(tracker(21));
            let look = find_keys(B, std::time::Duration::from_secs(120), true);
            assert!(!look.exact && look.keys.contains(&21), "{look:?}");
            // (All of it, unless the PC had no memory to spare for that: then it says so.)
            assert!(look.later >= (BYTES - PAGE) as u64 || !look.whole, "{look:?}");
            assert!(VirtualFree(at as *mut _, 0, MEM_RELEASE) != 0);
        }
    }

    #[test]
    fn a_look_ends_when_its_time_is_up() {
        let look = find_keys(B, std::time::Duration::ZERO, false);
        assert!(!look.whole && look.keys.is_empty() && look.read == 0, "{look:?}");
    }
}
