//! Who uses the engine's own textures in one frame, and in which order: for the journal ([`crate::journal`]), which asks for a frame now and then.
//! A frame in which a texture is used that nothing had used for long is watched too, from that use on ([`back`]). In all others this is one look at a
//! number in memory.
//!
//! [`super::textures::Textures::used`] says that a frame had to do with a texture. It does not say when in the frame, nor whether what was in the
//! texture before still counted, and it does not hear of programs that read through a view the engine keeps for good. Here all of that is written
//! down as the lists are recorded, by list. The order is the one in which the lists go to the card, for several threads record at once.
//!
//! Not heard: a program that takes a texture by a number out of the game's own data. Whoever makes something of this has to say so.
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::textures::Tex;

/// What a list does with a texture first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum How {
    /// It is cleared as a whole, or the engine says that nothing in it counts.
    Fresh,
    /// Something is drawn or written into it. Whether that covers all of it nobody says.
    Writes,
    /// The list has to do with it, and more is not known.
    Named,
    /// What was in it is read.
    Reads,
}

/// A texture in the frame that was watched. Places are those of lists, from nought.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InFrame {
    pub(crate) id: u32,
    pub(crate) first: u32,
    pub(crate) last: u32,
    pub(crate) begins: How,
    pub(crate) lists: u32,
    /// A list for another queue than the engine's main one has to do with it: that one runs beside the others, and its place says little.
    pub(crate) aside: bool,
}

/// What bytes of a buffer are used for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum For {
    Vertices,
    Indices,
    /// A structure for rays is built from them.
    Rays,
    /// A program reads them, or can write them.
    Reads,
    Writes,
    Constants,
    Copies,
    Arguments,
}

/// Bytes a list uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bytes {
    pub(crate) what: For,
    /// Where they begin: an address of the card's own (`card`), or of the title's.
    pub(crate) at: u64,
    pub(crate) card: bool,
    pub(crate) len: u64,
    /// The program that computes with them, by its name (0: it draws, or nobody said).
    pub(crate) program: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Frame {
    /// Its number, as the textures count.
    pub(crate) number: u64,
    /// It was heard from its beginning to its end. (Else from the use of a texture on that came back, and into the next one.)
    pub(crate) whole: bool,
    /// So many lists went to the card.
    pub(crate) lists: u32,
    pub(crate) textures: Vec<InFrame>,
    /// Bytes of buffers, in no order and some of them often. Only in a whole frame, and if they were asked for.
    pub(crate) bytes: Vec<Vec<Bytes>>,
}

#[derive(Default)]
struct Heard {
    number: u64,
    whole: bool,
    lists: Vec<(u64, Vec<(u32, How)>)>,
    ran: Vec<(u64, usize)>,
    bytes: Vec<Vec<Bytes>>,
}

const NOBODY: u8 = 0;
const WATCHES: u8 = 1;
static STATE: AtomicU8 = AtomicU8::new(NOBODY);
/// So many frames later all lists of one have gone. Until then it waits, and another can be watched meanwhile.
const LATER: u32 = 2;
static WAITING: AtomicBool = AtomicBool::new(false);
static LEFT: AtomicU32 = AtomicU32::new(0);
/// The next whole frame is to be watched.
static ASKED: AtomicBool = AtomicBool::new(false);
/// Somebody wants to know of textures that come back.
static LISTENS: AtomicBool = AtomicBool::new(false);
/// Whole frames are to be asked for the bytes of buffers too, and this one is.
static WANTS_BYTES: AtomicBool = AtomicBool::new(false);
static BYTES: AtomicBool = AtomicBool::new(false);
/// Frames that were watched and nobody has taken yet, and so many of them are kept.
static OVER: Mutex<Vec<Heard>> = Mutex::new(Vec::new());
const KEPT: usize = 16;
static NUMBER: AtomicU64 = AtomicU64::new(0);
static HEARD: Mutex<All> = Mutex::new(All { now: None, wait: Vec::new() });

/// The frame that is watched, and those whose last lists are on their way to the card, with how many frames that still takes.
struct All {
    now: Option<Heard>,
    wait: Vec<(u32, Heard)>,
}

thread_local! {
    /// What this thread has recorded since its last list, and in which frame that was.
    static MINE: RefCell<(u64, Vec<(u32, How)>)> = const { RefCell::new((0, Vec::new())) };
    /// The same of bytes, and where in there the dispatch begins that is being recorded.
    static MY_BYTES: RefCell<(u64, Vec<Bytes>, usize)> = const { RefCell::new((0, Vec::new(), 0)) };
}

fn all() -> MutexGuard<'static, All> {
    HEARD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether this frame is watched.
#[inline(always)]
pub(crate) fn watching() -> bool {
    STATE.load(Relaxed) == WATCHES
}

/// Whether this frame is watched for the bytes of buffers.
#[inline(always)]
pub(crate) fn of_bytes() -> bool {
    BYTES.load(Relaxed)
}

/// The next frame is to be watched, or the first one after that which can be. `returns`: also those in which a texture comes back. `bytes`: with the
/// buffers.
pub(crate) fn ask(returns: bool, bytes: bool) {
    LISTENS.store(returns, Relaxed);
    WANTS_BYTES.store(bytes, Relaxed);
    ASKED.store(true, Relaxed);
}

/// Begins to watch, if nobody does. `left`: so many ends of frames it goes on after the next one.
fn begin(number: u64, whole: bool, left: u32) {
    let mut all = all();
    if STATE.load(Acquire) == NOBODY {
        all.now = Some(Heard { number, whole, ..Heard::default() });
        NUMBER.store(number, Relaxed);
        LEFT.store(left, Relaxed);
        BYTES.store(whole && WANTS_BYTES.load(Relaxed), Relaxed);
        STATE.store(WATCHES, Release);
    }
}

/// Whether somebody wants to know of textures that come back.
#[inline(always)]
pub(super) fn listens() -> bool {
    LISTENS.load(Relaxed)
}

/// A texture is about to be used in frame `number` that nothing had used for long: what is done with it first says whether what was in it still
/// counted. (The threads that record may be a frame ahead of the one that ends it, so this goes on into the next.)
#[cold]
pub(super) fn back(number: u64) {
    if listens() && STATE.load(Relaxed) == NOBODY {
        begin(number, false, 1);
    }
}

/// A frame of the engine's is over, and `number` begins. (On the engine's thread.)
pub(crate) fn frame(number: impl FnOnce() -> u64) {
    if WAITING.load(Relaxed) {
        let mut all = all();
        all.wait.iter_mut().for_each(|(left, _)| *left -= 1);
        let mut over = OVER.lock().unwrap_or_else(PoisonError::into_inner);
        let done = all.wait.extract_if(.., |(left, _)| *left == 0).map(|(_, heard)| heard);
        let room = KEPT.saturating_sub(over.len());
        over.extend(done.take(room));
        WAITING.store(!all.wait.is_empty(), Relaxed);
    }
    if watching() {
        if LEFT.load(Relaxed) != 0 {
            LEFT.fetch_sub(1, Relaxed);
            return;
        }
        let mut all = all();
        let heard = all.now.take();
        all.wait.extend(heard.map(|heard| (LATER, heard)));
        WAITING.store(true, Relaxed);
        BYTES.store(false, Relaxed);
        STATE.store(NOBODY, Release);
    }
    if ASKED.swap(false, Relaxed) {
        begin(number(), true, 0);
    }
}

/// Nobody writes a journal any more, if there ever was one: what is watched has no end then, so all of it goes. (On the engine's thread.)
#[inline]
pub(crate) fn nobody_asks() {
    if LISTENS.load(Relaxed) || ASKED.load(Relaxed) || watching() || WAITING.load(Relaxed) {
        stops();
    }
}

#[cold]
fn stops() {
    let mut all = all();
    LISTENS.store(false, Relaxed);
    ASKED.store(false, Relaxed);
    BYTES.store(false, Relaxed);
    STATE.store(NOBODY, Release);
    WAITING.store(false, Relaxed);
    *all = All { now: None, wait: Vec::new() };
    OVER.lock().unwrap_or_else(PoisonError::into_inner).clear();
}

/// What was watched since the last time, the oldest first.
pub(crate) fn take() -> Vec<Frame> {
    let over = std::mem::take(&mut *OVER.lock().unwrap_or_else(PoisonError::into_inner));
    over.into_iter().map(|mut heard| Frame { bytes: std::mem::take(&mut heard.bytes), ..sum(&heard) }).collect()
}

/// The list this thread records has to do with texture `id`.
#[cold]
pub(crate) fn heard(id: u32, how: How) {
    if id == 0 {
        return;
    }
    let number = NUMBER.load(Relaxed);
    MINE.with_borrow_mut(|(of, mine)| {
        if *of != number {
            (*of, _) = (number, mine.clear());
        }
        if mine.last() != Some(&(id, how)) {
            mine.push((id, how));
        }
    });
}

/// The list this thread records uses bytes of a buffer.
#[cold]
pub(super) fn bytes(what: For, at: u64, len: u64, card: bool) {
    if at == 0 || len == 0 {
        return;
    }
    let number = NUMBER.load(Relaxed);
    let new = Bytes { what, at, card, len, program: 0 };
    MY_BYTES.with_borrow_mut(|(of, mine, begins)| {
        if *of != number {
            (*of, *begins, _) = (number, 0, mine.clear());
        }
        if mine.last() != Some(&new) {
            mine.push(new);
        }
    });
}

/// The same, by what an address is asked for as ([`super::recorder::Recorder`]'s `reach`). Others are nobody's geometry, or say themselves what they are.
#[cold]
pub(super) fn reached(who: &str, at: u64, len: u64) {
    let what = match who {
        "vertices" => For::Vertices,
        "indices" => For::Indices,
        "a root address" => For::Reads,
        "a copy" | "an update" | "rows of a texture" => For::Copies,
        "arguments of the card's" => For::Arguments,
        _ => return,
    };
    bytes(what, at, len, false);
}

/// What this thread says of bytes from here on belongs to a dispatch, until its program is said ([`dispatched`]).
#[cold]
pub(super) fn dispatches() {
    MY_BYTES.with_borrow_mut(|(_, mine, begins)| *begins = mine.len());
}

#[cold]
pub(super) fn dispatched(program: u64) {
    MY_BYTES.with_borrow_mut(|(_, mine, begins)| mine.iter_mut().skip(*begins).for_each(|b| b.program = program));
}

/// A program of the list sees the texture through a view.
#[inline]
pub(super) fn seen(id: u32, unordered: bool) {
    heard(id, if unordered { How::Writes } else { How::Reads });
}

/// The engine clears a view of it. `planes`: all that it has.
#[cold]
pub(super) fn cleared(tex: &Tex, planes: bool) {
    let whole = planes && tex.title.mips == 1 && tex.title.depth == 1;
    heard(tex.id, if whole { How::Fresh } else { How::Writes });
}

/// A barrier of the engine's takes it from one layout to another; `whole`: all of it.
#[cold]
pub(super) fn barrier(id: u32, [before, after]: [u32; 2], whole: bool) {
    /// Direct3D's word for "nothing in it counts".
    const UNDEFINED: u32 = u32::MAX;
    heard(id, match after {
        _ if before == UNDEFINED && whole => How::Fresh,
        // (Reading of any kind, a test against depth, a copy out of it; and the same for one queue.)
        1 | 5 | 6 | 7 | 19 | 21 => How::Reads,
        _ => How::Named,
    });
}

/// The list this thread recorded is closed, and `list` is its number.
#[cold]
pub(super) fn closed(list: u64) {
    let number = NUMBER.load(Relaxed);
    let own = MINE.with_borrow_mut(|(of, mine)| if *of == number { of_list(mine.drain(..)) } else { Vec::new() });
    let bytes = MY_BYTES.with_borrow_mut(|(of, mine, begins)| {
        *begins = 0;
        if *of == number { std::mem::take(mine) } else { Vec::new() }
    });
    if (!own.is_empty() || !bytes.is_empty()) && let Some(heard) = all().now.as_mut() {
        if !own.is_empty() {
            heard.lists.push((list, own));
        }
        if !bytes.is_empty() {
            heard.bytes.push(bytes);
        }
    }
}

/// List `list` goes to queue `queue` of the card, behind all that were said before it.
#[inline]
pub(super) fn ran(list: u64, queue: usize) {
    super::lists::ran(list, queue);
    if watching() || WAITING.load(Relaxed) {
        let All { now, wait } = &mut *all();
        now.iter_mut().chain(wait.iter_mut().map(|w| &mut w.1)).for_each(|heard| heard.ran.push((list, queue)));
    }
}

// ---- For the places in the renderer: a line there, and nothing but a look at a flag while nobody watches.

/// A list is closed.
#[inline]
pub(super) fn closes(list: u64) {
    if watching() {
        closed(list);
    }
}

/// Something names a texture.
#[inline]
pub(super) fn names(id: u32) {
    if watching() {
        heard(id, How::Named);
    }
}

/// Work of ours reads and writes these.
#[inline]
pub(super) fn reads_and_writes(reads: impl Iterator<Item = u32>, writes: impl Iterator<Item = u32>) {
    if watching() {
        reads.for_each(|id| seen(id, false));
        writes.for_each(|id| seen(id, true));
    }
}

/// `tex` is cleared: all its planes, if `planes` says so.
#[inline]
pub(super) fn clears(tex: &Tex, planes: impl FnOnce() -> bool) {
    if watching() {
        cleared(tex, planes());
    }
}

/// A program is given bytes to read.
#[inline]
pub(super) fn gives(what: For, at: u64, len: u64) {
    if of_bytes() {
        bytes(what, at, len, false);
    }
}

/// Somebody names bytes by their address alone.
#[inline]
pub(super) fn reaches(who: &str, at: u64, len: u64) {
    if of_bytes() {
        reached(who, at, len);
    }
}

/// What a dispatch is given comes next.
#[inline]
pub(super) fn begins_dispatch() {
    if of_bytes() {
        dispatches();
    }
}

/// Each texture of a list once, with what the list does with it first.
fn of_list(all: impl Iterator<Item = (u32, How)>) -> Vec<(u32, How)> {
    let mut own: Vec<(u32, How)> = Vec::new();
    let mut places: HashMap<u32, usize> = HashMap::new();
    for (id, how) in all {
        let at = *places.entry(id).or_insert_with(|| {
            own.push((id, how));
            own.len() - 1
        });
        let first = &mut own[at].1;
        // (A target is bound to be cleared: the clear says more.)
        if *first == How::Named || (*first, how) == (How::Writes, How::Fresh) {
            *first = how;
        }
    }
    own
}

fn sum(heard: &Heard) -> Frame {
    let lists: HashMap<u64, &Vec<(u32, How)>> = heard.lists.iter().map(|(name, own)| (*name, own)).collect();
    // (Those of the frames before and after went in the meantime, too.)
    let own: Vec<_> = heard.ran.iter().filter_map(|(name, queue)| Some((*lists.get(name)?, *queue))).collect();
    let mut textures: Vec<InFrame> = Vec::new();
    let mut places: HashMap<u32, usize> = HashMap::new();
    for (place, (list, queue)) in own.iter().enumerate() {
        for &(id, how) in *list {
            let place = place as u32;
            let at = *places.entry(id).or_insert_with(|| {
                textures.push(InFrame { id, first: place, last: place, begins: How::Named, lists: 0, aside: false });
                textures.len() - 1
            });
            let t = &mut textures[at];
            t.last = place;
            t.lists += 1;
            t.aside |= *queue != 0;
            if t.begins == How::Named {
                t.begins = how;
            }
        }
    }
    Frame { number: heard.number, whole: heard.whole, lists: own.len() as u32, textures, bytes: Vec::new() }
}

/// Only one test at a time may watch.
#[cfg(test)]
pub(super) static WATCHER: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_says_what_it_does_first() {
        use How::*;
        let own = of_list([(1, Named), (1, Writes), (1, Fresh), (2, Reads), (2, Fresh), (3, Fresh), (3, Reads), (4, Writes), (4, Reads), (5, Named)].into_iter());
        assert_eq!(own, [(1, Fresh), (2, Reads), (3, Fresh), (4, Writes), (5, Named)]);
    }

    #[test]
    fn places_are_those_the_card_gets_the_lists_in() {
        use How::*;
        let heard = Heard {
            number: 5,
            whole: true,
            lists: vec![(12, vec![(1, Reads), (2, Reads)]), (10, vec![(1, Named)]), (11, vec![(1, Fresh), (3, Writes)]), (99, vec![(7, Reads)])],
            // (9 is the frame before's; 99 never went.)
            ran: vec![(9, 0), (10, 0), (11, 0), (12, 2)],
            bytes: Vec::new(),
        };
        let frame = sum(&heard);
        assert_eq!((frame.number, frame.lists), (5, 3));
        let of = |id| *frame.textures.iter().find(|t| t.id == id).unwrap();
        assert_eq!(of(1), InFrame { id: 1, first: 0, last: 2, begins: Fresh, lists: 3, aside: true });
        assert_eq!(of(2), InFrame { id: 2, first: 2, last: 2, begins: Reads, lists: 1, aside: true });
        assert_eq!(of(3), InFrame { id: 3, first: 1, last: 1, begins: Writes, lists: 1, aside: false });
        assert_eq!(frame.textures.len(), 3);
    }

    #[test]
    fn one_frame_is_watched_and_then_nobody_listens() {
        let _alone = WATCHER.lock().unwrap_or_else(PoisonError::into_inner);
        assert!(!watching() && take().is_empty());
        back(40);
        assert!(!watching(), "nobody wants to know of those");
        ask(true, true);
        assert!(!watching(), "the frame that runs is not whole");
        frame(|| 41);
        assert!(watching());
        // (Other tests may record lists meanwhile: these numbers nobody else has.)
        const LIST: u64 = u64::MAX - 5;
        const ID: u32 = u32::MAX - 5;
        const ADDRESS: u64 = u64::MAX - 5000;
        heard(ID, How::Writes);
        heard(0, How::Reads);
        assert!(of_bytes());
        reached("vertices", ADDRESS, 64);
        reached("a view of bytes", ADDRESS, 9);
        dispatches();
        bytes(For::Reads, ADDRESS + 64, 8, true);
        dispatched(77);
        closed(LIST);
        heard(ID, How::Reads);
        frame(|| 42);
        assert!(!watching() && take().is_empty(), "its lists are still on their way");
        ran(LIST, 0);
        frame(|| 43);
        frame(|| 44);
        let got = take().pop().unwrap();
        let own = got.textures.iter().find(|t| t.id == ID).unwrap();
        assert_eq!((got.number, own.lists, own.begins), (41, 1, How::Writes));
        assert!(got.lists >= 1 && got.textures.iter().all(|t| t.id != 0));
        assert!(got.whole && take().is_empty());
        let own: Vec<Bytes> = got.bytes.iter().flatten().filter(|b| b.at >= ADDRESS).copied().collect();
        assert_eq!(own, [
            Bytes { what: For::Vertices, at: ADDRESS, card: false, len: 64, program: 0 },
            Bytes { what: For::Reads, at: ADDRESS + 64, card: true, len: 8, program: 77 }
        ]);
        ran(LIST, 0);
        frame(|| 45);
        assert!(!watching());
        // One comes back in the middle of a frame: that is heard from there on, and through the next one.
        back(45);
        assert!(watching() && !of_bytes(), "the buffers are only asked for whole frames");
        heard(ID, How::Reads);
        closed(LIST);
        frame(|| 46);
        assert!(watching());
        frame(|| 47);
        assert!(!watching());
        ran(LIST, 0);
        // Another can be watched while that one waits for its lists, and each gets its own.
        back(47);
        assert!(watching());
        heard(ID, How::Writes);
        closed(LIST + 1);
        ask(false, false);
        frame(|| 48);
        ran(LIST + 1, 0);
        frame(|| 49);
        let of = |frames: Vec<Frame>| frames.iter().map(|f| (f.number, f.whole, f.textures.iter().find(|t| t.id == ID).map(|t| t.begins))).collect::<Vec<_>>();
        assert_eq!(of(take()), [(45, false, Some(How::Reads))]);
        assert!(watching(), "what was asked for has its turn");
        frame(|| 50);
        frame(|| 51);
        frame(|| 52);
        assert_eq!(of(take()), [(47, false, Some(How::Writes)), (49, true, None)]);
        back(54);
        assert!(!watching(), "nobody wants to know of those any more");
        assert!(take().is_empty() && !WAITING.load(Relaxed));
        // The journal stops in the middle of a frame, as it does when its file is full: nothing goes on growing.
        ask(true, true);
        frame(|| 60);
        heard(ID, How::Writes);
        closed(LIST + 2);
        assert!(watching() && of_bytes() && all().now.is_some());
        nobody_asks();
        back(400);
        frame(|| 401);
        assert!(!watching() && !of_bytes() && all().now.is_none() && take().is_empty());
    }
}
