// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from EngineHook dfd0ad8 (crates/enginehook-adapter/src/map_instances/).
//! Fires on the parts of a map object that has moved, or is hidden, burn where the part is.
//!
//! A map object can be a list of instances, 64 bytes each. As it loads, the title makes one buffer over that list (+0x4e95c80) for the shaders of fires
//! that burn on the instances. The buffer is the list's own memory, and the title says of it that only the card reads it: on the console, where both
//! have one memory, an instance the title moves later is moved for the fire too. Here such a buffer gets a copy on the card once, when it is made
//! ([`crate::render`]'s `buffers.rs`), and the title writes to the list without a lock. So the fire stayed where the list had been as it was loaded.
//!
//! The title notes each instance it has moved (+0x4fcba90), and one function hides an instance far below the map or brings it back (+0xa124e0). Both set
//! a bit for the object here. One place gives the buffer to a draw (+0xdd8445): if the bit is set there, the list is said to be written, by the title's
//! own end of a lock (+0x4e8abe0), and goes to the card as everything else does that is written under one. A list that did not change costs a look at
//! one bit for each such fire; nothing is copied each frame.
//!
//! EngineHook ends the game where an object or a list is not as it should be. Here that list is left as it is on the card, and the log says so.
//! `LARP_TITLE_CAP_EH=0` leaves this out.

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::AcqRel, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};

use super::title_cap_eh;
use super::title_code::{self, Site};
use super::image;
use crate::title::get;

/// `(object, instance)`: notes that the instance was moved. It begins with `mov r8, [rip + ..]`, the pointer to the pool of objects.
const MOVED: Site = Site { at: 0x4FC_BA90, bytes: &[0x4C, 0x8B, 0x05, 0xB1, 0x0E, 0xA2, 0x05] };
const POOL: usize = 0xA9E_C948;
/// `(object, part, down)`: hides the instance the part stands for, or brings it back. It begins with `mov rax, [rcx + 80h]`, the object's parent.
const HIDES: Site = Site { at: 0xA1_24E0, bytes: &[0x48, 0x8B, 0x81, 0x80, 0, 0, 0] };
/// When it does so, which [`hidden`] looks at as well: two flags at +0x94, the list at +0x110, how many parts (+0x88) and their instances (+0x80).
const HIDES_IF: Site = Site {
    at: 0xA1_24F0,
    bytes: &[
        0xF6, 0x81, 0x94, 0, 0, 0, 0x01, 0x74, 0x7A, 0xF6, 0x80, 0x94, 0, 0, 0, 0x02, 0x74, 0x71, 0x48, 0x8B, 0x89, 0x10, 0x01, 0, 0, 0x44, 0x0F, 0xB7, 0x89, 0x88,
        0, 0, 0, 0x41, 0x39, 0xD1, 0x76, 0x5D, 0x48, 0x8B, 0x89, 0x80, 0, 0, 0, 0x89, 0xD2, 0x48, 0x0F, 0xBF, 0x0C, 0x51, 0x48, 0x85, 0xC9, 0x78, 0x4A,
    ],
};
/// The only call of the function that puts a fire's draw together (+0xdda4f0), and the call that function begins with, by which it finds the object.
const DRAWS: (Site, [u8; 5]) = (Site { at: 0xDD_8445, bytes: &DRAWS_CALL }, DRAWS_CALL);
const DRAWS_CALL: [u8; 5] = [0xE8, 0xA6, 0x20, 0, 0];
const DRAWN: usize = 0xDD_A4F0;
const FINDS: Site = Site { at: 0xDD_A51C, bytes: &[0xE8, 0x1F, 0x0E, 0x32, 0x04] };
const FOUND: usize = 0x50F_B340;
/// The end of a lock on a buffer, which the renderer listens to: `mov r8, rcx; mov rcx, [rcx + 10h]; test rcx, rcx; jnz ..; ret`. It does nothing
/// itself where the lock has nothing to unmap. (The renderer changes how it begins, so these bytes are only looked at by the tests.)
const UNLOCK: Site = Site { at: 0x4E8_ABE0, bytes: &[0x49, 0x89, 0xC8, 0x48, 0x8B, 0x49, 0x10, 0x48, 0x85, 0xC9, 0x75, 0x01, 0xC3] };

/// Of a fire: how many burn on instances, and the number its object is found by.
const FIRE_INSTANCES: usize = 0x238;
const FIRE_OBJECT: usize = 0x270;
/// Of an object: the one it is a part of, how the two hang together, and its list.
const PARENT: usize = 0x80;
const FLAGS: usize = 0x94;
const LIST: usize = 0x110;
/// The object stands for instances of its parent; some of the parent's instances have an object that stands for them.
const STANDS: u8 = 1;
const STOOD_FOR: u8 = 2;
/// Of a list: which of the parent's instances each part stands for (below nought: none), how many parts, the instances, how many, and the buffer.
const PLACES: usize = 0x80;
const PARTS: usize = 0x88;
const INSTANCES: usize = 0x90;
const NUMBER: usize = 0x98;
const BUFFER: usize = 0x158;
const INSTANCE: u32 = 64;

/// The numbers an object can have in the pool: 17 bits, all set means none.
const OBJECTS: usize = 0x1_FFFF;

static BASE: AtomicUsize = AtomicUsize::new(0);
static O_MOVED: AtomicUsize = AtomicUsize::new(0);
static O_HIDES: AtomicUsize = AtomicUsize::new(0);
static SENT: AtomicU64 = AtomicU64::new(0);
static LEFT: AtomicU64 = AtomicU64::new(0);

/// A bit for each object of the pool: its list was written since it last went to the card. One that leaves the pool may leave its bit behind; the next
/// in its place then sends its list once for nothing.
struct Marks([AtomicU32; OBJECTS.div_ceil(32)]);

static MARKS: Marks = Marks::new();

impl Marks {
    const fn new() -> Self {
        Self([const { AtomicU32::new(0) }; OBJECTS.div_ceil(32)])
    }

    /// After the title has written.
    fn set(&self, object: usize) {
        self.0[object / 32].fetch_or(1 << (object % 32), Release);
    }

    /// Whether it is set.
    fn is_set(&self, object: usize) -> bool {
        self.0[object / 32].load(Acquire) & 1 << (object % 32) != 0
    }

    /// Before the list is read: what is written meanwhile sets it again.
    fn clear(&self, object: usize) {
        self.0[object / 32].fetch_and(!(1 << (object % 32)), AcqRel);
    }
}

/// The title's pool of objects: where the first is, and how far it is to the next.
#[derive(Clone, Copy)]
struct Pool {
    first: usize,
    step: usize,
}

impl Pool {
    /// # Safety
    /// `base` is this build's program.
    unsafe fn of(base: usize) -> Pool {
        // SAFETY: the title's variable; the pool behind it stays to the end.
        unsafe {
            match get::<usize>(base + POOL) {
                0 => Pool { first: 0, step: 0 },
                pool => Pool { first: get(pool), step: get::<u32>(pool + 8) as usize },
            }
        }
    }

    /// An object's number, as the title works it out.
    fn number(self, object: usize) -> Option<usize> {
        let at = object.checked_sub(self.first)?;
        (self.step != 0 && at.is_multiple_of(self.step) && at / self.step < OBJECTS).then(|| at / self.step)
    }
}

/// A list and the buffer object over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct List {
    buffer: usize,
    at: usize,
    bytes: u32,
}

/// The list of `object`, or none if it has no buffer (a fire is drawn without one then).
///
/// # Safety
/// `object` is an object of the title's, alive for the call.
unsafe fn list(object: usize) -> Result<Option<List>, &'static str> {
    // SAFETY: by contract; these are the title's own steps to the buffer (+0xdda525).
    unsafe {
        let list = get::<usize>(object + LIST);
        let holder = if list == 0 { 0 } else { get::<usize>(list + BUFFER) };
        let buffer = if holder == 0 { 0 } else { get::<usize>(holder) };
        if buffer == 0 {
            return Ok(None);
        }
        let (at, bytes) = (get::<usize>(list + INSTANCES), u32::from(get::<u16>(list + NUMBER)) * INSTANCE);
        // (Of a buffer object: how many elements, their length in twelve bits, and its memory.)
        let holds = u64::from(get::<u32>(buffer + 8)) * u64::from(get::<u16>(buffer + 0xC) & 0xFFF);
        if bytes == 0 || holds != u64::from(bytes) {
            return Err("it is not as long as its buffer");
        }
        if at == 0 || get::<usize>(buffer + 0x18) != at {
            return Err("its buffer lies elsewhere");
        }
        Ok(Some(List { buffer, at, bytes }))
    }
}

/// Has `send` take the list of `object` if it was written since the last time.
///
/// # Safety
/// As [`list`].
unsafe fn again(marks: &Marks, pool: Pool, object: usize, send: impl FnOnce(List)) -> Result<(), &'static str> {
    let Some(number) = pool.number(object).filter(|&number| marks.is_set(number)) else { return Ok(()) };
    // SAFETY: the caller's.
    let list = unsafe { list(object) };
    if let Ok(None) = list {
        return Ok(());
    }
    // (One that does not fit is said once for each time it is written, not for each draw.)
    marks.clear(number);
    if let Some(list) = list? {
        send(list);
    }
    Ok(())
}

/// The object whose list changes as part `part` of `object` is hidden or brought back, by the title's own conditions ([`HIDES_IF`]), or none.
///
/// # Safety
/// `object` is what the title calls the function with.
unsafe fn hidden(object: usize, part: u32) -> Option<usize> {
    // SAFETY: by contract: the function's own reads, in its order.
    unsafe {
        let parent = get::<usize>(object + PARENT);
        if parent == 0 || get::<u8>(object + FLAGS) & STANDS == 0 || get::<u8>(parent + FLAGS) & STOOD_FOR == 0 {
            return None;
        }
        let list = get::<usize>(object + LIST);
        if part >= u32::from(get::<u16>(list + PARTS)) {
            return None;
        }
        (get::<i16>(get::<usize>(list + PLACES) + part as usize * 2) >= 0).then_some(parent)
    }
}

/// Says that a list stays on the card as it is, at 1, 2, 4, 8, ...
fn left(object: usize, why: &str) {
    let count = LEFT.fetch_add(1, Relaxed) + 1;
    if title_code::to_say(count) {
        tracing::warn!(count, "map instances: the list of the object at {object:#x} stays on the card as it is: {why}");
    }
}

/// The list of `object` was written.
fn written(object: usize) {
    // SAFETY: set before this can be called.
    match unsafe { Pool::of(BASE.load(Acquire)) }.number(object) {
        Some(number) => MARKS.set(number),
        None => left(object, "it is not of the pool"),
    }
}

/// In front of the title's note, which it makes once it has written.
extern "system" fn moved(object: usize, instance: usize) -> usize {
    written(object);
    // SAFETY: the function whose place this took.
    let note: extern "system" fn(usize, usize) -> usize = unsafe { std::mem::transmute(O_MOVED.load(Acquire)) };
    note(object, instance)
}

/// Around the title's hiding of an instance: it looks first, as the title does, and notes it when the title has written.
extern "system" fn hides(object: usize, part: usize, down: usize) -> usize {
    // SAFETY: the function's own arguments, of which it takes the part as 32 bits; and the function whose place this took.
    let (parent, hide): (_, extern "system" fn(usize, usize, usize) -> usize) =
        unsafe { (hidden(object, part as u32), std::mem::transmute::<usize, _>(O_HIDES.load(Acquire))) };
    let answer = hide(object, part, down);
    if let Some(parent) = parent {
        written(parent);
    }
    answer
}

/// Says the buffer over a list is written, the whole of it, as the end of a lock does.
///
/// # Safety
/// `base` is this build's program, and the list's buffer object and memory live through the call.
unsafe fn unlock(base: usize, list: List) {
    const TO_WRITE: u64 = 2;
    // The memory it handed out, .., what to unmap (nothing), the bytes, from where to where (0, 0: all), the buffer; how it was locked, at +0x3c.
    let lock = [list.at as u64, 0, 0, u64::from(list.bytes), 0, 0, list.buffer as u64, TO_WRITE << 32];
    // SAFETY: the title's function for it, with 64 bytes as it knows them.
    let end: extern "system" fn(*const [u64; 8]) -> u64 = unsafe { std::mem::transmute(base + UNLOCK.at) };
    end(&lock);
    let count = SENT.fetch_add(1, Relaxed) + 1;
    if title_code::to_say(count) {
        tracing::info!(count, "map instances: a list of {} that changed is on the card again", list.bytes / INSTANCE);
    }
}

/// In place of the call that puts a fire's draw together: if instances of its object burn, their list on the card is as it is now.
extern "system" fn draws(fire: usize, draw: usize) -> usize {
    let base = BASE.load(Acquire);
    // SAFETY: the title's call for a live fire; the function called here and the one it finds the object by, with their own arguments.
    unsafe {
        if get::<u32>(fire + FIRE_INSTANCES) != 0 {
            let find: extern "system" fn(u32) -> usize = std::mem::transmute(base + FOUND);
            let object = find(get(fire + FIRE_OBJECT));
            if object != 0
                && let Err(why) = again(&MARKS, Pool::of(base), object, |list| unlock(base, list))
            {
                left(object, why);
            }
        }
        let puts: extern "system" fn(usize, usize) -> usize = std::mem::transmute(base + DRAWN);
        puts(fire, draw)
    }
}

/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: by contract; the bytes are compared, and are whole instructions no branch enters. Any of the three alone changes nothing the title does:
    // the first two set bits, and the last looks at them.
    unsafe {
        title_code::compare(base, &[&MOVED, &HIDES, &HIDES_IF, &DRAWS.0, &FINDS])?;
        BASE.store(base, Release);
        larp_loader::detour(base + MOVED.at, MOVED.bytes, &[3], moved as *const () as usize, &O_MOVED).map_err(|e| format!("+{:#x}: {e}", MOVED.at))?;
        larp_loader::detour(base + HIDES.at, HIDES.bytes, &[], hides as *const () as usize, &O_HIDES).map_err(|e| format!("+{:#x}: {e}", HIDES.at))?;
        larp_loader::call_site(base + DRAWS.0.at, &DRAWS.1, draws as *const () as usize).map_err(|e| format!("+{:#x}: {e}", DRAWS.0.at))
    }
}

/// Call before the title runs.
pub(super) fn install(hash: &str, base: usize) {
    if !title_cap_eh::wanted() || hash != image::BUILD || base == 0 {
        return;
    }
    // SAFETY: this build's program, before it runs.
    match unsafe { place(base) } {
        Ok(()) => tracing::info!("map instances: a list that changes goes to the card again for the fires on it"),
        Err(why) => tracing::warn!("map instances: a list that changes is not sent again: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::title_code::image::Image;
    use super::*;
    use std::cell::Cell;
    use std::sync::Mutex;

    const STEP: usize = 0x200;

    /// Two objects of a pool, each with a list, a buffer over it and its instances.
    struct Title {
        objects: Vec<u64>,
        lists: [Vec<u64>; 2],
        buffers: [Vec<u64>; 2],
        instances: [Vec<u64>; 2],
        _holders: [Vec<u64>; 2],
    }

    impl Title {
        fn new(number: u16, holds: u32) -> Self {
            let mut objects = vec![0u64; 2 * STEP / 8];
            let instances = [1, 2].map(|n| vec![n; usize::from(number).max(1) * 8]);
            // (The upper four bits beside an element's length are something else's.)
            let buffers = [0, 1].map(|n| {
                let mut buffer = vec![0u64; 9];
                buffer[1] = u64::from(holds) | 0xF040 << 32;
                buffer[3] = instances[n].as_ptr() as u64;
                buffer
            });
            let holders = [0, 1].map(|n| vec![buffers[n].as_ptr() as u64, 0, 0]);
            let lists = [0, 1].map(|n| {
                let mut list = vec![0u64; 0x160 / 8];
                list[INSTANCES / 8] = instances[n].as_ptr() as u64;
                list[NUMBER / 8] = u64::from(number);
                list[BUFFER / 8] = holders[n].as_ptr() as u64;
                list
            });
            for (n, list) in lists.iter().enumerate() {
                objects[(n * STEP + LIST) / 8] = list.as_ptr() as u64;
            }
            Self { objects, lists, buffers, instances, _holders: holders }
        }

        fn object(&self, n: usize) -> usize {
            self.objects.as_ptr() as usize + n * STEP
        }

        fn list(&self, n: usize) -> List {
            List { buffer: self.buffers[n].as_ptr() as usize, at: self.instances[n].as_ptr() as usize, bytes: self.instances[n].len() as u32 * 8 }
        }

        /// The first object stands for instances of the second, one for each part.
        fn hang(&mut self, places: &'static [i16]) {
            self.objects[PARENT / 8] = self.object(1) as u64;
            self.lists[0][PLACES / 8] = places.as_ptr() as u64;
            self.lists[0][PARTS / 8] = places.len() as u64;
            self.flags(STANDS, STOOD_FOR);
        }

        fn flags(&mut self, first: u8, second: u8) {
            for (n, flags) in [first, second].into_iter().enumerate() {
                self.objects[(n * STEP + FLAGS) / 8] = u64::from(flags) << 32;
            }
        }

        fn hidden(&self, part: u32) -> Option<usize> {
            // SAFETY: an object of the test's.
            unsafe { hidden(self.object(0), part) }
        }

        fn pool(&self) -> Pool {
            Pool { first: self.object(0), step: STEP }
        }

        /// What a fire on object `n` sends.
        fn fire(&self, marks: &Marks, n: usize) -> Result<Vec<List>, &'static str> {
            let mut sent = Vec::new();
            // SAFETY: an object of the test's.
            unsafe { again(marks, self.pool(), self.object(n), |list| sent.push(list)) }?;
            Ok(sent)
        }
    }

    #[test]
    fn a_list_goes_once_for_all_its_changes_and_only_its_object_s() {
        let (title, marks) = (Title::new(3, 3), Marks::new());
        assert_eq!(title.fire(&marks, 0), Ok(vec![]), "nothing was written");
        marks.set(title.pool().number(title.object(1)).unwrap());
        marks.set(1);
        assert_eq!(title.fire(&marks, 0), Ok(vec![]), "another object's");
        assert_eq!(title.fire(&marks, 1), Ok(vec![title.list(1)]), "two changes");
        assert_eq!(title.fire(&marks, 1), Ok(vec![]), "and none since");
    }

    #[test]
    fn what_is_written_while_a_list_goes_makes_it_go_again() {
        let (title, marks, times) = (Title::new(1, 1), Marks::new(), Cell::new(0));
        marks.set(0);
        for _ in 0..3 {
            // SAFETY: an object of the test's.
            unsafe {
                again(&marks, title.pool(), title.object(0), |_| {
                    if times.replace(times.get() + 1) == 0 {
                        marks.set(0);
                    }
                })
            }
            .unwrap();
        }
        assert_eq!(times.get(), 2);
    }

    #[test]
    fn a_list_that_does_not_fit_its_buffer_stays_and_is_said_once() {
        let mut lists = Vec::from([(4, 3), (3, 4), (0, 0)].map(|(number, holds)| Title::new(number, holds)));
        let mut elsewhere = Title::new(2, 2);
        elsewhere.buffers[0][3] += 64;
        lists.push(elsewhere);
        for title in lists {
            let marks = Marks::new();
            marks.set(0);
            assert!(title.fire(&marks, 0).is_err());
            assert_eq!(title.fire(&marks, 0), Ok(vec![]), "until it is written again");
        }
    }

    #[test]
    fn an_object_without_a_buffer_keeps_its_mark() {
        let (mut title, marks) = (Title::new(2, 2), Marks::new());
        marks.set(0);
        let holder = std::mem::take(&mut title.lists[0][BUFFER / 8]);
        assert_eq!((title.fire(&marks, 0), marks.is_set(0)), (Ok(vec![]), true));
        let list = std::mem::take(&mut title.objects[LIST / 8]);
        assert_eq!((title.fire(&marks, 0), marks.is_set(0)), (Ok(vec![]), true));
        title.lists[0][BUFFER / 8] = holder;
        title.objects[LIST / 8] = list;
        assert_eq!(title.fire(&marks, 0), Ok(vec![title.list(0)]), "the buffer was made since");
    }

    #[test]
    fn hiding_changes_the_parent_s_list_only_where_the_title_writes() {
        let mut title = Title::new(2, 2);
        assert_eq!(title.hidden(0), None, "no parent");
        title.hang(&[1, -1]);
        assert_eq!([0, 1, 2, u32::MAX].map(|part| title.hidden(part)), [Some(title.object(1)), None, None, None]);
        // The other bits say nothing.
        title.flags(!STANDS, STOOD_FOR);
        assert_eq!(title.hidden(0), None);
        title.flags(STANDS, !STOOD_FOR);
        assert_eq!(title.hidden(0), None);
    }

    #[test]
    fn only_whole_places_of_the_pool_have_a_number() {
        let pool = Pool { first: 0x1_0000, step: STEP };
        assert_eq!([0, 7, OBJECTS - 1].map(|n| pool.number(0x1_0000 + n * STEP)), [Some(0), Some(7), Some(OBJECTS - 1)]);
        assert_eq!([0x1_0000 - STEP, 0x1_0008, 0x1_0000 + OBJECTS * STEP].map(|at| pool.number(at)), [None; 3]);
        assert_eq!(Pool { first: 0, step: 0 }.number(0x1000), None, "no pool yet");
        // The last number has a bit of its own.
        let marks = Marks::new();
        marks.set(OBJECTS - 1);
        assert!(marks.is_set(OBJECTS - 1) && !marks.is_set(OBJECTS - 2));
    }

    #[test]
    fn no_mark_is_lost_between_writers_and_draws() {
        let (marks, taken) = (Marks::new(), AtomicU64::new(0));
        std::thread::scope(|scope| {
            for writer in 0..4 {
                let marks = &marks;
                scope.spawn(move || (0..OBJECTS).filter(|n| n % 4 == writer).for_each(|n| marks.set(n)));
            }
            scope.spawn(|| {
                while taken.load(Relaxed) != OBJECTS as u64 {
                    for n in (0..OBJECTS).filter(|&n| marks.is_set(n)) {
                        marks.clear(n);
                        taken.fetch_add(1, Relaxed);
                    }
                }
            });
        });
        assert!((0..OBJECTS).all(|n| !marks.is_set(n)));
    }

    /// The places lie in the program as they should, and lead where the names say.
    #[test]
    fn the_places_lead_to_the_functions_named() {
        let to = |site: &Site| {
            let by = i32::from_le_bytes(site.bytes[site.bytes.len() - 4..].try_into().unwrap());
            (site.at + site.bytes.len()).wrapping_add_signed(by as isize)
        };
        assert_eq!([&MOVED, &DRAWS.0, &FINDS].map(to), [POOL, DRAWN, FOUND]);
        assert_eq!(HIDES.at + HIDES.bytes.len() + 9, HIDES_IF.at, "nine bytes lie between them: a test, and a jump to the end");
        let sites = [&MOVED, &HIDES, &HIDES_IF, &DRAWS.0, &FINDS];
        // SAFETY: the test's image, which nothing runs.
        Image::new(&sites).refuses_other_code(&sites, |base| unsafe { place(base) });
    }

    /// The title's own functions on a copy of the program: an instance is hidden, one is moved, and the fires' draws after it end a lock on the buffer.
    #[test]
    #[ignore = "needs the retail image (TEQUILA_TEST_PROGRAM)"]
    fn the_retail_code_sends_a_list_after_it_was_written() {
        static LOCKS: Mutex<Vec<[u64; 8]>> = Mutex::new(Vec::new());
        static DRAWN_SO_OFTEN: AtomicU32 = AtomicU32::new(0);
        extern "system" fn ended(lock: *const [u64; 8]) -> u64 {
            // SAFETY: the 64 bytes `unlock` gives.
            LOCKS.lock().unwrap().push(unsafe { lock.read() });
            0
        }
        extern "system" fn puts(_: usize, _: usize) -> usize {
            DRAWN_SO_OFTEN.fetch_add(1, Relaxed);
            0
        }
        let base = super::super::program_tests::lay_out().base;
        let mut title = Title::new(2, 2);
        title.hang(&[1, -1]);
        // The pool behind a pointer, the title's own bits of what moved, and its table of pools by the upper bits of a handle: the first is this one,
        // whose places are all in use for the first time.
        let (places, bits) = ([0u32; 2], AtomicU32::new(0));
        let pool = [title.object(0) as u64, STEP as u64 | 2 << 32, 0, 0, 0, places.as_ptr() as u64, 0];
        // A fire: how many burn on instances, whether and how it burns, and the second object's handle.
        let mut fire = vec![0u64; 0x300 / 8];
        fire[FIRE_INSTANCES / 8] = 1;
        fire[0x2E8 / 8] = 2 << 16;
        fire[FIRE_OBJECT / 8] = 1;
        let mut draw = [0u64; 16];
        // SAFETY: the test's own copy. The end of a lock and the building of a draw are stood in for; everything else is the title's code on the
        // memory made above, which outlives the calls.
        unsafe {
            let put = |rva: usize, value: usize| ((base + rva) as *mut usize).write(value);
            assert_eq!(std::slice::from_raw_parts((base + UNLOCK.at) as *const u8, UNLOCK.bytes.len()), UNLOCK.bytes);
            put(POOL, pool.as_ptr() as usize);
            put(0x77B_E8D8, bits.as_ptr() as usize);
            put(0xABB_E7C0, pool.as_ptr() as usize);
            larp_loader::replace(base + UNLOCK.at, UNLOCK.bytes, ended as *const () as usize).unwrap();
            larp_loader::replace(base + DRAWN, &[0x55, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x53], puts as *const () as usize).unwrap();
            place(base).unwrap();
            let hide: extern "system" fn(usize, usize, usize) -> usize = std::mem::transmute(base + HIDES.at);
            let note: extern "system" fn(usize, usize) -> usize = std::mem::transmute(base + MOVED.at);
            let draws: extern "system" fn(*const u64, *mut u64) = std::mem::transmute(base + 0xDD_83D0);
            let mut sent_by = |change: &dyn Fn()| {
                LOCKS.lock().unwrap().clear();
                change();
                draws(fire.as_ptr(), draw.as_mut_ptr());
                draws(fire.as_ptr(), draw.as_mut_ptr());
                std::mem::take(&mut *LOCKS.lock().unwrap())
            };
            let list = title.list(1);
            let lock = [list.at as u64, 0, 0, 128, 0, 0, list.buffer as u64, 2 << 32];
            assert!(sent_by(&|| ()).is_empty(), "nothing was written");
            let height = || ((list.at + 64 + 0x2C) as *const f32).read_unaligned();
            let was = height();
            assert_eq!(sent_by(&|| _ = hide(title.object(0), 0, 1)), [lock], "once for the change, not for the second draw");
            let down = height();
            assert!(down < was - 100.0, "the title moved it from {was} to {down}");
            assert_eq!(sent_by(&|| _ = hide(title.object(0), 0, 0)), [lock]);
            assert!(height() > down + 100.0);
            assert!(sent_by(&|| _ = hide(title.object(0), 1, 1)).is_empty(), "a part without an instance");
            assert_eq!(sent_by(&|| _ = note(title.object(1), 0)), [lock]);
            assert_eq!((bits.load(Relaxed), DRAWN_SO_OFTEN.load(Relaxed)), (2, 10), "the title's own note, and every draw");
            fire[FIRE_INSTANCES / 8] = 0;
            fire[0x250 / 8] = 1;
            LOCKS.lock().unwrap().clear();
            note(title.object(1), 0);
            draws(fire.as_ptr(), draw.as_mut_ptr());
            assert!(LOCKS.lock().unwrap().is_empty(), "no fire burns on an instance");
        }
    }

    /// What it costs: a note of a moved instance, and a fire's look at a list that did not change.
    #[test]
    #[ignore = "measures time"]
    fn what_it_costs() {
        extern "system" fn title_s(object: usize, _: usize) -> usize {
            std::hint::black_box(object)
        }
        let title = Title::new(64, 64);
        let pool = [title.object(0) as u64, STEP as u64];
        let image = Image::new(&[]);
        image.write(POOL, &(pool.as_ptr() as u64).to_le_bytes());
        BASE.store(image.base, Release);
        O_MOVED.store(title_s as *const () as usize, Release);
        const TIMES: u32 = 10_000_000;
        let per = |f: &mut dyn FnMut()| {
            let from = std::time::Instant::now();
            (0..TIMES).for_each(|_| f());
            from.elapsed().as_secs_f64() * 1e9 / f64::from(TIMES)
        };
        let object = title.object(1);
        let alone = per(&mut || _ = std::hint::black_box(title_s(std::hint::black_box(object), 0)));
        let noted = per(&mut || _ = std::hint::black_box(moved(std::hint::black_box(object), 0)));
        MARKS.clear(1);
        let looked = per(&mut || {
            // SAFETY: an object of the test's.
            unsafe { again(&MARKS, Pool::of(image.base), std::hint::black_box(object), |_| panic!("it did not change")) }.unwrap();
        });
        println!("a note: {:.1} ns more; a look at a list that did not change: {looked:.1} ns", noted - alone);
    }
}
