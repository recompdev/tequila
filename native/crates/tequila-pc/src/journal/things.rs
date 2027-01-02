//! Cars and people in the picture: which come and go before the player's eyes, which stay coarse though they are near, and which the reflections lack.
//!
//! For each view the engine asks what it draws for its mesh, by a place in the table of functions of each sort ([`ASKED`]), and gives it the thing itself;
//! a byte of that says what it is. The answer is the first mesh if nobody changes it. That is so for cars, whose detail is chosen elsewhere, so the two
//! functions [`super::objects`] listens to never hear of them; people have two of their own. If a thing is asked for more than once in a frame, the
//! finest mesh counts. The engine's size test for the ray-traced scene (`engine/steady_reflections.rs`)
//! is about the same things, so each has a place here for what both say of it.
//!
//! Not seen from here: whether something stands before a thing. One that is no longer drawn can be behind a house; `there` says whether the engine
//! still has it.
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*};

use tequila_journal::{UNKNOWN, known, note, wants};

use larp_game::hooks::Function;

use super::inside::{Inside, Part};
use super::objects::{self, Around};
use super::{sight, world};

/// What is asked for the mesh of people, `(drawable, thing, part of the picture, *answer, a yes or no)`. The engine asks it by the table and once without.
const PEOPLE: Function = Function { rva: 0x3A_F0B0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] };
/// And of others, without the last: a second sort of people, most others, and two that ask that one and then change its answer. (The last one is as the
/// second, for sorts of their own.) What people wear has one of its own, `0x4F3_9070`: nothing of that is followed.
const ASKED: [Function; 5] = [
    Function { rva: 0x3A_F980, entry: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28], rip_relative: &[] },
    Function { rva: 0x4E7_2B90, entry: &[0x48, 0x83, 0xEC, 0x28, 0xF6, 0x81, 0x27, 0x01, 0x00, 0x00, 0x03], rip_relative: &[] },
    Function { rva: 0x44_6110, entry: &[0x41, 0x56, 0x56, 0x57, 0x53], rip_relative: &[] },
    Function { rva: 0x4E7_2A00, entry: &[0x41, 0x56, 0x56, 0x57, 0x53], rip_relative: &[] },
    Function { rva: 0x4E9_AF50, entry: &[0x48, 0x83, 0xEC, 0x28, 0xF6, 0x81, 0x27, 0x01, 0x00, 0x00, 0x03], rip_relative: &[] },
];
type Ask = unsafe extern "system" fn(usize, usize, usize, *mut u16) -> usize;
type AskPeople = unsafe extern "system" fn(usize, usize, usize, *mut u16, u8) -> usize;
static PEOPLES: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL: [AtomicUsize; ASKED.len()] = [const { AtomicUsize::new(0) }; ASKED.len()];
static BASE: AtomicUsize = AtomicUsize::new(0);

/// How often they were asked, and how often no mesh was the answer: by the engine's type of the thing (cars and people, and all that go through the people's
/// own functions), and by the part of the picture. So a file with no person in it says why.
static ASKED_IN: [[[AtomicU32; 2]; PARTS]; KINDS] = [const { [const { [const { AtomicU32::new(0) }; 2] }; PARTS] }; KINDS];
const PARTS: usize = 96;
const KINDS: usize = 16;

/// Listens to them, if this level has something for it.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    if !wants::<tequila_journal::kinds::ThingsDrawn>() {
        return;
    }
    let ours: [Ask; ASKED.len()] = [asked::<0>, asked::<1>, asked::<2>, asked::<3>, asked::<4>];
    let people = (&PEOPLE, asked_people as AskPeople as *const () as usize, &PEOPLES);
    let others = ASKED.iter().zip(ours).zip(&ORIGINAL).map(|((f, ours), original)| (f, ours as *const () as usize, original));
    for (f, ours, original) in std::iter::once(people).chain(others) {
        // SAFETY: by contract; ours takes and gives back what theirs does.
        if let Err(why) = unsafe { crate::engine::before(base, f, ours, original, "what is asked for a thing's mesh") } {
            super::not_available(&format!("{why}; cars and people in the picture are not followed"));
            return;
        }
    }
    BASE.store(base, Release);
}

unsafe extern "system" fn asked<const WHICH: usize>(drawable: usize, object: usize, part: usize, word: *mut u16) -> usize {
    // SAFETY: the engine's call, handed on as it is; what it was about is still there.
    unsafe {
        let original: Ask = std::mem::transmute(ORIGINAL[WHICH].load(Acquire));
        let back = original(drawable, object, part, word);
        listens(drawable, object, part, word, WHICH == 0);
        back
    }
}

unsafe extern "system" fn asked_people(drawable: usize, object: usize, part: usize, word: *mut u16, how: u8) -> usize {
    // SAFETY: as above.
    unsafe {
        let original: AskPeople = std::mem::transmute(PEOPLES.load(Acquire));
        let back = original(drawable, object, part, word, how);
        listens(drawable, object, part, word, true);
        back
    }
}

/// # Safety
/// The engine has just asked this thing for its mesh, on this thread; `person`: by a function of people.
unsafe fn listens(drawable: usize, object: usize, part: usize, word: *const u16, person: bool) {
    let _inside = Inside::of(Part::Things);
    let base = BASE.load(Acquire);
    // SAFETY: fields every thing and every part of the picture has, and the answer.
    unsafe {
        if base == 0 || object == 0 || part == 0 {
            return;
        }
        let kind = ((object + TYPE) as *const u8).read();
        let followed = [world::VEHICLE, world::PERSON].contains(&kind);
        if !followed && !person {
            return;
        }
        let part = ((part + 8) as *const u32).read();
        // (The fifth mesh is none: the engine leaves out what has that.)
        let mesh = objects::answer(word.read_unaligned()).map(|(mesh, _)| mesh);
        if let Some([asked, none]) = ASKED_IN.get(usize::from(kind)).and_then(|of| of.get(part as usize)) {
            asked.fetch_add(1, Relaxed);
            none.fetch_add(u32::from(mesh.is_none()), Relaxed);
        }
        if super::near::on() {
            super::near::chosen(base, drawable, object, part, mesh);
        }
        let Some(mesh) = mesh.filter(|_| followed && objects::view_of(part) == 0) else { return };
        drawn(object, kind, objects::look_of(0), mesh, world::word_of(kind, object).unwrap_or(0), || {
            // (It only reads, and is asked of any thing.)
            let away: objects::Away = std::mem::transmute(base + objects::AWAY);
            let model = objects::model_of(base, ((drawable + objects::HANDLE) as *const u32).read());
            (away(object), objects::around(base, object), model, ((object + MARKS) as *const u64).read_unaligned())
        });
    }
}

/// What became of one.
pub(super) const BECAME: [&str; 4] = ["appeared", "came back", "vanished", "another detail"];
const APPEARED: u64 = 0;
const CAME_BACK: u64 = 1;
const VANISHED: u64 = 2;
const OTHER: u64 = 3;
/// How it stands with the reflections.
pub(super) const MIRRORED: [&str; 4] = ["in them", "too small for them", "left out before its size was asked", "never asked about"];
pub(super) const IN_THEM: u8 = 0;
pub(super) const TOO_SMALL: u8 = 1;
pub(super) const LEFT_BEFORE: u8 = 2;
const NEVER: u8 = 3;

/// Of a thing: what it is to the engine.
pub(super) const TYPE: usize = 0x30;
/// And eight bytes of marks: its class of distance (+0x96), the views it is shown in (+0x98) and its sort in the scan (+0x9A) are among them.
const MARKS: usize = 0x94;

const PLACES: usize = 1 << 12;
const TRIES: usize = 8;
/// A place whose thing was not drawn for so many looks is anybody's.
const FORGOTTEN: u32 = 600;
/// Not drawn for so many looks: it is gone from the picture. (The ends of two threads' frames may lie one apart. The camera is known for 64 frames.)
const GONE: std::ops::RangeInclusive<u32> = 4..=40;
/// So many frames of the engine's from one look for what is gone to the next.
const EVERY: u32 = 8;
/// Larger than this on the screen, in pixels, one of the two coarsest meshes is worth a word, and missing in the reflections as well.
const LARGE: f32 = 80.0;
/// What the reflections said counts for so many looks. (Their scan may be a frame ahead or behind.)
const FRESH: u32 = 4;

/// One thing. Nought: nothing.
struct Place {
    whose: AtomicUsize,
    /// The look it was last drawn in, above; below, from the lowest on: the finest mesh in that look, the one of the look before, [`TOLD`].
    seen: AtomicU64,
    /// What stood for its place in the engine's pool (nought: nobody knows), and the engine's type of it.
    word: AtomicU32,
    thing: AtomicU32,
    model: AtomicU64,
    /// The middle of its box, how large that is, and how far away: floats.
    at: [AtomicU32; 3],
    radius: AtomicU32,
    away: AtomicU32,
    /// The engine's own marks of it, see [`MARKS`].
    marks: AtomicU64,
    /// What the reflections said last: the look above, one of [`MIRRORED`] below.
    mirrored: AtomicU64,
    /// How it stood with them when that was last looked at: one of [`MIRRORED`] and one more, nought before the first time.
    stood: AtomicU32,
    /// It was missing there at the last sample, and that was told.
    missing: AtomicU32,
}

/// That it vanished was looked at.
const TOLD: u64 = 1 << 16;

impl Place {
    const fn new() -> Self {
        Self {
            whose: AtomicUsize::new(0),
            seen: AtomicU64::new(0),
            word: AtomicU32::new(0),
            thing: AtomicU32::new(0),
            model: AtomicU64::new(0),
            at: [const { AtomicU32::new(0) }; 3],
            radius: AtomicU32::new(0),
            away: AtomicU32::new(0),
            marks: AtomicU64::new(0),
            mirrored: AtomicU64::new(0),
            stood: AtomicU32::new(0),
            missing: AtomicU32::new(0),
        }
    }
}

static TABLE: [Place; PLACES] = [const { Place::new() }; PLACES];
static NO_ROOM: AtomicU64 = AtomicU64::new(0);
/// The look at the picture that goes on, as [`super::objects`] counts them.
static LOOK: AtomicU32 = AtomicU32::new(0);

/// The places a thing may have.
fn near(table: &[Place], whose: usize) -> impl Iterator<Item = &Place> {
    // (They lie at even distances, 16 bytes at the least.)
    let first = (whose >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40;
    (0..TRIES).map(move |i| &table[(first + i) % table.len()])
}

fn place_of(table: &[Place], whose: usize) -> Option<&Place> {
    near(table, whose).find(|place| place.whose.load(Acquire) == whose)
}

/// What a look at a thing has to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    /// Another part of it was looked at in this look, or by another thread.
    Again,
    New,
    /// It was not drawn for so many looks.
    Back(u32),
    /// It was drawn in the look before too, and in the two before this one in these meshes.
    Still(u8, u8),
}

/// The thing in that place is drawn with that mesh in `look`; `word`: what stands for it in the engine's pool.
fn seen(place: &Place, look: u32, mesh: u8, word: u32) -> Seen {
    let new = u64::from(look) << 32 | u64::from(mesh) << 8 | u64::from(mesh);
    let before = place.seen.load(Acquire);
    let last = (before >> 32) as u32;
    // (Another thing where one was: the engine uses its places again.)
    if before == 0 || place.word.load(Relaxed) != word || look.saturating_sub(last) > FORGOTTEN {
        let own = place.seen.compare_exchange(before, new, AcqRel, Relaxed).is_ok();
        if own {
            place.word.store(word, Relaxed);
        }
        return if own { Seen::New } else { Seen::Again };
    }
    if look <= last {
        if look == last && u64::from(mesh) < before & 0xff {
            // (The finest one counts. Whoever comes in between has a finer one or is in the next look.)
            let _ = place.seen.compare_exchange(before, before & !0xff | u64::from(mesh), AcqRel, Relaxed);
        }
        return Seen::Again;
    }
    let (just, earlier) = (before as u8, (before >> 8) as u8);
    let now = u64::from(look) << 32 | u64::from(just) << 8 | u64::from(mesh);
    if place.seen.compare_exchange(before, now, AcqRel, Relaxed).is_err() {
        return Seen::Again;
    }
    match look - last - 1 {
        0 => Seen::Still(earlier, just),
        missed => {
            // (What it was before says nothing of what it is now.)
            let _ = place.seen.compare_exchange(now, new, AcqRel, Relaxed);
            Seen::Back(missed)
        }
    }
}

/// The engine draws a part of a thing in the picture, with that mesh. `thing`: the engine's type of it; `word`: what stands
/// for it in the engine's pool; `of`: how far away it is, the box around it, its model's hash and its marks.
fn drawn(object: usize, thing: u8, look: u32, mesh: u8, word: u32, of: impl FnOnce() -> (f32, Around, Option<u64>, u64)) {
    if !wants::<tequila_journal::kinds::ThingsDrawn>() {
        return;
    }
    LOOK.fetch_max(look, Relaxed);
    let place = place_of(&TABLE, object).or_else(|| {
        let mut free = near(&TABLE, object).filter_map(|place| {
            let whose = place.whose.load(Relaxed);
            let last = (place.seen.load(Relaxed) >> 32) as u32;
            (whose == 0 || look.saturating_sub(last) > FORGOTTEN).then_some((place, whose))
        });
        let taken = free.find(|(place, whose)| place.whose.compare_exchange(*whose, object, AcqRel, Relaxed).is_ok())?.0;
        taken.seen.store(0, Release);
        Some(taken)
    });
    let Some(place) = place else {
        NO_ROOM.fetch_add(1, Relaxed);
        return;
    };
    let seen = seen(place, look, mesh, word);
    if seen == Seen::Again {
        return;
    }
    place.thing.store(thing.into(), Relaxed);
    let (away, around, model, marks) = of();
    if !around.sound() || !away.is_finite() {
        return;
    }
    let (at, radius) = (around.middle(), around.radius());
    place.at.iter().zip(at).for_each(|(to, n)| to.store(n.to_bits(), Relaxed));
    place.radius.store(radius.to_bits(), Relaxed);
    place.away.store(away.to_bits(), Relaxed);
    place.marks.store(marks, Relaxed);
    place.model.store(known(model.map(|hash| hash >> 16)), Relaxed);
    if seen == Seen::New {
        place.mirrored.store(0, Relaxed);
        place.stood.store(0, Relaxed);
        place.missing.store(0, Relaxed);
    }
    reflected(place, object, look);
    let (became, from, to, missed) = match seen {
        Seen::New => (APPEARED, UNKNOWN, u64::from(mesh), 0),
        Seen::Back(missed) if missed >= *GONE.start() => (CAME_BACK, UNKNOWN, u64::from(mesh), missed),
        Seen::Still(before, just) if before != just => (OTHER, before.into(), just.into(), 0),
        _ => return,
    };
    // (Only now, for this is a lock: few things have something to say in a frame.)
    let Some(cameras) = sight::cameras() else { return };
    let size = cameras[0].size(radius, away.max(0.1));
    // The place where it is now was in the last pictures too, so it was not the camera that turned to it.
    if size >= sight::SMALL && sight::saw(&cameras, at, 2) {
        tell(place, object, became, [from, to], missed, size, cameras[0].speed);
    }
}

fn float(n: &AtomicU32) -> f32 {
    f32::from_bits(n.load(Relaxed))
}

/// (An address, but mixed up so that it is none. The same as in `ObjectChange`.)
fn name(object: usize) -> u64 {
    super::objects::name(object)
}

fn tell(place: &Place, object: usize, became: u64, [from, to]: [u64; 2], missed: u32, size: f32, speed: f32) {
    let thing = place.thing.load(Relaxed);
    note!(ThingChange {
        object: name(object),
        thing: thing.into(),
        became,
        from,
        to,
        distance: float(&place.away).into(),
        size: size.into(),
        missed: missed.into(),
        there: known(Some(place.word.load(Relaxed)).filter(|was| *was != 0).and_then(|was| world::word_of(thing as u8, object).map(|is| u64::from(is == was)))),
        speed: speed.into(),
        model: place.model.load(Relaxed),
    });
}

/// A car's model has another detail than before, or is to have another. Told only of one that is in the picture.
pub(super) fn car(object: usize, [had, was_wanted]: [i32; 2], [has, wanted]: [i32; 2], distance: f32) {
    let Some(place) = place_of(&TABLE, object) else { return };
    let seen = (place.seen.load(Relaxed) >> 32) as u32;
    if LOOK.load(Relaxed).saturating_sub(seen) > *GONE.start() {
        return;
    }
    let Some(cameras) = sight::cameras() else { return };
    let size = cameras[0].size(float(&place.radius), float(&place.away).max(0.1));
    if size < sight::SMALL {
        return;
    }
    let detail = |n: i32| u64::try_from(n).unwrap_or(UNKNOWN);
    note!(CarDetail {
        object: name(object),
        from: detail(had),
        to: detail(has),
        was_wanted: detail(was_wanted),
        wanted: detail(wanted),
        distance: distance.into(),
        size: size.into(),
        seen: u64::from(sight::saw(&cameras, place.at.each_ref().map(float), 2)),
        speed: cameras[0].speed.into(),
        model: place.model.load(Relaxed),
    });
}

/// At the end of a frame of the engine's: which are not drawn any more, though the camera still looks where they were?
pub(super) fn frame() {
    static FRAMES: AtomicU32 = AtomicU32::new(0);
    if !wants::<tequila_journal::kinds::ThingChange>() || !FRAMES.fetch_add(1, Relaxed).is_multiple_of(EVERY) {
        return;
    }
    let look = LOOK.load(Relaxed);
    let mut cameras = None;
    for place in &TABLE {
        let was = place.seen.load(Acquire);
        let missed = look.saturating_sub((was >> 32) as u32);
        if was == 0 || was & TOLD != 0 || !GONE.contains(&missed) || place.seen.compare_exchange(was, was | TOLD, AcqRel, Relaxed).is_err() {
            continue;
        }
        let Some(cameras) = cameras.get_or_insert_with(sight::cameras) else { return };
        let at = place.at.each_ref().map(float);
        let size = cameras[0].size(float(&place.radius), float(&place.away).max(0.1));
        if size >= sight::SMALL && sight::saw(cameras, at, missed as usize + 2) {
            tell(place, place.whose.load(Relaxed), VANISHED, [was & 0xff, UNKNOWN], missed, size, cameras[0].speed);
        }
    }
}

// ---- The reflections ----------------------------------------------------------------------------------------------------------------------

/// The engine's sorts of things in its scan.
const SORTS: usize = 15;
/// For each: asked about, left out before, too small.
static TESTED: [[AtomicU64; 3]; SORTS] = [const { [const { AtomicU64::new(0) }; 3] }; SORTS];
/// How often the test was asked for.
static TESTS: AtomicU64 = AtomicU64::new(0);

/// What the reflections say of a thing. In one look several parts of the scan may speak of it: that it is there counts most, and what was said first
/// else.
fn mirrored(place: &Place, look: u32, how: u8) {
    let before = place.mirrored.load(Relaxed);
    let last = (before >> 32) as u32;
    if last != look {
        // (What was said in the look before is final now.)
        let earlier = if before != 0 && look.abs_diff(last) <= FRESH { before as u8 } else { NEVER };
        place.mirrored.store(u64::from(look) << 32 | (u64::from(earlier) + 1) << 16 | 1 << 8 | u64::from(how), Relaxed);
    } else if how == IN_THEM {
        place.mirrored.store(before & !0xff | u64::from(how), Relaxed);
    }
}

/// The last word of the reflections on a thing that nobody can change any more: a scan may go on beside the one who asks.
fn settled(place: &Place, look: u32) -> u8 {
    let said = place.mirrored.load(Relaxed);
    let last = (said >> 32) as u32;
    match look.saturating_sub(last) {
        _ if said == 0 => NEVER,
        0 | 1 => ((said >> 16) as u8).saturating_sub(1),
        2..=FRESH => said as u8,
        _ => NEVER,
    }
}

/// A thing in the picture came into the reflections, or left them: tell it in the frame it is noticed, one or two after the scan that did it.
fn reflected(place: &Place, object: usize, look: u32) {
    if !wants::<tequila_journal::kinds::MirrorChange>() || TESTS.load(Relaxed) == 0 {
        return;
    }
    let is = settled(place, look);
    let was = place.stood.swap(u32::from(is) + 1, Relaxed);
    // (Why it is not in them may change as often as it likes.)
    if was == 0 || (was == u32::from(IN_THEM) + 1) == (is == IN_THEM) {
        return;
    }
    let Some(cameras) = sight::cameras() else { return };
    let away = float(&place.away);
    let size = cameras[0].size(float(&place.radius), away.max(0.1));
    if size >= sight::SMALL {
        note!(MirrorChange {
            object: name(object),
            thing: place.thing.load(Relaxed).into(),
            from: u64::from(was - 1),
            to: is.into(),
            distance: away.into(),
            size: size.into(),
            seen: u64::from(sight::saw(&cameras, place.at.each_ref().map(float), 2)),
            speed: cameras[0].speed.into(),
            model: place.model.load(Relaxed),
        });
    }
}

/// How it stands with the reflections in `look`.
fn mirror_of(place: &Place, look: u32) -> u8 {
    let said = place.mirrored.load(Relaxed);
    if said != 0 && look.abs_diff((said >> 32) as u32) <= FRESH { said as u8 } else { NEVER }
}

/// Before (`after`: behind) the engine's size test for the ray-traced scene, on its thread. `each` tells of all it is about: its sort, the thing itself
/// if it is a car or a person (else nought), and whether that scene does without it.
pub(super) fn scanned(after: bool, each: impl FnOnce(&mut dyn FnMut(u32, usize, bool))) {
    super::near::scans(after);
    let look = LOOK.load(Relaxed);
    let mut counts = [[0u32; 2]; SORTS];
    each(&mut |sort, object, out| {
        let Some([all, left]) = counts.get_mut(sort as usize) else { return };
        *all += 1;
        *left += u32::from(out);
        let how = match (after, out) {
            (false, false) => return,
            (false, true) => LEFT_BEFORE,
            (true, false) => IN_THEM,
            (true, true) => TOO_SMALL,
        };
        // (Behind the test one that was out before it has its word already.)
        if object != 0
            && let Some(place) = place_of(&TABLE, object)
        {
            mirrored(place, look, how);
        }
    });
    TESTS.fetch_add(u64::from(after), Relaxed);
    for (to, [all, left]) in TESTED.iter().zip(counts).filter(|(_, [all, _])| *all > 0) {
        if after {
            // (All that are out now, less those that were before.)
            to[2].fetch_add(left.into(), Relaxed);
        } else {
            to[0].fetch_add(all.into(), Relaxed);
            to[1].fetch_add(left.into(), Relaxed);
        }
    }
}

// ---- Now and then -------------------------------------------------------------------------------------------------------------------------

/// What there is to say of all things of a sort.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sums {
    drawn: u64,
    meshes: [u64; 4],
    coarse: u64,
    /// The largest coarse one, and the largest the reflections lack: its size and how far away it is.
    coarse_one: [f32; 2],
    mirrored: [u64; MIRRORED.len()],
    missing_one: [f32; 2],
}

impl Sums {
    fn one(&mut self, mesh: u8, how: u8, size: f32, away: f32) {
        self.drawn += 1;
        self.meshes[usize::from(mesh.min(3))] += 1;
        self.mirrored[usize::from(how)] += 1;
        let larger = |than: &mut [f32; 2]| if size > than[0] { *than = [size, away] };
        if mesh >= 2 && size >= LARGE {
            self.coarse += 1;
            larger(&mut self.coarse_one);
        }
        if how != IN_THEM {
            larger(&mut self.missing_one);
        }
    }
}

/// The bits all of some things have, and those any of them has.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Marks {
    all: u64,
    any: u64,
}

/// How those stand with the reflections that are about as far away as each other.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Band {
    mirrored: [u64; MIRRORED.len()],
    /// Of those that are in them, and of those never asked about.
    marks: [Marks; 2],
}

/// Where each band begins, in metres.
const BANDS: [f32; 12] = [0.0, 10.0, 20.0, 28.0, 32.0, 36.0, 40.0, 50.0, 75.0, 100.0, 200.0, 400.0];

impl Band {
    const NONE: Self = Self { mirrored: [0; MIRRORED.len()], marks: [Marks { all: u64::MAX, any: 0 }; 2] };

    /// Which one is so far away.
    fn at(away: f32) -> usize {
        BANDS.iter().rposition(|from| away >= *from).unwrap_or(0)
    }

    fn one(&mut self, how: u8, marks: u64) {
        self.mirrored[usize::from(how)] += 1;
        if let Some(of) = [IN_THEM, NEVER].iter().position(|is| *is == how) {
            let of = &mut self.marks[of];
            (of.all, of.any) = (of.all & marks, of.any | marks);
        }
    }

    /// The marks as they are written down: all and any of those in them, all and any of those never asked about.
    fn told(&self) -> [u64; 4] {
        let of = |i: usize, how: u8| if self.mirrored[usize::from(how)] > 0 { [self.marks[i].all, self.marks[i].any] } else { [UNKNOWN; 2] };
        let ([all_there, any_there], [all_never, any_never]) = (of(0, IN_THEM), of(1, NEVER));
        [all_there, any_there, all_never, any_never]
    }
}

fn or_none([size, away]: [f32; 2]) -> [f64; 2] {
    if size > 0.0 { [size.into(), away.into()] } else { [f64::NAN; 2] }
}

pub(super) fn sample(before: &mut u64) {
    let look = LOOK.load(Relaxed);
    if !wants::<tequila_journal::kinds::ThingsDrawn>() {
        return;
    }
    // (Also when not one was seen: then above all.)
    static SAMPLES: AtomicU32 = AtomicU32::new(0);
    if SAMPLES.fetch_add(1, Relaxed).is_multiple_of(10) {
        for (kind, parts) in ASKED_IN.iter().enumerate() {
            for (part, [asked, no_mesh]) in parts.iter().enumerate().map(|(part, n)| (part, n.each_ref().map(|n| n.load(Relaxed)))).filter(|(_, n)| n[0] > 0) {
                note!(ThingAsked { thing: kind as u64, part: part as u64, asked: asked.into(), followed: u64::from(objects::view_of(part as u32) == 0), no_mesh: no_mesh.into() });
            }
        }
    }
    let Some(cameras) = sight::cameras() else { return };
    // (Without ray tracing, or with `LARP_RT_STEADY_OBJECTS=0`, nobody asks.)
    let tests = TESTS.load(Relaxed);
    let asked = std::mem::replace(before, tests) != tests;
    let mut sums = [Sums::default(); 2];
    let mut bands = [[Band::NONE; BANDS.len()]; 2];
    for place in &TABLE {
        let seen = place.seen.load(Acquire);
        if seen == 0 || look.saturating_sub((seen >> 32) as u32) > 1 {
            continue;
        }
        let (thing, mesh, how) = (place.thing.load(Relaxed), (seen >> 8) as u8, mirror_of(place, look));
        let away = float(&place.away);
        let size = cameras[0].size(float(&place.radius), away.max(0.1));
        let person = usize::from(thing == u32::from(world::PERSON));
        sums[person].one(mesh, how, size, away);
        bands[person][Band::at(away)].one(how, place.marks.load(Relaxed));
        // (Missing twice, one sample after the other: once can be a scan that was a frame late.)
        let missing = asked && how != IN_THEM && size >= LARGE && sight::saw(&cameras, place.at.each_ref().map(float), 0);
        let times = if missing { place.missing.load(Relaxed).saturating_add(1) } else { 0 };
        place.missing.store(times, Relaxed);
        if times == 2 {
            note!(NotReflected { object: name(place.whose.load(Relaxed)), thing: thing.into(), why: how.into(), distance: away.into(), size: size.into(), model: place.model.load(Relaxed) });
        }
    }
    for (thing, s) in [world::VEHICLE, world::PERSON].into_iter().zip(sums) {
        let ([mesh_1, mesh_2, mesh_3, mesh_4], [coarse_size, coarse_distance]) = (s.meshes, or_none(s.coarse_one));
        note!(ThingsDrawn { thing: thing.into(), drawn: s.drawn, mesh_1, mesh_2, mesh_3, mesh_4, coarse: s.coarse, coarse_size, coarse_distance, no_room: NO_ROOM.load(Relaxed) });
        if asked {
            let ([there, too_small, left_before, never_asked], [largest, its_distance]) = (s.mirrored, or_none(s.missing_one));
            note!(InReflections { thing: thing.into(), drawn: s.drawn, there, too_small, left_before, never_asked, largest, its_distance });
        }
    }
    if asked {
        for (thing, bands) in [world::VEHICLE, world::PERSON].into_iter().zip(&bands) {
            for (from, band) in BANDS.iter().zip(bands).filter(|(_, band)| **band != Band::NONE) {
                let ([there, too_small, left_before, never_asked], [all_there, any_there, all_never, any_never]) = (band.mirrored, band.told());
                let drawn = band.mirrored.iter().sum();
                note!(ReflectedFrom { thing: thing.into(), from: (*from).into(), drawn, there, too_small, left_before, never_asked, all_there, any_there, all_never, any_never });
            }
        }
        for (sort, n) in TESTED.iter().enumerate() {
            let [asked, left_before, out] = n.each_ref().map(|n| n.load(Relaxed));
            if asked > 0 {
                note!(ReflectionTest { sort: sort as u64, asked, left_before, too_small: out.saturating_sub(left_before) });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thing_is_followed_through_its_parts_and_looks() {
        let place = Place::new();
        let go = |look, mesh| seen(&place, look, mesh, 7);
        assert_eq!([go(10, 2), go(10, 1), go(10, 3)], [Seen::New, Seen::Again, Seen::Again]);
        // The finest of its parts counts, and a look is only over with the next.
        assert_eq!([go(11, 1), go(12, 0), go(13, 0), go(14, 0)], [Seen::Still(2, 1), Seen::Still(1, 1), Seen::Still(1, 0), Seen::Still(0, 0)]);
        // (A thread that is a frame behind.)
        assert_eq!(go(13, 3), Seen::Again);
        assert_eq!([go(20, 2), go(21, 2)], [Seen::Back(5), Seen::Still(2, 2)]);
        // Another one in its place, and the same one after a long time.
        assert_eq!([seen(&place, 22, 0, 8), seen(&place, 22 + FORGOTTEN + 1, 0, 8)], [Seen::New; 2]);
    }

    #[test]
    fn the_reflections_have_the_last_word_on_a_thing_that_is_in_them() {
        let place = Place::new();
        assert_eq!(mirror_of(&place, 1), NEVER);
        mirrored(&place, 10, LEFT_BEFORE);
        mirrored(&place, 10, TOO_SMALL);
        assert_eq!([mirror_of(&place, 10), mirror_of(&place, 10 + FRESH), mirror_of(&place, 11 + FRESH)], [LEFT_BEFORE, LEFT_BEFORE, NEVER]);
        mirrored(&place, 10, IN_THEM);
        mirrored(&place, 10, TOO_SMALL);
        assert_eq!(mirror_of(&place, 11), IN_THEM);
        mirrored(&place, 11, TOO_SMALL);
        assert_eq!(mirror_of(&place, 11), TOO_SMALL);
    }

    #[test]
    fn only_the_last_word_of_a_scan_that_is_over_counts() {
        let place = Place::new();
        assert_eq!(settled(&place, 10), NEVER);
        mirrored(&place, 10, LEFT_BEFORE);
        assert_eq!(settled(&place, 10), NEVER, "it goes on");
        mirrored(&place, 10, IN_THEM);
        assert_eq!((settled(&place, 11), settled(&place, 12)), (NEVER, IN_THEM));
        mirrored(&place, 11, TOO_SMALL);
        assert_eq!((settled(&place, 11), settled(&place, 13), settled(&place, 11 + FRESH + 1)), (IN_THEM, TOO_SMALL, NEVER));
    }

    #[test]
    fn what_those_have_in_common_that_are_as_far_away() {
        assert_eq!([0.0, 9.9, 10.0, 31.9, 32.0, 5000.0, -1.0].map(Band::at), [0, 0, 1, 3, 4, 11, 0]);
        let mut band = Band::NONE;
        assert_eq!(band.told(), [UNKNOWN; 4]);
        band.one(TOO_SMALL, 0xff);
        assert_eq!(band.told(), [UNKNOWN; 4]);
        band.one(IN_THEM, 0b1101);
        band.one(IN_THEM, 0b0101);
        assert_eq!(band.told(), [0b0101, 0b1101, UNKNOWN, UNKNOWN]);
        band.one(NEVER, 0b0001);
        assert_eq!((band.mirrored, band.told()), ([2, 1, 0, 1], [0b0101, 0b1101, 1, 1]));
    }

    #[test]
    fn a_scan_is_counted_by_sort() {
        let of = |sort: usize| TESTED[sort].each_ref().map(|n| n.load(Relaxed));
        // Three of a sort: one was out before, one is too small. And what is no sort at all.
        let all = |out: [bool; 3]| move |tell: &mut dyn FnMut(u32, usize, bool)| {
            out.into_iter().for_each(|out| tell(9, 0, out));
            tell(40, 0, true);
        };
        scanned(false, all([true, false, false]));
        scanned(true, all([true, true, false]));
        assert_eq!(of(9), [3, 1, 2]);
    }

    #[test]
    fn the_largest_ones_are_named() {
        let mut s = Sums::default();
        s.one(0, IN_THEM, 300.0, 5.0);
        s.one(2, TOO_SMALL, 90.0, 60.0);
        s.one(3, NEVER, 120.0, 40.0);
        s.one(3, IN_THEM, 20.0, 400.0);
        assert_eq!((s.drawn, s.meshes, s.coarse, s.coarse_one), (4, [1, 0, 1, 2], 2, [120.0, 40.0]));
        assert_eq!((s.mirrored, s.missing_one), ([2, 1, 0, 1], [120.0, 40.0]));
        assert!(or_none([0.0; 2]).iter().all(|n| n.is_nan()));
    }
}
