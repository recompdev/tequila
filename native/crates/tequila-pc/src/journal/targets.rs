//! What the engine's own textures do with the card's memory: how long each lives, when it was last used, which could go (a dry run: nothing is
//! freed here), and which are never needed at the same time.
//!
//! *Used* is what the renderer hears of: drawn into, cleared, copied, named by a barrier or by a view for one draw
//! ([`crate::render::textures::Textures::used`]), and in the frames that are watched ([`crate::render::lives`], one a second) also read by a program
//! through a view that stays. In the frames between nobody hears of that last way, and of a texture a program takes by a number out of the game's data
//! nobody ever does. So where a view that stays shows a texture, the answer is "unsure" and never "could go".
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use tequila_journal::kinds::{MemoryMaker, Target, TargetLook, Targets, WrongFree};
use tequila_journal::{UNKNOWN, note, wants};

use super::sharing::Plan;
use crate::render::lives::{self, How, InFrame};
use crate::render::{ledger, recorder::Renderer};

/// Nothing has used a texture for so many frames: then it could go. (As many as the renderer's own switch for it has, `REST_IDLE`.)
const IDLE: u64 = 300;
/// Each of so many bytes is told of now and then, and how often.
const LARGE: u64 = 1 << 20;
const NOW_AND_THEN: Duration = Duration::from_secs(20);
/// How often what takes longer to find out is asked for.
const SELDOM: Duration = Duration::from_secs(5);

/// For the file: what the numbers of an answer stand for.
pub(super) const ANSWERS: [&str; 5] = ["in use", "could go, safe so far", "unsure, could be used unheard", "was needed again", "shown in the window"];
const IN_USE: u64 = 0;
const COULD_GO: u64 = 1;
const UNSURE: u64 = 2;
const NEEDED: u64 = 3;
const SHOWN: u64 = 4;
/// The same for what a frame does with a texture first, in the order of [`begins`].
pub(super) const BEGINS: [&str; 4] = ["cleared", "written", "named, no more is known", "read"];
pub(super) const MAKERS: [&str; 7] = ["Tequila", "the game's program", "DLSS and Streamline", "XeSS", "FSR", "frame generation (dlssg_for_sm86)", "others"];

/// The later one says more against sharing.
fn begins(how: How) -> u64 {
    match how {
        How::Fresh => 0,
        How::Writes => 1,
        How::Named => 2,
        How::Reads => 3,
    }
}

fn maker(library: &str) -> usize {
    let of = [(0, "tequila_native"), (1, "tequila."), (2, "nvngx"), (2, "_nvngx"), (2, "sl."), (3, "libxe"), (4, "amd_fidelityfx"), (4, "ffx"), (5, "sm86_backend"), (5, "dlssg_sm86")];
    of.iter().find(|(_, begins)| library.starts_with(begins)).map_or(MAKERS.len() - 1, |m| m.0)
}

/// What is known of a texture from look to look.
struct Known {
    bytes: u64,
    since: Instant,
    /// The last frame that used it, and when that was seen.
    used: u64,
    seen: Instant,
    answer: u64,
    /// In the watched frames since it was last told of: where it is first and last used, in hundredths of the frame, how it begins, its lists.
    span: Option<(f64, f64)>,
    begins: u64,
    lists: u32,
    frames: u32,
    aside: bool,
}

/// Something that happened to one.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Turn {
    answer: u64,
    idle: Duration,
    frames: u64,
}

impl Known {
    fn new(bytes: u64, used: u64, now: Instant) -> Known {
        Known { bytes, since: now, used, seen: now, answer: IN_USE, span: None, begins: 0, lists: 0, frames: 0, aside: false }
    }

    /// The dry run, one step: last used in frame `used`, and it is frame `frame` now. `stays`: a view that stays shows it. What is new is returned.
    fn step(&mut self, used: u64, frame: u64, stays: bool, now: Instant) -> Option<Turn> {
        if used > self.used {
            let turn = matches!(self.answer, COULD_GO | UNSURE).then(|| Turn { answer: NEEDED, idle: now - self.seen, frames: used - self.used });
            // (That it was needed once stays known: it is no longer safe to say that it could go.)
            (self.used, self.seen) = (used, now);
            if turn.is_some() || self.answer != NEEDED {
                self.answer = if turn.is_some() { NEEDED } else { IN_USE };
            }
            return turn;
        }
        if frame.saturating_sub(self.used) < IDLE {
            return None;
        }
        let answer = if stays { UNSURE } else { COULD_GO };
        if self.answer == answer || self.answer == UNSURE {
            // (Once unsure it stays so: it may have been read before the view went.)
            return None;
        }
        self.answer = answer;
        Some(Turn { answer, idle: now - self.seen, frames: frame - self.used })
    }

    fn watched(&mut self, of: Option<&InFrame>, lists: u32) {
        self.frames += 1;
        let Some(t) = of else { return };
        let part = |place: u32| 100.0 * f64::from(place) / f64::from(lists.max(1));
        let (first, last) = (part(t.first), part(t.last + 1));
        self.span = Some(self.span.map_or((first, last), |(a, b)| (a.min(first), b.max(last))));
        self.begins = self.begins.max(begins(t.begins));
        self.lists = self.lists.max(t.lists);
        self.aside |= t.aside;
    }
}

/// The most bytes that are needed at a time by things that are each needed from one place to another.
fn need(spans: &[(u32, u32, u64)]) -> u64 {
    let mut steps: Vec<(u32, bool, u64)> = spans.iter().flat_map(|&(first, last, bytes)| [(first, true, bytes), (last + 1, false, bytes)]).collect();
    // (What ends at a place is gone before something else begins there.)
    steps.sort_unstable();
    let (mut now, mut most) = (0, 0);
    for (_, comes, bytes) in steps {
        now = if comes { now + bytes } else { now - bytes };
        most = most.max(now);
    }
    most
}

/// What Tequila really gave back, by the engine's object, and when.
static GIVEN: Mutex<Option<HashMap<usize, Instant>>> = Mutex::new(None);
/// Those of them that were made anew: the texture, its bytes, how long it was away, and how long it took to make.
static ANEW: Mutex<Vec<(u32, u64, Duration, Duration)>> = Mutex::new(Vec::new());

pub(super) fn given_back(object: usize) {
    if wants::<WrongFree>() {
        GIVEN.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default().insert(object, Instant::now());
    }
}

pub(super) fn made(object: usize, id: u32, bytes: u64, took: Duration) -> bool {
    let Some(since) = GIVEN.lock().unwrap_or_else(PoisonError::into_inner).as_mut().and_then(|given| given.remove(&object)) else { return false };
    ANEW.lock().unwrap_or_else(PoisonError::into_inner).push((id, bytes, since.elapsed(), took));
    true
}

#[derive(Default)]
pub(super) struct Before {
    /// Who would share with whom, on paper: only what is cleared first, and also what is written first.
    plans: [Plan; 2],
    known: HashMap<u32, Known>,
    stays: HashSet<u32>,
    freed: [u64; 2],
    needed: [u64; 2],
    told: Option<Instant>,
    seldom: Option<Instant>,
    buffers: super::buffers::Before,
    /// Libraries nobody has a name for that the journal was told of.
    strange: HashSet<String>,
}

/// One texture as it is now.
struct There {
    id: u32,
    bytes: u64,
    used: u64,
    presented: bool,
    shape: Target,
}

/// A frame of the engine's own is over: the next one is watched if [`sample`] has asked for one.
#[inline]
pub(super) fn frame() {
    lives::frame(|| crate::render::figures::renderer().map_or(0, |renderer| renderer.textures.now()));
}

pub(super) fn sample(renderer: &Renderer, before: &mut Before) {
    if !wants::<Targets>() {
        return;
    }
    let now = Instant::now();
    let seldom = before.seldom.is_none_or(|then| now - then >= SELDOM);
    if seldom {
        before.seldom = Some(now);
        before.stays = renderer.views.standing();
        holes(renderer);
        makers(before);
        super::buffers::look(renderer, &mut before.buffers, now);
    }
    let mut there = Vec::new();
    renderer.textures.look(|t, used| {
        let [target, width, height, depth, mips, format, samples, flags] =
            [t.id.into(), t.title.width, t.title.height.into(), t.title.depth.into(), t.title.mips.into(), t.format.into(), t.title.samples.into(), t.flags.into()];
        let shape = Target { target, width, height, depth, mips, format, samples, flags, bytes: t.bytes(), used };
        there.push(There { id: t.id, bytes: t.bytes(), used, presented: t.presented.load(std::sync::atomic::Ordering::Relaxed), shape });
    });
    let frame = renderer.textures.now();
    let watched = lives::take();
    lives::ask(wants::<WrongFree>(), super::buffers::asks());
    for w in watched.iter().filter(|w| !w.bytes.is_empty()) {
        super::buffers::used(&mut before.buffers, &renderer.space.addresses(), &w.bytes, now);
    }
    look(before, &there, frame, &watched, now);
    let anew = std::mem::take(&mut *ANEW.lock().unwrap_or_else(PoisonError::into_inner));
    for (id, bytes, idle, took) in anew {
        wrong_free(id, bytes, idle, UNKNOWN, first_use(&watched, id), Some(took));
    }
}

/// What a texture was used for first in the oldest of these frames that has it.
fn first_use(watched: &[lives::Frame], id: u32) -> Option<InFrame> {
    watched.iter().find_map(|w| w.textures.iter().find(|t| t.id == id)).copied()
}

/// A texture is needed after it was gone, on paper or (`took`: making it anew took so long) really.
fn wrong_free(id: u32, bytes: u64, idle: Duration, idle_frames: u64, first: Option<InFrame>, took: Option<Duration>) {
    note!(WrongFree {
        target: id.into(),
        bytes,
        idle: idle.as_nanos() as u64,
        idle_frames,
        begins: first.map_or(UNKNOWN, |t| begins(t.begins)),
        aside: first.map_or(UNKNOWN, |t| t.aside.into()),
        really: took.is_some().into(),
        took: took.map_or(0, |took| took.as_nanos() as u64)
    });
}

fn look(before: &mut Before, there: &[There], frame: u64, all_watched: &[lives::Frame], now: Instant) {
    // (The last frame that uses each, of all that were watched. What adds up over a frame takes a whole one.)
    let heard: HashMap<u32, u64> = all_watched.iter().flat_map(|w| w.textures.iter().map(|t| (t.id, w.number))).collect();
    let watched = all_watched.iter().rfind(|w| w.whole);
    let in_frame: HashMap<u32, &InFrame> = watched.iter().flat_map(|w| &w.textures).map(|t| (t.id, t)).collect();
    for t in there {
        let new = !before.known.contains_key(&t.id);
        let known = before.known.entry(t.id).or_insert_with(|| Known::new(t.bytes, t.used, now));
        // (What shaders write in its place comes and goes.)
        if new || known.bytes != t.bytes {
            known.bytes = t.bytes;
            if wants::<Target>() {
                tequila_journal::put(&t.shape);
            }
        }
        let own = in_frame.get(&t.id);
        let used = heard.get(&t.id).map_or(t.used, |&number| t.used.max(number));
        if let Some(w) = watched {
            known.watched(own.copied(), w.lists);
        }
        // (What the window shows is not the engine's to give back.)
        if t.presented {
            if used > known.used {
                (known.used, known.seen) = (used, now);
            }
            known.answer = SHOWN;
            continue;
        }
        if let Some(turn) = known.step(used, frame, before.stays.contains(&t.id), now) {
            let sum = if turn.answer == NEEDED { &mut before.needed } else { &mut before.freed };
            *sum = [sum[0] + 1, sum[1] + t.bytes];
            if turn.answer == NEEDED {
                let first = first_use(all_watched, t.id);
                if first.is_some_and(|f| f.begins == How::Reads) {
                    before.plans.iter_mut().enumerate().for_each(|(number, plan)| plan.is_read_after_all(number as u64, t.id));
                }
                wrong_free(t.id, t.bytes, turn.idle, turn.frames, first, None);
            }
            note!(TargetIdle { target: t.id.into(), answer: turn.answer, bytes: t.bytes, idle: turn.idle.as_nanos() as u64, idle_frames: turn.frames });
        }
    }
    let here: HashSet<u32> = there.iter().map(|t| t.id).collect();
    before.known.retain(|id, known| {
        let stays = here.contains(id);
        if !stays {
            note!(TargetGone { target: (*id).into(), bytes: known.bytes, lived: (now - known.since).as_nanos() as u64, idle: (now - known.seen).as_nanos() as u64 });
        }
        stays
    });
    let sum = |is: &dyn Fn(&Known) -> bool| before.known.values().filter(|k| is(k)).fold([0, 0], |[n, bytes], k| [n + 1, bytes + k.bytes]);
    let idle = |k: &Known| frame.saturating_sub(k.used) >= IDLE;
    let ([targets, bytes], [idle, idle_bytes], [unsure, unsure_bytes]) = (sum(&|_| true), sum(&|k| idle(k) && k.answer == COULD_GO), sum(&|k| idle(k) && k.answer == UNSURE));
    let ([freed, freed_bytes], [needed, needed_bytes]) = (before.freed, before.needed);
    note!(Targets { targets, bytes, idle, idle_bytes, unsure, unsure_bytes, freed, freed_bytes, needed, needed_bytes });
    if let Some(w) = watched {
        share(there, &in_frame, &before.stays, w.lists);
        let all: Vec<_> = there.iter().filter(|t| !t.presented).map(|t| (t.id, t.bytes)).collect();
        for (number, plan) in before.plans.iter_mut().enumerate() {
            plan.look(number as u64, &all, &in_frame, w.lists);
        }
    }
    if before.told.is_none_or(|then| now - then >= NOW_AND_THEN) {
        before.told = Some(now);
        tell(before, now);
    }
}

/// Who in one frame could have had the memory of whom.
fn share(there: &[There], in_frame: &HashMap<u32, &InFrame>, stays: &HashSet<u32>, lists: u32) {
    let (mut sure, mut maybe) = (Vec::new(), Vec::new());
    let [mut used, mut used_bytes, mut unused_bytes, mut kept_bytes, mut aside_bytes, mut stays_bytes] = [0; 6];
    for t in there.iter().filter(|t| !t.presented) {
        let Some(own) = in_frame.get(&t.id) else {
            unused_bytes += t.bytes;
            continue;
        };
        (used, used_bytes) = (used + 1, used_bytes + t.bytes);
        if own.aside {
            aside_bytes += t.bytes;
        } else if matches!(own.begins, How::Reads | How::Named) {
            kept_bytes += t.bytes;
        } else {
            let span = (own.first, own.last, t.bytes);
            maybe.push(span);
            if own.begins == How::Fresh {
                sure.push(span);
            }
            stays_bytes += if stays.contains(&t.id) { t.bytes } else { 0 };
        }
    }
    let bytes = |spans: &[(u32, u32, u64)]| spans.iter().map(|s| s.2).sum();
    note!(TargetShare {
        lists: lists.into(),
        used,
        used_bytes,
        unused_bytes,
        sure_bytes: bytes(&sure),
        sure_need: need(&sure),
        maybe_bytes: bytes(&maybe),
        maybe_need: need(&maybe),
        kept_bytes,
        aside_bytes,
        stays_bytes
    });
}

/// Each of the larger ones, and what the watched frames said of it since the last time.
fn tell(before: &mut Before, now: Instant) {
    if !wants::<TargetLook>() {
        return;
    }
    for (id, k) in before.known.iter_mut().filter(|(_, k)| k.bytes >= LARGE) {
        let (first, last) = k.span.unwrap_or((f64::NAN, f64::NAN));
        note!(TargetLook {
            target: (*id).into(),
            answer: k.answer,
            bytes: k.bytes,
            age: (now - k.since).as_nanos() as u64,
            idle: (now - k.seen).as_nanos() as u64,
            first,
            last,
            begins: if k.span.is_some() { k.begins } else { UNKNOWN },
            lists: k.lists.into(),
            frames: k.frames.into(),
            aside: k.aside.into(),
            stays: before.stays.contains(id).into()
        });
        (k.span, k.begins, k.lists, k.frames, k.aside) = (None, 0, 0, 0, false);
    }
}

fn holes(renderer: &Renderer) {
    let ([buffer_heaps, buffers, empty_heaps], [rays, ray_heaps]) = (renderer.space.holes(), renderer.rays.holes());
    note!(CardHoles { buffer_heaps, buffers, empty_heaps, ray_heaps, rays });
}

fn makers(before: &mut Before) {
    if !wants::<MemoryMaker>() {
        return;
    }
    let mut sums = [[[0u64; 2]; 2]; MAKERS.len()];
    for (library, made) in ledger::tap::makers().unwrap_or_default() {
        let who = maker(&library);
        if who == MAKERS.len() - 1 && before.strange.insert(library.to_string()) {
            tequila_journal::fact("also makes memory on the card", &library);
        }
        for (sum, made) in sums[who].iter_mut().flatten().zip(made.iter().flatten()) {
            *sum += made;
        }
    }
    for (maker, [[card, card_pieces], [beside, beside_pieces]]) in sums.into_iter().enumerate().filter(|(_, sum)| sum.iter().flatten().any(|n| *n > 0)) {
        note!(MemoryMaker { maker: maker as u64, card, card_pieces, beside, beside_pieces });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    #[test]
    fn a_dry_run_says_what_could_go_and_takes_it_back() {
        let t = Instant::now();
        let mut k = Known::new(100, 1000, t);
        assert_eq!((k.step(1050, 1060, false, t + S), k.answer), (None, IN_USE));
        assert_eq!((k.step(1050, 1349, false, t + 6 * S), k.answer), (None, IN_USE));
        assert_eq!(k.step(1050, 1350, false, t + 7 * S), Some(Turn { answer: COULD_GO, idle: 6 * S, frames: 300 }));
        assert_eq!((k.step(1050, 1400, false, t + 8 * S), k.answer), (None, COULD_GO), "it is said once");
        // Used after all: that is told, and stays its answer.
        assert_eq!(k.step(1450, 1460, false, t + 9 * S), Some(Turn { answer: NEEDED, idle: 8 * S, frames: 400 }));
        assert_eq!((k.step(1500, 1510, false, t + 10 * S), k.answer), (None, NEEDED));
        // It can be idle again, and that is a new try.
        assert_eq!(k.step(1500, 1800, false, t + 16 * S).map(|turn| turn.answer), Some(COULD_GO));
        assert_eq!(k.step(1801, 1810, false, t + 17 * S).map(|turn| turn.answer), Some(NEEDED));
    }

    #[test]
    fn what_can_be_read_unheard_is_never_called_safe() {
        let t = Instant::now();
        let mut k = Known::new(100, 0, t);
        assert_eq!(k.step(0, 300, true, t + S).map(|turn| turn.answer), Some(UNSURE));
        assert_eq!((k.step(0, 400, false, t + 2 * S), k.answer), (None, UNSURE), "it could have been read before the view went");
        let mut k = Known::new(100, 0, t);
        assert_eq!(k.step(0, 300, false, t + S).map(|turn| turn.answer), Some(COULD_GO));
        assert_eq!(k.step(0, 400, true, t + 2 * S).map(|turn| turn.answer), Some(UNSURE), "a view came");
        assert_eq!(k.step(401, 402, true, t + 3 * S).map(|turn| turn.answer), Some(NEEDED));
    }

    #[test]
    fn who_is_never_there_at_the_same_time_can_share() {
        assert_eq!(need(&[]), 0);
        assert_eq!(need(&[(0, 4, 100), (5, 9, 80), (9, 12, 60)]), 140);
        assert_eq!(need(&[(0, 4, 100), (5, 9, 80), (10, 12, 60)]), 100);
        assert_eq!(need(&[(3, 3, 7), (3, 3, 5)]), 12);
    }

    #[test]
    fn watched_frames_add_up_to_the_careful_side() {
        let mut k = Known::new(1, 0, Instant::now());
        let of = |first, last, begins, aside| InFrame { id: 1, first, last, begins, lists: 2, aside };
        k.watched(Some(&of(10, 19, How::Fresh, false)), 100);
        k.watched(None, 100);
        k.watched(Some(&of(30, 39, How::Writes, true)), 100);
        assert_eq!((k.span, k.begins, k.frames, k.aside), (Some((10.0, 40.0)), 1, 3, true));
    }

    #[test]
    fn what_was_really_given_back_is_known_when_it_is_made_anew() {
        const OBJECT: usize = usize::MAX - 7;
        assert!(!made(OBJECT, 5, 100, S));
        GIVEN.lock().unwrap().get_or_insert_default().insert(OBJECT, Instant::now());
        assert!(made(OBJECT, 6, 100, S) && !made(OBJECT, 7, 100, S), "once");
        assert!(ANEW.lock().unwrap().iter().any(|a| (a.0, a.1, a.3) == (6, 100, S)));
    }

    #[test]
    fn a_library_has_a_maker() {
        let of = |name| MAKERS[maker(name)];
        assert_eq!(["tequila_native.dll", "tequila.exe", "nvngx_dlssd.dll", "sl.dlss_g.dll", "libxess.dll", "amd_fidelityfx_dx12.dll", "sm86_backend.dll", "nobody"].map(of), [
            "Tequila",
            "the game's program",
            "DLSS and Streamline",
            "DLSS and Streamline",
            "XeSS",
            "FSR",
            "frame generation (dlssg_for_sm86)",
            "others"
        ]);
    }

    #[test]
    fn looks_follow_each_texture() {
        let shape = |id: u32, bytes| Target { target: id.into(), width: 1, height: 1, depth: 1, mips: 1, format: 10, samples: 1, flags: 1, bytes, used: 0 };
        let there = |id, used, presented| There { id, bytes: 1 << 20, used, presented, shape: shape(id, 1 << 20) };
        let (mut before, t) = (Before::default(), Instant::now());
        before.stays.insert(3);
        look(&mut before, &[there(1, 10, false), there(2, 10, false), there(3, 10, false), there(4, 10, true)], 10, &[], t);
        // Nothing marks 2 any more, but a program of the watched frame reads it.
        let read = InFrame { id: 2, first: 0, last: 1, begins: How::Reads, lists: 2, aside: false };
        let watched = [lives::Frame { number: 305, whole: true, lists: 4, textures: vec![read], bytes: Vec::new() }];
        look(&mut before, &[there(1, 10, false), there(2, 10, false), there(3, 10, false), there(4, 10, true)], 310, &watched, t + S);
        let answers = |before: &Before| [1, 2, 3, 4].map(|id| before.known.get(&id).map(|k| k.answer));
        assert_eq!(answers(&before), [Some(COULD_GO), Some(IN_USE), Some(UNSURE), Some(SHOWN)]);
        assert_eq!((before.freed, before.needed), ([2, 2 << 20], [0, 0]));
        look(&mut before, &[there(1, 320, false), there(2, 10, false), there(4, 325, true)], 330, &[], t + 2 * S);
        assert_eq!(answers(&before), [Some(NEEDED), Some(IN_USE), None, Some(SHOWN)]);
        assert_eq!(before.known[&4].seen, t + 2 * S, "it is in use all the time");
        assert_eq!(before.needed, [1, 1 << 20]);
        // One that comes back is heard in a frame that is not whole: that is a use, and says how it begins.
        look(&mut before, &[there(2, 10, false)], 700, &[], t + 3 * S);
        assert_eq!(before.known[&2].answer, COULD_GO);
        let part = [lives::Frame { number: 701, whole: false, lists: 1, textures: vec![read], bytes: Vec::new() }];
        look(&mut before, &[there(2, 10, false)], 702, &part, t + 4 * S);
        assert_eq!((before.known[&2].answer, before.known[&2].frames), (NEEDED, 1));
        assert_eq!((first_use(&part, 2).map(|t| t.begins), first_use(&part, 9)), (Some(How::Reads), None));
    }
}
