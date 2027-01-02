//! In what detail each object is drawn that the game draws by itself: which of its four meshes.
//!
//! The processor chooses it, for one object and one part of the picture at a time, in two functions ([`CHOOSERS`]) that leave their answer in a
//! word: a bit for each mesh, and how far it has faded. They are listened to and nothing in them is changed. What came out is followed from frame to
//! frame in a table of fixed size, for many threads ask at once.
//!
//! The rule, read there ([`Rule`]): the first mesh whose end lies behind the object's distance, all ends times the scale of the draw distance. A mesh
//! fades over the last 5 m before its end, or over half of what it has if that is less. With `engine/gradient.rs` in, as it is unless it is switched off, a
//! single object changes by time instead, from where the rule turns on ([`Rule::softened`]), and what is drawn in groups over a wider band ([`Rule::blended`]).
//!
//! Not seen from here: grass and what else is drawn in groups, an object that takes another's place (the far model of a house), and why one is not
//! drawn at all: it can be behind something.
use std::hash::{DefaultHasher, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*};

use larp_game::hooks::Function;
use tequila_journal::changes::{Change, Thing};
use tequila_journal::{note, wants};

use crate::engine::gradient;
use crate::render::frames;

use super::inside::{Inside, Part};
use super::sight;

/// What chooses: `(drawable, object, part of the picture, ?, *answer)`, for a mesh that is given and for the drawable's own.
/// `push r15; push r14; push r13`.
const CHOOSERS: [Function; 2] = [
    Function { rva: 0x5_1BC0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
    Function { rva: 0x8_FE30, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] },
];
/// How far an object is from the camera of what the thread draws: `(object)`, to the nearest side of its box. It only reads.
pub(super) const AWAY: usize = 0x4F3_9410;
/// The boxes that function goes by, least and most of each axis. An object names its own at [`BOX`]: a bit for which of two pools, 14 for the place there,
/// and above those the number in it. `(what the pool has, number, *box)`; where the object names none it says itself, `(object, *box)` in its table.
const BOX: usize = 0xA4;
const POOLS: [usize; 2] = [0x98E_6400, 0x98E_6408];
const BOX_IN: usize = 0x4E6_7F30;
const BOX_OF: usize = 0x238;
/// The scales of the distances, by what the thread draws, and where a thread has that.
const SCALES: usize = 0xA15_E080;
const FLAGS: usize = 0x12D8;
/// A drawable has the handle of its model at [`HANDLE`]: a place in the engine's list of all models, given out anew in every run. What stands there says
/// it too, and has the model's hash, and that stays. `(handle)`, nought if there is none: it only reads, and the script function for a thing's model
/// goes the same way (+0xC51630). (The table `engine/tree_quality.rs` reads knows trees alone.)
pub(super) const HANDLE: usize = 0x100;
const MODEL_OF: usize = 0x4E9_29D0;
const ITS_HANDLE: usize = 0x5C;
const ITS_HASH: usize = 0x60;

static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
/// The changes are softened by `engine/gradient.rs`.
static SOFT: AtomicBool = AtomicBool::new(false);
type Choose = unsafe extern "system" fn(usize, usize, usize, usize, *mut u16) -> usize;
pub(super) type Away = unsafe extern "system" fn(usize) -> f32;

/// In the order of [`super::trees::VIEWS`].
const FOLLOWED: usize = 2;

/// Which view a part of the picture belongs to (`names` of the render phases in `larp-game/src/hooks.rs`).
pub(super) fn view_of(part: u32) -> usize {
    match part {
        10 | 35 | 65..=82 => 0,
        22..=26 | 48 => 1,
        21 | 84 => 2,
        _ => 3,
    }
}

/// The answer: the mesh, and whether the next one is there too.
pub(super) fn answer(word: u16) -> Option<(u8, bool)> {
    let mesh = (word & 0x1f).trailing_zeros() as u8;
    (mesh < 4).then_some((mesh, word >> 13 & 1 != 0))
}

/// Where the meshes of an object end, in metres.
#[derive(Clone, Copy, Debug)]
struct Rule {
    ends: [f32; 4],
    /// All ends times this.
    scale: f32,
}

impl Rule {
    /// Where a change is over.
    fn border(&self, from: u8, to: u8) -> f32 {
        let outward = to > from;
        let i = usize::from(if outward { to - 1 } else { to }).min(3);
        let own = self.ends[i] - if i == 0 { 0.0 } else { self.ends[i - 1] };
        self.ends[i] * self.scale - if outward { 0.0 } else { (own * 0.5).min(5.0) }
    }

    /// The same for a single object whose changes are softened: they take their time, in which it went from `then` to `now`.
    fn softened(&self, from: u8, to: u8, then: f32, now: f32) -> f32 {
        let outward = to > from;
        let i = usize::from(if outward { to - 1 } else { to }).min(3);
        gradient::tap::turns_at(self.ends[i] * self.scale, outward) + now - then
    }

    /// In how many frames the card blends a group's two meshes, `pace` metres in each. (It does so tree by tree, and nobody sees that from here.)
    fn blended(&self, from: u8, to: u8, last: usize, pace: f32) -> u32 {
        if from.abs_diff(to) != 1 {
            return 0;
        }
        let band = gradient::tap::band(&self.ends.map(|end| end * self.scale), last, from.min(to).into());
        (band / pace.max(1e-3)).min(sight::CAMERAS as f32) as u32
    }
}

/// Least and most of each axis, as the engine writes it.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug)]
pub(super) struct Around([[f32; 4]; 2]);

impl Around {
    pub(super) fn sound(&self) -> bool {
        let [least, most] = self.0;
        (0..3).all(|i| least[i].is_finite() && most[i].is_finite() && least[i] <= most[i] && most[i] - least[i] < 5000.0)
    }

    pub(super) fn middle(&self) -> [f32; 3] {
        [0, 1, 2].map(|i| (self.0[0][i] + self.0[1][i]) * 0.5)
    }

    /// From its middle to a corner.
    pub(super) fn radius(&self) -> f32 {
        let half = [0, 1, 2].map(|i| (self.0[1][i] - self.0[0][i]) * 0.5);
        sight::dot(half, half).sqrt()
    }

    /// How far its nearest side is.
    pub(super) fn away(&self, from: [f32; 3]) -> f32 {
        let way = [0, 1, 2].map(|i| (self.0[0][i] - from[i]).max(from[i] - self.0[1][i]).max(0.0));
        sight::dot(way, way).sqrt()
    }
}

/// The box of an object, found as the engine finds it when it asks how far off the object is.
///
/// # Safety
/// The engine has just asked that of this object, on this thread; `base` is where its program is.
pub(super) unsafe fn around(base: usize, object: usize) -> Around {
    type In = unsafe extern "system" fn(usize, u32, *mut Around);
    type Of = unsafe extern "system" fn(usize, *mut Around);
    let mut to = Around([[f32::NAN; 4]; 2]);
    // SAFETY: the caller's: these are the steps the engine has just taken itself, and they only read.
    unsafe {
        let named = ((object + BOX) as *const u32).read();
        if !named & 0x7ffe != 0 {
            let place = (named >> 1 & 0x3fff) as usize;
            let pool = ((base + POOLS[(named & 1) as usize]) as *const usize).read();
            let taken = ((pool + 0x28) as *const *const u8).read();
            if taken.add(place / 8).read() >> (place % 8) & 1 != 0 {
                let one = (pool as *const usize).read() + place * ((pool + 8) as *const u32).read() as usize;
                let read: In = std::mem::transmute(base + BOX_IN);
                read(one, named >> 16, &mut to);
                return to;
            }
        }
        let read: Of = std::mem::transmute((((object as *const usize).read() + BOX_OF) as *const usize).read());
        read(object, &mut to);
    }
    to
}

/// The model's hash, the same in every run. None: the list does not know the handle.
///
/// # Safety
/// The engine is drawing something of that model, on this thread; `base` is where its program is.
pub(super) unsafe fn model_of(base: usize, handle: u32) -> Option<u64> {
    type ModelOf = unsafe extern "system" fn(u32) -> usize;
    if handle & 0x3f_ffff == 0x3f_ffff {
        return None;
    }
    // SAFETY: the caller's: a model that is drawn is there, and the function only reads. It counts only if it says itself that the handle is its own.
    unsafe {
        let model_of: ModelOf = std::mem::transmute(base + MODEL_OF);
        let model = model_of(handle);
        let its = model != 0 && ((model + ITS_HANDLE) as *const u32).read() == handle;
        its.then(|| ((model + ITS_HASH) as *const u64).read()).filter(|&hash| hash != 0)
    }
}

/// A name for what stands there, the same in every run (a hash written out here, for the standard one may become another): the model, and where its box
/// has its middle, to an eighth of a metre. What moves has another one everywhere.
pub(super) fn place(model: u64, middle: [f32; 3]) -> u64 {
    let parts = middle.map(|n| (f64::from(n) * 8.0).round() as i64 as u64);
    let bytes = [model, parts[0], parts[1], parts[2]].map(u64::to_le_bytes);
    bytes.iter().flatten().fold(0xcbf2_9ce4_8422_2325, |hash: u64, &byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)) >> 16
}

// ---- The table ----------------------------------------------------------------------------------------------------------------------------

/// Places for objects, and how many of them one may have.
const PLACES: usize = 1 << 16;
const TRIES: usize = 8;
/// A place whose object was not seen for so many frames is anybody's.
const FORGOTTEN: u32 = 600;
/// So many frames an object may be missing and count as left out. (One may be a frame's end that came in between: a guess.)
const MISSING: std::ops::RangeInclusive<u32> = 2..=10;

/// Whose it is, and what is known of it: the frame above, its [`Thing`] below. (Nought: nothing.)
struct Place {
    whose: AtomicU64,
    known: AtomicU64,
}

static TABLE: [Place; PLACES] = [const { Place { whose: AtomicU64::new(0), known: AtomicU64::new(0) } }; PLACES];

#[derive(Debug, PartialEq, Eq)]
enum Seen {
    /// Nothing is new, or it was looked at in this frame.
    Same,
    /// Its detail is another one, and it was not looked at for so many frames before.
    Changed(Change, u32),
    /// Nobody has it, and there is no room.
    NoRoom,
}

/// `whose` is drawn like that in `frame`.
fn seen(table: &[Place], whose: u64, frame: u32, (mesh, fading): (u8, bool)) -> Seen {
    let whose = whose.max(1);
    let pack = |thing: Thing| u64::from(frame) << 32 | 1 << 31 | u64::from(thing.bits());
    let near = |i: usize| &table[(whose as usize).wrapping_add(i) % table.len()];
    let Some(place) = (0..TRIES).map(near).find(|place| place.whose.load(Acquire) == whose) else {
        let free = (0..TRIES).map(near).find(|place| {
            let (old, known) = (place.whose.load(Relaxed), place.known.load(Relaxed));
            let stale = old == 0 || frame.wrapping_sub((known >> 32) as u32) > FORGOTTEN;
            stale && place.whose.compare_exchange(old, whose, AcqRel, Relaxed).is_ok()
        });
        let Some(place) = free else { return Seen::NoRoom };
        place.known.store(pack(Thing::new(mesh)), Release);
        return Seen::Same;
    };
    let known = place.known.load(Acquire);
    let last = (known >> 32) as u32;
    // (Another part of the picture had it already, or a thread is a frame behind.)
    if known == 0 || frame.wrapping_sub(last).wrapping_sub(1) > u32::MAX / 2 {
        return Seen::Same;
    }
    let missed = frame - last - 1;
    let mut thing = Thing::of_bits(known as u32 & 0xff_ffff);
    let change = if missed == 0 {
        thing.is(mesh, fading)
    } else {
        let from = thing.was();
        thing = Thing::new(mesh);
        (from != mesh || MISSING.contains(&missed)).then_some(Change { from, to: mesh, faded: 0 })
    };
    // (Of two threads at the same object one tells of it.)
    if place.known.compare_exchange(known, pack(thing), AcqRel, Relaxed).is_err() {
        return Seen::Same;
    }
    change.map_or(Seen::Same, |change| Seen::Changed(change, missed))
}

// ---- Listening ----------------------------------------------------------------------------------------------------------------------------

struct Counts {
    looks: AtomicU64,
    last: AtomicU64,
    objects: AtomicU64,
    in_sight: AtomicU64,
    out_of_sight: AtomicU64,
    unread: AtomicU64,
    off_place: AtomicU64,
    no_room: AtomicU64,
}

static COUNTS: [Counts; 4] = [const {
    let [looks, last, objects, in_sight, out_of_sight, unread, off_place, no_room] = [const { AtomicU64::new(0) }; 8];
    Counts { looks, last, objects, in_sight, out_of_sight, unread, off_place, no_room }
}; 4];
/// How often each part of the picture asked (the last: any other).
static PARTS: [AtomicU64; 97] = [const { AtomicU64::new(0) }; 97];

pub(super) fn sample() {
    if !wants::<tequila_journal::kinds::ObjectLooks>() || BASE.load(Relaxed) == 0 {
        return;
    }
    let of = |n: &AtomicU64| n.load(Relaxed);
    for (view, c) in COUNTS.iter().enumerate().filter(|(_, c)| of(&c.objects) > 0) {
        note!(ObjectLooks {
            view: view as u64,
            looks: of(&c.looks),
            objects: of(&c.objects),
            in_sight: of(&c.in_sight),
            out_of_sight: of(&c.out_of_sight),
            unread: of(&c.unread),
            off_place: of(&c.off_place),
            no_room: of(&c.no_room),
        });
    }
    // (Which parts there are nobody has written down: the log has it now and then.)
    static SAMPLES: AtomicU64 = AtomicU64::new(0);
    if [120, 600].contains(&SAMPLES.fetch_add(1, Relaxed)) {
        let parts: Vec<_> = PARTS.iter().enumerate().map(|(part, n)| (part, of(n))).filter(|(_, n)| *n > 0).collect();
        tracing::info!("journal: objects chosen by part of the picture: {parts:?}");
    }
}

/// Listens to the two functions, if this level has something for it.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    if !wants::<tequila_journal::kinds::ObjectChange>() {
        return;
    }
    let ours = [first as *const () as usize, second as *const () as usize];
    // SAFETY: by contract; ours takes and gives back what theirs does.
    let soft = match unsafe { gradient::tap::around_levels(base, ours[1], &ORIGINAL[1]) } {
        Ok(soft) => soft,
        Err(why) => {
            super::not_available(&format!("{why}; objects are not followed"));
            return;
        }
    };
    SOFT.store(soft, Relaxed);
    for ((f, ours), original) in CHOOSERS.iter().zip(ours).zip(&ORIGINAL).take(if soft { 1 } else { 2 }) {
        // SAFETY: the same.
        if let Err(why) = unsafe { crate::engine::before(base, f, ours, original, "what chooses an object's detail") } {
            super::not_available(&format!("{why}; objects are not followed"));
            return;
        }
    }
    BASE.store(base, Release);
}

unsafe extern "system" fn first(drawable: usize, object: usize, part: usize, mesh: usize, word: *mut u16) -> usize {
    // SAFETY: the engine's call, handed on as it is; what it was about is still there.
    unsafe {
        let original: Choose = std::mem::transmute(ORIGINAL[0].load(Acquire));
        let back = original(drawable, object, part, mesh, word);
        look(drawable, object, part, mesh, word, false);
        back
    }
}

unsafe extern "system" fn second(drawable: usize, object: usize, part: usize, flag: usize, word: *mut u16) -> usize {
    // SAFETY: as in `first`; the mesh is the drawable's own.
    unsafe {
        let original: Choose = std::mem::transmute(ORIGINAL[1].load(Acquire));
        let back = original(drawable, object, part, flag, word);
        look(drawable, object, part, ((drawable + 8) as *const usize).read(), word, true);
        back
    }
}

/// The number of the look at that view that goes on: one for each frame it is asked for in.
pub(super) fn look_of(view: usize) -> u32 {
    let (c, frame) = (&COUNTS[view], frames::now());
    if c.last.fetch_max(frame, Relaxed) < frame {
        c.looks.fetch_add(1, Relaxed);
    }
    c.looks.load(Relaxed) as u32
}

/// What came out for one object, or for a `group`.
///
/// # Safety
/// The engine has just chosen it, on this thread.
unsafe fn look(drawable: usize, object: usize, part: usize, mesh: usize, word: *mut u16, group: bool) {
    let _inside = Inside::of(Part::Objects);
    let base = BASE.load(Acquire);
    // SAFETY: the function above read the same fields.
    let (part, levels) = unsafe { (((part + 8) as *const u32).read(), ((drawable + 0x127) as *const u8).read() & 3) };
    if base != 0 && super::near::on() {
        // SAFETY: the caller's, and the answer it has just written.
        unsafe { super::near::chosen(base, drawable, object, part, answer(word.read_unaligned()).map(|(mesh, _)| mesh)) };
    }
    // (With one mesh there is nothing to choose.)
    if base == 0 || levels == 0 || mesh == 0 {
        return;
    }
    PARTS[(part as usize).min(PARTS.len() - 1)].fetch_add(1, Relaxed);
    let view = view_of(part);
    let c = &COUNTS[view];
    c.objects.fetch_add(1, Relaxed);
    let looks = look_of(view);
    if view >= FOLLOWED {
        return;
    }
    // SAFETY: the answer it has just written.
    let Some(now) = answer(unsafe { word.read_unaligned() }) else {
        c.unread.fetch_add(1, Relaxed);
        return;
    };
    // SAFETY: a field of the drawable's.
    let model = unsafe { ((drawable + HANDLE) as *const u32).read() };
    let mut whose = DefaultHasher::new();
    [object as u64, drawable as u64, u64::from(model), view as u64].iter().for_each(|&n| whose.write_u64(n));
    // (By the frames in which this view was asked for at all: the engine works ahead of the window, now more and now less, and all objects of a view
    // would be gone for a moment.)
    match seen(&TABLE, whose.finish(), looks, now) {
        Seen::Same => {}
        Seen::NoRoom => {
            c.no_room.fetch_add(1, Relaxed);
        }
        // SAFETY: the caller's.
        Seen::Changed(change, missed) => unsafe { tell(base, c, view, object, mesh, model, change, missed, group.then_some(levels.into())) },
    }
}

/// The same one in all views. An address, but mixed up so that it is none.
pub(super) fn name(object: usize) -> u64 {
    let mut whose = DefaultHasher::new();
    whose.write_usize(object);
    whose.finish() >> 16
}

/// An object's detail is another one: is it one that can be seen, and where does the rule have that border? `group`: its last mesh, if it is one.
///
/// # Safety
/// As [`look`].
#[allow(clippy::too_many_arguments)]
unsafe fn tell(base: usize, c: &Counts, view: usize, object: usize, mesh: usize, model: u32, change: Change, missed: u32, group: Option<usize>) {
    let block = crate::engine::thread_block();
    if block == 0 {
        return;
    }
    // SAFETY: the engine's own function on the thread that has just called it with this object; then fields that the choice was made by.
    let (away, scale, ends, around, model) = unsafe {
        let away: Away = std::mem::transmute(base + AWAY);
        let flags = ((block + FLAGS) as *const u32).read();
        let scale = ((base + SCALES + if flags & 0x26 != 0 { 0x128 } else { 0xA8 }) as *const f32).read();
        (away(object), scale, ((mesh + 0x70) as *const [f32; 4]).read(), around(base, object), model_of(base, model))
    };
    let Some(cameras) = sight::cameras() else { return };
    let newest = &cameras[0];
    // (The box has to go with the distance the engine works out itself, from a camera that is one of this frame or the last.)
    if !around.sound() || !away.is_finite() || (around.away(newest.at) - away).abs() > sight::LEAP {
        c.off_place.fetch_add(1, Relaxed);
        return;
    }
    let (at, size) = (around.middle(), newest.size(around.radius(), away.max(0.1)));
    if size < sight::SMALL || !sight::saw(&cameras, at, missed.max(1) as usize) || (missed > 0 && !MISSING.contains(&missed)) {
        c.out_of_sight.fetch_add(1, Relaxed);
        return;
    }
    c.in_sight.fetch_add(1, Relaxed);
    let (rule, Change { from, to, mut faded }) = (Rule { ends, scale }, change);
    // (How far it was so many frames ago, or as long ago as is known.)
    let before = |frames: usize| around.away(cameras[frames.min(cameras.len() - 1)].at);
    let border = match group {
        _ if from == to => f32::NAN,
        None if SOFT.load(Relaxed) => rule.softened(from, to, before(faded as usize), around.away(newest.at)),
        Some(last) if SOFT.load(Relaxed) && missed == 0 => {
            let frames = (cameras.len() - 1).min(8);
            if frames > 0 {
                faded = faded.max(rule.blended(from, to, last, (before(frames) - before(0)).abs() / frames as f32));
            }
            rule.border(from, to)
        }
        _ => rule.border(from, to),
    };
    note!(ObjectChange {
        // (The same one in all views. An address, but mixed up so that it is none.)
        object: name(object),
        view: view as u64,
        from: change.from.into(),
        to: change.to.into(),
        distance: away.into(),
        border: border.into(),
        faded: faded.into(),
        missed: missed.into(),
        size: size.into(),
        speed: newest.speed.into(),
        // (Without its last bits, so that a reader that takes numbers for fractions has it whole.)
        model: tequila_journal::known(model.map(|hash| hash >> 16)),
        place: place(model.unwrap_or(0), at),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(places: usize) -> Vec<Place> {
        (0..places).map(|_| Place { whose: AtomicU64::new(0), known: AtomicU64::new(0) }).collect()
    }

    #[test]
    fn the_answer_is_the_finest_mesh_and_whether_it_fades() {
        assert_eq!([0b1, 0b100, 0b10_0000_0110 | 1 << 13, 0, 0b1_0000].map(answer), [Some((0, false)), Some((2, false)), Some((1, true)), None, None]);
    }

    #[test]
    fn a_border_is_where_the_change_is_over() {
        let rule = Rule { ends: [20.0, 60.0, 64.0, 200.0], scale: 1.5 };
        assert_eq!([rule.border(0, 1), rule.border(1, 0), rule.border(1, 2), rule.border(3, 2)], [30.0, 25.0, 90.0, 94.0]);
    }

    #[test]
    fn a_softened_change_is_over_some_time_behind_its_border() {
        let rule = Rule { ends: [20.0, 60.0, 64.0, 200.0], scale: 1.5 };
        // Eight metres farther since it began, and as much nearer: a coarser mesh stays until 3 % inside.
        assert_eq!(rule.softened(0, 1, 30.5, 38.5), 38.0);
        assert!((rule.softened(1, 0, 29.0, 21.0) - 21.1).abs() < 1e-3);
        // A quarter of 30 m at a metre a frame, half of it at two, and somebody who stands sees all of it.
        assert_eq!([1.0, 2.0, 0.0].map(|pace| rule.blended(0, 1, 3, pace)), [7, 3, 64]);
        assert_eq!([rule.blended(1, 0, 3, 1.0), rule.blended(0, 2, 3, 1.0)], [7, 0]);
    }

    #[test]
    fn an_object_is_followed_from_frame_to_frame() {
        let t = table(64);
        let go = |frame, now| seen(&t, 7, frame, now);
        assert_eq!([(10, (1, false)), (10, (1, false)), (11, (0, true)), (11, (0, true)), (12, (0, true))].map(|(f, n)| go(f, n)), [const { Seen::Same }; 5]);
        assert_eq!(go(13, (0, false)), Seen::Changed(Change { from: 1, to: 0, faded: 2 }, 0));
        assert_eq!(go(12, (3, false)), Seen::Same, "a thread that is behind");
        // Away for one frame is nothing, for three it is left out, for long it is only of interest if it came back as another.
        assert_eq!(go(15, (0, false)), Seen::Same);
        assert_eq!(go(19, (0, false)), Seen::Changed(Change { from: 0, to: 0, faded: 0 }, 3));
        assert_eq!(go(90, (0, false)), Seen::Same);
        assert_eq!(go(190, (2, false)), Seen::Changed(Change { from: 0, to: 2, faded: 0 }, 99));
    }

    #[test]
    fn a_full_table_says_so_and_old_ones_make_room() {
        let t = table(TRIES);
        (1..=TRIES as u64).for_each(|whose| assert_eq!(seen(&t, whose, 1, (0, false)), Seen::Same));
        assert_eq!(seen(&t, 99, 2, (0, false)), Seen::NoRoom);
        assert_eq!(seen(&t, 99, 2 + FORGOTTEN, (0, false)), Seen::Same);
        assert_eq!(seen(&t, 99, 3 + FORGOTTEN, (1, false)), Seen::Changed(Change { from: 0, to: 1, faded: 0 }, 0));
    }

    #[test]
    fn a_box_says_where_it_is_and_how_far() {
        let one = Around([[10.0, -2.0, 0.0, 0.0], [14.0, 2.0, 2.0, 0.0]]);
        assert_eq!((one.middle(), one.radius()), ([12.0, 0.0, 1.0], 3.0));
        assert_eq!([[0.0, 0.0, 1.0], [12.0, 0.0, 1.0], [17.0, 6.0, 1.0]].map(|from| one.away(from)), [10.0, 0.0, 5.0]);
        assert!(one.sound() && !Around([[1.0; 4], [0.0; 4]]).sound() && !Around([[f32::NAN; 4]; 2]).sound());
    }

    #[test]
    fn what_stands_somewhere_has_the_same_name_in_every_run() {
        let one = place(7, [10.0, -2.5, 3.0]);
        assert_eq!(one, 0x89e1_0a65_839b, "written out, for files of two runs are compared by it");
        assert_eq!(one, place(7, [10.01, -2.49, 3.0]));
        assert!([place(8, [10.0, -2.5, 3.0]), place(7, [10.0, 2.5, 3.0]), place(7, [-2.5, 10.0, 3.0])].iter().all(|other| *other != one));
        assert!(one < 1 << 53);
    }

    #[test]
    fn a_handle_that_is_none_has_no_model() {
        // SAFETY: nothing is read for such a one.
        assert_eq!(unsafe { model_of(0, 0x3f_ffff) }, None);
    }

    #[test]
    fn parts_of_the_picture() {
        assert_eq!([10, 35, 76, 23, 48, 21, 43, 18].map(view_of), [0, 0, 0, 1, 1, 2, 3, 3]);
    }
}
