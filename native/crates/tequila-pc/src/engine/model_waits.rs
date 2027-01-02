//! A model that waits for another one asks for it again when it does not come. Title 1.0.2.1 only.
//!
//! The engine sets a new model aside while it has an addition that names another model, until that one is there: it says to whoever looks such a model up
//! that there is none, and nothing is made of it. Once a frame it asks each of them whether it may go ([`MAY_GO`]). At the first such question the other
//! model is asked for, and never again. If the engine does not have that yet, it asks for the one file it knows to describe it, and then waits for that
//! file, even when the model has long come with another one. A place of the map has its things made once, when it comes near, and leaves out those whose
//! model is aside at that moment: they are missing until the player has been far away. In 2 of 16 starts the motel's rooms had no nightstands because of
//! that, though what lay on them was there. (The other model was there 0.4 seconds before the first room, its file a second after the last.)
//!
//! So a model may go as soon as the one it names is there, whichever file that came with ([`may_go`]), and what anybody else asked for is there then
//! too ([`has_come`]). That is what the engine does itself when the other one comes first.
//!
//! What has not come at all within ten seconds is given back, which is what the engine does when it needs it no more. Half a second later, when nothing
//! is left of it, the engine's own question asks anew. It is given twice the time then, and so on up to 80 seconds, for a file that is only slow must not
//! begin anew for ever.
//!
//! This goes for every model that waits, whichever it is. The log says which one waited, for which, and what the engine has of that. With
//! `LARP_MODEL_WAITS=tell` it only says so, and with `0` the engine's own is left as it is.
//!
//! The time is the engine's clock, which stands still while the game is paused.
//!
//! From NEAT (`model_waits.rs`, ff5fba5, 521f11f, 08cc850, GPL-3.0-or-later). Here no lock of ours is held while the engine's functions run.
//!
//! Where the engine has its models and how it numbers their files is also in VISE's documents, by letilav0 (https://github.com/letilav0/vise, MIT), and
//! how it says that a file is loaded in those of whibwhi, by excorvus (GPL-3.0-or-later). No code of theirs is used.
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};

use crate::title::{get, put};

/// `(description)`: whether a model that is set aside may go. It finds the addition and asks [`IS_THERE`].
const MAY_GO: (usize, &[u8]) = (0x6E_2EB0, &[0x48, 0x83, 0xEC, 0x28, 0x8B, 0x15, 0x12, 0xB8, 0x2B, 0x09, 0x48, 0x83, 0xC1, 0x10]);
/// `(addition)`: whether what it names is there. Asks for that if nobody has. (If the engine knows neither the other one nor a file that describes it, it
/// stops there at a breakpoint.)
const IS_THERE: (usize, &[u8]) = (0x6E_2ED0, &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x80, 0x3D]);
/// Where the engine goes through all it was asked for and has not got yet, once a frame, right after those that are set aside: it asks [`LOADED_BY`] of
/// the file of each. If that is loaded it looks the model up, and if it finds it, counts it up, says that it is there and gives the file back.
const HAS_COME: (usize, &[u8; 5]) = (0x258_B081, &[0xE8, 0x8A, 0xFB, 0x8E, 0x02]);
/// `(file)`: whether what stands there for a file is one that is loaded.
const LOADED_BY: usize = 0x4E7_AC10;
/// How the engine's functions that are called here begin.
const CALLED: [(usize, &[u8]); 7] = [
    (LOADED_BY, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x8B]),
    (ADDITION, &[0xE9, 0x0B, 0x00, 0x00, 0x00, 0xCC, 0xCC, 0xCC]),
    (GIVE_BACK, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B]),
    (LOOK_UP, &[0x56, 0x57, 0x55, 0x53, 0x48, 0x85, 0xC9, 0x74]),
    (DESCRIBED_BY, &[0x56, 0x57, 0x53, 0x44, 0x8B, 0x0D]),
    (NUMBER, &[0x41, 0x81, 0xE0, 0xFF, 0xFF, 0x3F, 0x00, 0x41]),
    (LOADED, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x8B, 0x31]),
];
/// What was asked for begins with the model's name, and its file stands so many bytes behind that.
const ITS_FILE: usize = 0xC;
/// The number of the kind of addition that sets a model aside, and `(description + 0x10, kind)`: the one of that kind.
const KIND: usize = 0x999_E6CC;
const ADDITION: usize = 0x4E8_F430;
/// `(asked)`: gives back what was asked for.
const GIVE_BACK: usize = 0x501_E9E0;
/// `(name, place, also)`: a model's description, by its name; none (nought) if it is set aside, unless `also`.
const LOOK_UP: usize = 0xB_F810;
/// `(place, name)`: the place of the file that describes a model, and the first number of all such files.
const DESCRIBED_BY: usize = 0xE2_A370;
const FIRST: usize = 0x7C2_1AD0;
/// `(first, number, place)`: the number the engine streams a file by.
const NUMBER: usize = 0x4D9_EDB0;
/// `(number)`: the file is loaded, and what is in it is in its place.
const LOADED: usize = 0x4DA_2360;
/// No place, among those of models and those of files.
const NO_PLACE: u32 = 0x3F_FFFF;
/// Milliseconds, but not while the game is paused.
const CLOCK: usize = 0xA94_3768;

/// In a description: the model's name. In the addition: the name of the other one, and what was asked for (nought: nothing yet).
const NAME: usize = 0x60;
const OTHER: usize = 0x38;
const ASKED: usize = 0x48;

/// So long it waits (ms) before it asks again, each time twice as long, so many times. And before it says so if the other one is there.
const PATIENCE: u32 = 10_000;
const DOUBLED: u32 = 3;
const THERE: u32 = 1_000;
/// Between giving back and asking anew: the engine clears away what nobody wants once a frame.
const REST: u32 = 500;
/// Lines on the log, at the most.
const TOLD: usize = 256;

static BASE: AtomicUsize = AtomicUsize::new(0);
static MENDS: AtomicBool = AtomicBool::new(false);
static BOOK: Mutex<Book> = Mutex::new(Book(None));

/// One that waits: its name and the other's.
type Names = [u64; 2];

#[derive(Debug, Clone, Copy, PartialEq)]
struct Wait {
    names: Names,
    /// When it was first asked for, and when last.
    first: u32,
    since: u32,
    times: u32,
    /// When it was given back, if it has not been asked for since.
    back: Option<u32>,
    /// When the engine last asked about it.
    seen: u32,
}

/// Those that wait, by where they are described.
struct Book(Option<HashMap<usize, Wait>>);

impl Book {
    fn all(&mut self) -> &mut HashMap<usize, Wait> {
        self.0.get_or_insert_default()
    }

    /// Whether the engine may ask about it now. `asked`: it has asked for the other one.
    fn may_ask(&mut self, at: usize, names: Names, asked: bool, now: u32) -> bool {
        let all = self.all();
        let Some(wait) = all.get_mut(&at) else { return true };
        match wait.back {
            Some(back) if wait.names == names && !asked => {
                if now.wrapping_sub(back) < REST {
                    return false;
                }
                (wait.back, wait.since) = (None, now);
            }
            // (Another model's description is in the place of the one that was there, or the same one's once more.)
            _ if wait.names != names || !asked => drop(all.remove(&at)),
            _ => {}
        }
        true
    }

    /// The other one is not there. If that has been so for too long: since when, and for which time.
    fn late(&mut self, at: usize, names: Names, now: u32, there: bool) -> Option<(u32, u32)> {
        let all = self.all();
        if !all.contains_key(&at) && all.len() >= 1024 {
            all.retain(|_, wait| now.wrapping_sub(wait.seen) < PATIENCE);
        }
        let wait = all.entry(at).or_insert(Wait { names, first: now, since: now, times: 0, back: None, seen: now });
        wait.seen = now;
        let waited = now.wrapping_sub(wait.since);
        if waited < THERE || waited < PATIENCE << wait.times.min(DOUBLED) && !there {
            return None;
        }
        wait.times += 1;
        wait.since = now;
        Some((now.wrapping_sub(wait.first), wait.times))
    }

    fn given_back(&mut self, at: usize, now: u32) {
        if let Some(wait) = self.all().get_mut(&at) {
            wait.back = Some(now);
        }
    }

    /// It may go. How long it has waited.
    fn gone(&mut self, at: usize, now: u32) -> u32 {
        self.all().remove(&at).map_or(0, |wait| now.wrapping_sub(wait.first))
    }
}

fn book() -> MutexGuard<'static, Book> {
    BOOK.lock().unwrap_or_else(|e| e.into_inner())
}

/// The file that describes a model.
#[derive(Debug, Clone, Copy, PartialEq)]
struct File {
    /// The engine streams it by this.
    number: u32,
    /// It is in memory, and what is in it is in its place.
    loaded: bool,
}

/// The file that describes this model, if the engine knows one.
///
/// # Safety
/// `base` is where the title of this build runs, and this is one of its own threads, at a place where it looks models up.
unsafe fn described_by(base: usize, model: u64) -> Option<File> {
    // SAFETY: functions of the engine's that only read, with what it gives them (title+0x258D130).
    unsafe {
        let mut place = NO_PLACE;
        std::mem::transmute::<usize, extern "system" fn(*mut u32, u64) -> u64>(base + DESCRIBED_BY)(&mut place, model);
        if place & NO_PLACE == NO_PLACE {
            return None;
        }
        let mut number = 0;
        std::mem::transmute::<usize, extern "system" fn(u32, *mut u32, u32) -> u64>(base + NUMBER)(get(base + FIRST), &mut number, place);
        Some(File { number, loaded: is_loaded(base, number) })
    }
}

/// Whether the file the engine streams by this number is loaded.
///
/// # Safety
/// As [`described_by`].
unsafe fn is_loaded(base: usize, number: u32) -> bool {
    // SAFETY: a function of the engine's that only reads, with a word of ours.
    unsafe { std::mem::transmute::<usize, extern "system" fn(*const u32) -> u8>(base + LOADED)(&number) != 0 }
}

/// Whether the engine has a model of this name, `also` one that is set aside.
///
/// # Safety
/// As [`described_by`].
unsafe fn is_known(base: usize, model: u64, also: bool) -> bool {
    let mut place = NO_PLACE;
    // SAFETY: as above.
    let at = unsafe { std::mem::transmute::<usize, extern "system" fn(u64, *mut u32, u8) -> u64>(base + LOOK_UP)(model, &mut place, also.into()) };
    at != 0 && place & NO_PLACE != NO_PLACE
}

/// Whether the engine can be asked for a model of this name. It stops at a breakpoint if it finds nothing.
///
/// # Safety
/// As [`described_by`].
unsafe fn can_be_asked_for(base: usize, model: u64) -> bool {
    // SAFETY: by contract.
    unsafe { is_known(base, model, false) || described_by(base, model).is_some() }
}

/// In the place of [`MAY_GO`].
extern "system" fn may_go(description: usize) -> u8 {
    let base = BASE.load(Relaxed);
    // SAFETY: the engine's functions with what it gives them, in its order, on its thread; a living description of its own, and that one's addition.
    unsafe {
        let addition = std::mem::transmute::<usize, extern "system" fn(usize, u32) -> usize>(base + ADDITION)(description + 0x10, get(base + KIND));
        if addition == 0 {
            return 1;
        }
        let names: Names = [get(description + NAME), get(addition + OTHER)];
        let now: u32 = get(base + CLOCK);
        let asked = get::<u64>(addition + ASKED) != 0;
        if !book().may_ask(description, names, asked, now) {
            return 0;
        }
        let mends = MENDS.load(Relaxed);
        if mends && !asked && names[1] != 0 && !can_be_asked_for(base, names[1]) {
            return 0;
        }
        let yes = std::mem::transmute::<usize, extern "system" fn(usize) -> u8>(base + IS_THERE.0)(addition);
        if yes != 0 {
            book().gone(description, now);
            return yes;
        }
        // (The engine asks for nothing until it has begun.)
        if get::<u64>(addition + ASKED) == 0 {
            return 0;
        }
        let there = is_known(base, names[1], false);
        if mends && there {
            let waited = book().gone(description, now);
            if waited != 0 && LINES.fetch_add(1, Relaxed) < TOLD {
                let [model, other] = names;
                tracing::info!("the engine: the model {model:016x} may go after {waited} ms: {other:016x} is there, though not by the file it was asked of");
            }
            return 1;
        }
        let late = book().late(description, names, now, there);
        if let Some((waited, times)) = late {
            if mends {
                std::mem::transmute::<usize, extern "system" fn(usize) -> u64>(base + GIVE_BACK)(addition + ASKED);
                put(addition + ASKED, 0u64);
                book().given_back(description, now);
            }
            tell(base, names, waited, times, mends);
        }
        0
    }
}

/// In the place of the call at [`HAS_COME`]: also yes if the model is there and its file is not.
extern "system" fn has_come(file: usize) -> u8 {
    let base = BASE.load(Relaxed);
    // SAFETY: the engine's function with what it was called with, which stands in what somebody asked for, and that one's lock is held.
    unsafe {
        match std::mem::transmute::<usize, extern "system" fn(usize) -> u8>(base + LOADED_BY)(file) {
            0 => is_known(base, get(file - ITS_FILE), false).into(),
            yes => yes,
        }
    }
}

static LINES: AtomicUsize = AtomicUsize::new(0);

/// # Safety
/// As [`described_by`].
unsafe fn tell(base: usize, [model, other]: Names, waited: u32, times: u32, mends: bool) {
    if LINES.fetch_add(1, Relaxed) >= TOLD {
        return;
    }
    // SAFETY: by contract.
    let (there, known, file) = unsafe { (is_known(base, other, false), is_known(base, other, true), described_by(base, other)) };
    let has = if there { "is there" } else if known { "is set aside itself" } else { "is not there" };
    let file = file.map_or("no file is known to describe it".into(), |File { number, loaded }| {
        format!("the file that describes it ({number:#x}) is {}loaded", if loaded { "" } else { "not " })
    });
    let does = if mends { format!("it is asked for again ({times})") } else { "it is left at that".into() };
    tracing::warn!("the engine: the model {model:016x} has waited {waited} ms for {other:016x}, which {has}; {file}; {does}");
}

/// The first of the places relied on that has other code.
///
/// # Safety
/// The program is mapped at `base`.
unsafe fn other_code(base: usize) -> Option<usize> {
    let has = |&(rva, code): &(usize, &[u8])| {
        // SAFETY: by contract.
        unsafe { std::slice::from_raw_parts((base + rva) as *const u8, code.len()) == code }
    };
    [MAY_GO, IS_THERE, (HAS_COME.0, HAS_COME.1)].iter().chain(&CALLED).find(|place| !has(place)).map(|place| place.0)
}

/// # Safety
/// As [`super::install`].
pub(super) unsafe fn install(base: usize) {
    let mends = match std::env::var("LARP_MODEL_WAITS") {
        Ok(tell) if tell.trim().eq_ignore_ascii_case("tell") => false,
        _ if super::enabled("LARP_MODEL_WAITS") => true,
        _ => return tracing::info!("the engine: a model that waits for another one waits for its file (LARP_MODEL_WAITS)"),
    };
    // SAFETY: by contract; each place has the code that is expected, and what goes there is called as that is.
    let put_in = unsafe {
        if let Some(rva) = other_code(base) {
            Err(format!("another code at +{rva:#x}"))
        } else {
            BASE.store(base, Relaxed);
            MENDS.store(mends, Relaxed);
            let comes = if mends { larp_loader::call_site(base + HAS_COME.0, HAS_COME.1, has_come as *const () as usize) } else { Ok(()) };
            comes.and_then(|()| larp_loader::replace(base + MAY_GO.0, MAY_GO.1, may_go as *const () as usize)).map_err(|e| e.to_string())
        }
    };
    if let Err(why) = put_in {
        return tracing::warn!("the engine: a model that waits for another one waits for its file, and asks for it only once: {why}");
    }
    let does = if mends { "goes as soon as that is there, and asks for it again when it does not come" } else { "is told about when it does not come" };
    tracing::info!("the engine: a model that waits for another one {does} (LARP_MODEL_WAITS)");
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: usize = 0x5000;
    const NAMES: Names = [0xA, 0xB];

    /// Runs the engine's question every 16 ms from `now` on, as [`may_go`] does, for something that never comes; when it was given back and asked for.
    fn never_comes(book: &mut Book, now: u32, ms: u32, there: bool) -> (Vec<u32>, Vec<u32>) {
        let (mut back, mut asks, mut asked) = (Vec::new(), Vec::new(), false);
        for after in (0..ms).step_by(16) {
            let now = now.wrapping_add(after);
            if !book.may_ask(AT, NAMES, asked, now) {
                continue;
            }
            if !std::mem::replace(&mut asked, true) {
                asks.push(after);
            }
            if book.late(AT, NAMES, now, there).is_some() {
                asked = false;
                book.given_back(AT, now);
                back.push(after);
            }
        }
        (back, asks)
    }

    #[test]
    fn what_does_not_come_is_asked_for_again_and_given_more_time_each_time() {
        // (Also when the clock goes round.)
        for begins in [0, 1u32.wrapping_neg() - 12_000] {
            let (back, asks) = never_comes(&mut Book(None), begins, 330_000, false);
            assert_eq!(asks.len(), back.len() + 1);
            let waited: Vec<u32> = back.iter().zip(&asks).map(|(back, asked)| (back - asked) / 1000).collect();
            assert_eq!(waited, [10, 20, 40, 80, 80, 80]);
            let rested: Vec<u32> = asks[1..].iter().zip(&back).map(|(asked, back)| asked - back).collect();
            assert!(rested.iter().all(|rest| (REST..REST + 16).contains(rest)), "{rested:?}");
        }
    }

    #[test]
    fn what_is_there_and_not_said_to_be_is_asked_for_again_soon() {
        let (back, _) = never_comes(&mut Book(None), 0, 2_000, true);
        assert_eq!(back.len(), 1);
        assert!((THERE..THERE + 16).contains(&back[0]));
    }

    #[test]
    fn what_comes_in_time_is_left_alone() {
        let mut book = Book(None);
        assert!(book.may_ask(AT, NAMES, false, 0));
        assert_eq!(book.late(AT, NAMES, 0, false), None);
        assert_eq!(book.late(AT, NAMES, PATIENCE - 1, false), None);
        assert_eq!(book.gone(AT, PATIENCE), PATIENCE);
        assert!(book.all().is_empty());
        assert_eq!(book.gone(AT, PATIENCE), 0);
    }

    #[test]
    fn another_model_in_the_same_place_begins_anew() {
        let mut book = Book(None);
        assert_eq!(book.late(AT, NAMES, 0, false), None);
        // The same one, made anew: it has asked for nothing yet.
        assert!(book.may_ask(AT, NAMES, false, 9_000));
        assert_eq!(book.late(AT, NAMES, 9_000, false), None);
        assert_eq!(book.late(AT, NAMES, 12_000, false), None);
        assert!(book.may_ask(AT, [0xC, 0xB], true, 18_000));
        assert_eq!(book.late(AT, [0xC, 0xB], 18_000, false), None);
        assert_eq!(book.late(AT, [0xC, 0xB], 28_000, false), Some((10_000, 1)));
        // While it rests, another one comes there: that may ask at once.
        book.given_back(AT, 28_000);
        assert!(!book.may_ask(AT, [0xC, 0xB], false, 28_100));
        assert!(book.may_ask(AT, NAMES, false, 28_100));
    }

    #[test]
    fn the_book_forgets_those_nobody_asks_about() {
        let mut book = Book(None);
        assert!((0..1024).all(|n| book.late(n, NAMES, 0, false).is_none()));
        assert_eq!(book.late(5, NAMES, 9_000, false), None);
        book.late(2000, NAMES, PATIENCE, false);
        assert_eq!(book.all().len(), 2);
    }

    /// Memory as large as the engine's program, for as long as the tests run.
    struct Image {
        base: usize,
    }

    impl Image {
        fn new(bytes: usize) -> Image {
            use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
            // SAFETY: memory of the test's own.
            let base = unsafe { VirtualAlloc(std::ptr::null(), bytes, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE) } as usize;
            assert_ne!(base, 0);
            Image { base }
        }

        fn put(&self, rva: usize, bytes: &[u8]) {
            // SAFETY: inside the test's memory.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), (self.base + rva) as *mut u8, bytes.len()) };
        }
    }

    #[test]
    fn another_code_anywhere_is_seen() {
        let image = Image::new(LOADED_BY.max(GIVE_BACK) + 0x1000);
        for (rva, code) in [MAY_GO, IS_THERE, (HAS_COME.0, HAS_COME.1)].iter().chain(&CALLED) {
            image.put(*rva, code);
        }
        // SAFETY: the test's memory.
        let other = || unsafe { other_code(image.base) };
        assert_eq!(other(), None);
        for (rva, code) in [MAY_GO, IS_THERE, (HAS_COME.0, HAS_COME.1)].iter().chain(&CALLED) {
            image.put(*rva, &[code[0] ^ 1]);
            assert_eq!(other(), Some(*rva));
            image.put(*rva, code);
        }
    }

    /// The engine's functions, as they are called, in memory laid out as the engine's.
    #[test]
    fn it_gives_back_and_lets_the_engine_ask() {
        static CALLS: Mutex<Vec<(&str, u64)>> = Mutex::new(Vec::new());
        static ADDED: AtomicUsize = AtomicUsize::new(0);
        static COMES: AtomicBool = AtomicBool::new(false);
        static DESCRIBED: AtomicBool = AtomicBool::new(true);
        static KNOWN: AtomicBool = AtomicBool::new(false);
        fn note(what: &'static str, a: u64) {
            CALLS.lock().unwrap().push((what, a));
        }
        extern "system" fn addition(chain: usize, kind: u32) -> usize {
            assert_eq!(kind, 77);
            if chain == ADDED.load(Relaxed) + 0x10 { ADDED.load(Relaxed) + 0x200 } else { 0 }
        }
        extern "system" fn is_there(addition: usize) -> u8 {
            // SAFETY: the test's addition.
            unsafe {
                if get::<u64>(addition + ASKED) == 0 {
                    note("ask", get(addition + OTHER));
                    put(addition + ASKED, get::<u64>(addition + OTHER));
                }
            }
            COMES.load(Relaxed).into()
        }
        extern "system" fn give_back(asked: usize) -> u64 {
            // SAFETY: as above.
            note("give back", unsafe { get(asked) });
            0
        }
        extern "system" fn look_up(model: u64, place: *mut u32, _: u8) -> u64 {
            assert_eq!(model, 0xB);
            if !KNOWN.load(Relaxed) {
                return 0;
            }
            // SAFETY: the caller's word.
            unsafe { *place = 9 };
            1
        }
        extern "system" fn loaded_by(file: *const u32) -> u8 {
            // SAFETY: as above.
            (unsafe { *file } == 0x1000_0007).into()
        }
        extern "system" fn described_by(place: *mut u32, model: u64) -> u64 {
            assert_eq!(model, 0xB);
            // SAFETY: the caller's word.
            unsafe { *place = if DESCRIBED.load(Relaxed) { 6 } else { NO_PLACE } };
            0
        }
        extern "system" fn number(first: u32, number: *mut u32, place: u32) -> u64 {
            // SAFETY: as above.
            unsafe { *number = first + place };
            0
        }
        extern "system" fn loaded(number: *const u32) -> u8 {
            // SAFETY: as above.
            assert_eq!(unsafe { *number }, 1006);
            0
        }
        let image = Image::new(CLOCK + 0x1000);
        for (rva, stand_in) in [
            (ADDITION, addition as *const () as usize),
            (GIVE_BACK, give_back as *const () as usize),
            (LOOK_UP, look_up as *const () as usize),
            (DESCRIBED_BY, described_by as *const () as usize),
            (NUMBER, number as *const () as usize),
            (LOADED, loaded as *const () as usize),
            (LOADED_BY, loaded_by as *const () as usize),
        ] {
            image.put(rva, &[&[0xFF, 0x25, 0, 0, 0, 0][..], &stand_in.to_le_bytes()].concat());
        }
        image.put(MAY_GO.0, MAY_GO.1);
        image.put(IS_THERE.0, &[&[0xFF, 0x25, 0, 0, 0, 0][..], &(is_there as *const () as usize).to_le_bytes()].concat());
        image.put(KIND, &77u32.to_le_bytes());
        image.put(FIRST, &1000u32.to_le_bytes());
        // A description, and 0x200 behind it its addition.
        let described = image.base + 0x10_0000;
        image.put(0x10_0000, &[0; 0x300]);
        image.put(0x10_0000 + NAME, &0xAu64.to_le_bytes());
        image.put(0x10_0200 + OTHER, &0xBu64.to_le_bytes());
        ADDED.store(described, Relaxed);
        BASE.store(image.base, Relaxed);
        // SAFETY: the stand-ins above are what it calls.
        let file = unsafe { super::described_by(image.base, 0xB) };
        assert_eq!(file, Some(File { number: 1006, loaded: false }));
        let ask_at = |ms: u32, mends| {
            MENDS.store(mends, Relaxed);
            image.put(CLOCK, &ms.to_le_bytes());
            (may_go(described), std::mem::take(&mut *CALLS.lock().unwrap()))
        };
        assert_eq!(ask_at(0, true), (0, vec![("ask", 0xB)]));
        assert_eq!(ask_at(9_999, true), (0, vec![]));
        assert_eq!(ask_at(10_000, true), (0, vec![("give back", 0xB)]));
        assert_eq!(ask_at(10_499, true), (0, vec![]));
        // While nothing is known that could be asked for, the engine is not let to its breakpoint.
        DESCRIBED.store(false, Relaxed);
        assert_eq!(ask_at(10_500, true), (0, vec![]));
        DESCRIBED.store(true, Relaxed);
        assert_eq!(ask_at(10_516, true), (0, vec![("ask", 0xB)]));
        // Only told: nothing is given back, and it does not go before the engine says so.
        assert_eq!(ask_at(99_000, false), (0, vec![]));
        // What somebody asked for: there once its file is loaded, or the model has come with another one.
        let asked_for = image.base + 0x10_0280;
        image.put(0x10_0280, &0xBu64.to_le_bytes());
        for (file, known, there) in [(0x1000_0006u32, false, 0), (0x1000_0007, false, 1), (0x1000_0006, true, 1)] {
            image.put(0x10_0280 + ITS_FILE, &file.to_le_bytes());
            KNOWN.store(known, Relaxed);
            assert_eq!(has_come(asked_for + ITS_FILE), there);
        }
        // The other one is there now. The engine waits for its file, and we do not.
        assert_eq!(ask_at(99_016, false), (0, vec![]));
        assert_eq!(ask_at(99_032, true), (1, vec![]));
        assert!(BOOK.lock().unwrap().all().is_empty());
        COMES.store(true, Relaxed);
        assert_eq!(ask_at(99_048, true), (1, vec![]));
    }
}
