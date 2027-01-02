//! How the shadows of lamps and of the sun change: which lamps have one and in what size, how far the sun's reach and how coarse they are.
//!
//! Lamps: in each frame the engine picks a few of those that want a shadow ([`PICK`], by how large and near they are), gives each one of four sizes and
//! lets a shadow fade in and out by the clock. After it has picked, on its own thread, its two lists are read and followed from frame to frame.
//!
//! The sun (or the moon): its shadows are drawn in up to four zones, one behind the other, each in a square of the same size of one map. The engine lays
//! them out anew in each frame ([`LAY_OUT`]); where they end and how much ground a pixel of the map covers is read after that.
//!
//! Not seen from here: whether a lamp's shadow falls on anything, and what is drawn into the maps (that is with the trees and the objects).
use std::hash::{DefaultHasher, Hasher};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};

use larp_game::hooks::Function;
use tequila_journal::changes::{Change, Thing};
use tequila_journal::{note, wants};

use super::inside::{Inside, Part};
use super::{objects, sight};

/// Names for the sizes of a lamp's shadow. One more than the engine's number.
pub(super) const SIZES: [&str; 5] = ["none", "quarter", "half", "full", "double"];

/// Picks the lamps that have a shadow in this frame. `push r15; push r14; push r13`, as the other one.
const PICK: Function = Function { rva: 0x151_8430, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] };
/// Lays out the zones of the sun's shadows.
const LAY_OUT: Function = Function { rva: 0x97_DB60, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55], rip_relative: &[] };

/// The lamps of the frame, how many there are, how far one is from the next, and the most there can be.
const LAMPS: usize = 0x887_1F40;
const LAMPS_THERE: usize = 0x88C_D810;
const LAMP: usize = 0x3D0;
const MOST_LAMPS: i32 = 384;
/// Those picked, and the most the player's settings allow.
const PICKED: usize = 0x84B_E240;
const PICKED_THERE: usize = 0x849_BCB0;
const ONE_PICKED: usize = 0x2F0;
const MOST_PICKED: i32 = 20;
const ROOM: usize = 0x6AD_D8F4;

/// Where the zones end, in metres (the first number is where the first begins), and how many there are.
const ENDS: usize = 0x84D_DB40;
const ZONES: usize = 0x84D_DBE0;
/// What the engine has for the sun's shadows; from there: the maps by whether the small one is used, and what it worked out for each zone, for the frame
/// it is at.
const SUN: usize = 0x84D_C9C0;
const SMALL_MAP: usize = 0x84D_DA01;
const MAPS: usize = 0x230;
const FRAME: usize = 0x852_7A90;
const ONE_FRAME: usize = 0x3360;
const PIXELS: usize = 0x5DF0;

/// As good as nothing of a shadow, or as good as all of it if no more than this is missing.
const FADED: f32 = 0.02;
/// A number of the sun's that is another one by more than this part, from one frame to the next, has jumped. (A guess: less than that is hard to see.)
const JUMP: f32 = 0.05;

static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
type Any = unsafe extern "system" fn(usize, usize, usize, usize) -> usize;

// ---- Lamps --------------------------------------------------------------------------------------------------------------------------------

/// A lamp with a shadow.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lamp {
    key: u64,
    /// In the order of [`SIZES`].
    size: u8,
    /// How much of the shadow is there: 1 all of it, 0 nothing (yet, or any more).
    there: f32,
}

/// What came of one.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Told {
    key: u64,
    change: Change,
    /// The lamp itself came or went with its shadow.
    with_it: bool,
}

struct Known {
    lamp: Lamp,
    thing: Thing,
    with_it: bool,
}

/// The lamps with a shadow in the last frame, and those that wanted one, in order.
struct Lamps {
    known: Vec<Known>,
    wanting: Vec<u64>,
    begun: bool,
}

impl Lamps {
    const fn new() -> Lamps {
        Lamps { known: Vec::new(), wanting: Vec::new(), begun: false }
    }

    /// The next frame. `lamps`: in the engine's order; one that is in it again has a second shadow (+0x10B1D0 adds some at the end, if there is room), and
    /// only its first counts. `wanting`: the lamps that want a shadow, in order. `anew`: the camera is somewhere else, and nothing of before counts.
    fn next(&mut self, lamps: &[Lamp], wanting: Vec<u64>, anew: bool) -> Vec<Told> {
        let mut told = Vec::new();
        let firsts = || lamps.iter().enumerate().filter(|(i, lamp)| lamps[..*i].iter().all(|before| before.key != lamp.key)).map(|(_, &lamp)| lamp);
        if anew || !self.begun {
            self.known = firsts().map(|lamp| Known { lamp, thing: Thing::new(lamp.size), with_it: false }).collect();
            (self.wanting, self.begun) = (wanting, true);
            return told;
        }
        self.known.retain_mut(|known| {
            let stays = lamps.iter().any(|lamp| lamp.key == known.lamp.key);
            if !stays {
                // (One that had not faded in yet, but was there for the greater part, is a shadow that is gone too.)
                let half = known.thing.was() == 0 && known.lamp.there > 0.5;
                let change = if half { Some(Change { from: known.lamp.size, to: 0, faded: 0 }) } else { known.thing.is(0, false) };
                let with_it = wanting.binary_search(&known.lamp.key).is_err();
                told.extend(change.map(|change| Told { key: known.lamp.key, change, with_it }));
            }
            stays
        });
        for lamp in firsts() {
            let at = self.known.iter().position(|known| known.lamp.key == lamp.key).unwrap_or_else(|| {
                let with_it = self.wanting.binary_search(&lamp.key).is_err();
                self.known.push(Known { lamp, thing: Thing::new(0), with_it });
                self.known.len() - 1
            });
            let known = &mut self.known[at];
            known.lamp = lamp;
            let change = if lamp.there < FADED { known.thing.is(0, false) } else { known.thing.is(lamp.size, lamp.there < 1.0 - FADED) };
            if let Some(change) = change {
                told.push(Told { key: lamp.key, change, with_it: std::mem::take(&mut known.with_it) });
            }
        }
        self.wanting = wanting;
        told
    }
}

/// What a lamp lights: where, and how far.
type Lit = ([f32; 3], f32);

struct State {
    lamps: Lamps,
    /// Where the lamps were that wanted a shadow, in this frame and the last, in the order of their keys: one that went is only there.
    lit: [Vec<(u64, Lit)>; 2],
}

static STATE: Mutex<State> = Mutex::new(State { lamps: Lamps::new(), lit: [Vec::new(), Vec::new()] });

struct Counts {
    looks: AtomicU64,
    lamps: AtomicU64,
    wanting: AtomicU64,
    /// By [`SIZES`]; the first: all.
    picked: [AtomicU64; 5],
    without: AtomicU64,
    in_sight: AtomicU64,
    out_of_sight: AtomicU64,
}

static COUNTS: Counts = {
    let [looks, lamps, wanting, without, in_sight, out_of_sight] = [const { AtomicU64::new(0) }; 6];
    Counts { looks, lamps, wanting, picked: [const { AtomicU64::new(0) }; 5], without, in_sight, out_of_sight }
};

/// The engine has picked the lamps of a frame.
///
/// # Safety
/// It has, on this thread, just now; `base` is where its program is.
unsafe fn picked(base: usize) {
    let Some(cameras) = sight::cameras() else { return };
    // SAFETY: the caller's. The lists are data of the program's, of a fixed length, and the counts are held to it.
    let (lamps, mut lit, there) = unsafe {
        let of = |at: usize, most: i32| ((base + at) as *const i32).read_volatile().clamp(0, most) as usize;
        let there = of(LAMPS_THERE, MOST_LAMPS);
        let lit: Vec<(u64, Lit)> = (0..there).filter_map(|i| wants_one(base + LAMPS + i * LAMP)).collect();
        let lamps: Vec<Lamp> = (0..of(PICKED_THERE, MOST_PICKED)).filter_map(|i| has_one(base + PICKED + i * ONE_PICKED)).collect();
        (lamps, lit, there)
    };
    lit.sort_unstable_by_key(|lamp| lamp.0);
    lit.dedup_by_key(|lamp| lamp.0);
    let add = |to: &AtomicU64, n: usize| to.fetch_add(n as u64, Relaxed);
    add(&COUNTS.looks, 1);
    add(&COUNTS.lamps, there);
    add(&COUNTS.wanting, lit.len());
    add(&COUNTS.picked[0], lamps.len());
    lamps.iter().for_each(|lamp| _ = add(&COUNTS.picked[usize::from(lamp.size)], 1));
    let newest = &cameras[0];
    let seen = |(at, reach): Lit, back: usize| cameras.len() > back && cameras[..=back].iter().all(|camera| camera.touches(at, reach));
    add(&COUNTS.without, lit.iter().filter(|(key, lit)| seen(*lit, 0) && lamps.iter().all(|lamp| lamp.key != *key)).count());

    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let told = state.lamps.next(&lamps, lit.iter().map(|lamp| lamp.0).collect(), cameras.len() < 2);
    state.lit.swap(0, 1);
    state.lit[0] = lit;
    for Told { key, change, with_it } in told {
        let there = state.lit.iter().find_map(|all| all.binary_search_by_key(&key, |lamp| lamp.0).ok().map(|i| all[i].1));
        let Some((at, reach)) = there.filter(|lit| seen(*lit, 1)) else {
            add(&COUNTS.out_of_sight, 1);
            continue;
        };
        add(&COUNTS.in_sight, 1);
        let way = sight::less(at, newest.at);
        let away = sight::dot(way, way).sqrt();
        note!(LampShadow {
            lamp: {
                let mut whose = DefaultHasher::new();
                whose.write_u64(key);
                whose.finish() >> 16
            },
            from: change.from.into(),
            to: change.to.into(),
            distance: away.into(),
            reach: reach.into(),
            faded: change.faded.into(),
            with_the_lamp: with_it.into(),
            lamp_in_sight: sight::saw(&cameras, at, 1).into(),
            size: newest.size(reach, away.max(reach)).into(),
            speed: newest.speed.into(),
            picked: lamps.len() as u64,
            place: objects::place(0, at),
        });
    }
}

/// A lamp of the frame's, if it wants a shadow.
///
/// # Safety
/// `lamp` is one of the list's.
unsafe fn wants_one(lamp: usize) -> Option<(u64, Lit)> {
    // SAFETY: the caller's.
    let (at, reach, flags, more, key) = unsafe {
        (
            (lamp as *const [f32; 3]).read(),
            ((lamp + 0x40) as *const f32).read(),
            ((lamp + 0x7C) as *const u32).read(),
            ((lamp + 0x80) as *const u32).read(),
            ((lamp + 0x340) as *const u64).read(),
        )
    };
    let sound = key != 0 && at.iter().all(|n| n.is_finite()) && (0.0..10_000.0).contains(&reach);
    (sound && (flags & 0x180 != 0 || more & 0x10_0000 != 0)).then_some((key, (at, reach)))
}

/// One of those picked, if it is in use.
///
/// # Safety
/// `lamp` is one of the list's.
unsafe fn has_one(lamp: usize) -> Option<Lamp> {
    // SAFETY: the caller's.
    let (key, flags, size, there) = unsafe {
        (
            ((lamp + 0x238) as *const u64).read(),
            ((lamp + 0x240) as *const u32).read(),
            ((lamp + 0x254) as *const u8).read(),
            ((lamp + 0xE0) as *const f32).read(),
        )
    };
    (key != 0 && flags & 1 != 0 && size < 4).then_some(Lamp { key, size: size + 1, there })
}

// ---- The sun ------------------------------------------------------------------------------------------------------------------------------

/// The zones of a frame; NaN where there is none.
#[derive(Clone, Copy, Debug)]
struct Sun {
    /// Where each ends, in metres.
    ends: [f32; 4],
    /// How much ground a pixel of the map covers in it, in metres.
    pixels: [f32; 4],
    /// How wide the map is, in pixels. 0: there is none.
    map: u32,
}

impl Sun {
    /// The zones in which something is quite another number than in the frame before.
    fn jumped(&self, before: &Sun) -> [bool; 4] {
        let far = |a: f32, b: f32| if a.is_nan() || b.is_nan() { a.is_nan() != b.is_nan() } else { (a - b).abs() > JUMP * a.abs().min(b.abs()) };
        [0, 1, 2, 3].map(|i| far(self.ends[i], before.ends[i]) || far(self.pixels[i], before.pixels[i]) || (self.map != before.map && !self.ends[i].is_nan()))
    }
}

static LAST: Mutex<Option<Sun>> = Mutex::new(None);
static LAID_OUT: AtomicU64 = AtomicU64::new(0);
static JUMPS: AtomicU64 = AtomicU64::new(0);

/// How much ground a pixel covers. Where nothing is drawn for a zone, as at night, the engine has a stand-in there, a square two millionths of a metre
/// wide (seen in the drive of 13:21): then there is none. A real one is a millimetre or more.
fn covers(pixel: f32) -> f32 {
    if pixel > 1e-6 { pixel } else { f32::NAN }
}

/// The engine has laid out the zones of a frame.
///
/// # Safety
/// As [`picked`].
unsafe fn laid_out(base: usize) {
    // SAFETY: the caller's: data of the program's, which the function has just read or written.
    let sun = unsafe {
        let zones = ((base + ZONES) as *const i32).read_volatile().clamp(0, 4) as usize;
        let frame = ((base + FRAME) as *const i32).read_volatile();
        let ends = ((base + ENDS) as *const [f32; 5]).read_volatile();
        // (It has room for two frames, one behind the other. Another number is none.)
        let pixels = if (0..2).contains(&frame) { ((base + SUN + PIXELS + frame as usize * ONE_FRAME) as *const [f32; 4]).read_volatile() } else { [f32::NAN; 4] };
        let known = |i: usize, n: f32| if i < zones && n.is_finite() { n } else { f32::NAN };
        Sun { ends: [0, 1, 2, 3].map(|i| known(i, ends[i + 1])), pixels: [0, 1, 2, 3].map(|i| known(i, covers(pixels[i]))), map: map(base) }
    };
    LAID_OUT.fetch_add(1, Relaxed);
    let Some(before) = LAST.lock().unwrap_or_else(PoisonError::into_inner).replace(sun) else { return };
    let jumped = sun.jumped(&before);
    if !jumped.contains(&true) {
        return;
    }
    // (Somewhere else they may well be others.)
    let Some(cameras) = sight::cameras().filter(|cameras| cameras.len() > 2) else { return };
    JUMPS.fetch_add(1, Relaxed);
    for i in (0..4).filter(|&i| jumped[i]) {
        note!(SunJump {
            zone: i as u64 + 1,
            from: before.ends[i].into(),
            to: sun.ends[i].into(),
            pixel_from: before.pixels[i].into(),
            pixel_to: sun.pixels[i].into(),
            map_from: before.map.into(),
            map_to: sun.map.into(),
            speed: cameras[0].speed.into(),
        });
    }
}

/// How wide the sun's map is, as the engine works it out itself (+0x9805C0).
///
/// # Safety
/// As [`picked`].
unsafe fn map(base: usize) -> u32 {
    // SAFETY: the caller's; what is not there yet is nought.
    unsafe {
        let small = usize::from(((base + SMALL_MAP) as *const u8).read_volatile() & 1);
        let view = ((base + SUN + MAPS + small * 8) as *const usize).read_volatile();
        let texture = if view == 0 { 0 } else { ((view + 8) as *const usize).read() };
        if texture == 0 {
            return 0;
        }
        let level = ((view + 0x12) as *const u8).read() >> 1 & 15;
        (u32::from(((texture + 0x38) as *const u16).read()) >> level).max(1)
    }
}

// ---- Listening ----------------------------------------------------------------------------------------------------------------------------

pub(super) fn sample() {
    let base = BASE.load(Acquire);
    if base == 0 {
        return;
    }
    let of = |n: &AtomicU64| n.load(Relaxed);
    let c = &COUNTS;
    if of(&c.looks) > 0 {
        let [picked, quarter, half, full, double] = [0, 1, 2, 3, 4].map(|i| of(&c.picked[i]));
        note!(LampShadows {
            looks: of(&c.looks),
            lamps: of(&c.lamps),
            wanting: of(&c.wanting),
            picked,
            quarter,
            half,
            full,
            double,
            // SAFETY: a byte of the program's data.
            room: unsafe { ((base + ROOM) as *const u8).read_volatile() }.into(),
            without: of(&c.without),
            in_sight: of(&c.in_sight),
            out_of_sight: of(&c.out_of_sight),
        });
    }
    let last = *LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(sun) = last {
        let ([end_1, end_2, end_3, end_4], [pixel_1, pixel_2, pixel_3, pixel_4]) = (sun.ends.map(f64::from), sun.pixels.map(f64::from));
        let (looks, map, jumps) = (of(&LAID_OUT), sun.map.into(), of(&JUMPS));
        note!(SunShadows { looks, map, half_wanted: crate::engine::csm_tuning::half_wanted(), jumps, end_1, end_2, end_3, end_4, pixel_1, pixel_2, pixel_3, pixel_4 });
    }
}

/// Listens to the two functions, if this level has something for it.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    if !wants::<tequila_journal::kinds::LampShadow>() {
        return;
    }
    // (Before the hooks: each works without the other.)
    BASE.store(base, Release);
    let ours = [(&PICK, pick as *const () as usize, "what picks the lamps with a shadow"), (&LAY_OUT, lay_out as *const () as usize, "what lays out the sun's shadows")];
    for ((f, ours, what), original) in ours.into_iter().zip(&ORIGINAL) {
        // SAFETY: by contract; ours hands on what theirs is given and gives back.
        if let Err(why) = unsafe { crate::engine::before(base, f, ours, original, what) } {
            super::not_available(&format!("{why}; its shadows are not followed"));
        }
    }
}

unsafe extern "system" fn pick(a: usize, b: usize, c: usize, d: usize) -> usize {
    // SAFETY: the engine's call, handed on as it is; then what it has just written is read.
    unsafe {
        let original: Any = std::mem::transmute(ORIGINAL[0].load(Acquire));
        let back = original(a, b, c, d);
        let _inside = Inside::of(Part::Shadows);
        picked(BASE.load(Acquire));
        back
    }
}

unsafe extern "system" fn lay_out(a: usize, b: usize, c: usize, d: usize) -> usize {
    // SAFETY: as in `pick`.
    unsafe {
        let original: Any = std::mem::transmute(ORIGINAL[1].load(Acquire));
        let back = original(a, b, c, d);
        let _inside = Inside::of(Part::Shadows);
        laid_out(BASE.load(Acquire));
        back
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lamp(key: u64, size: u8, there: f32) -> Lamp {
        Lamp { key, size, there }
    }

    fn told(key: u64, from: u8, to: u8, faded: u32, with_it: bool) -> Told {
        Told { key, change: Change { from, to, faded }, with_it }
    }

    #[test]
    fn a_shadow_that_fades_in_is_told_when_it_is_there() {
        let mut lamps = Lamps::new();
        assert_eq!(lamps.next(&[lamp(1, 3, 0.3)], vec![1, 2], false), [], "nobody knows what was before the first frame");
        assert_eq!(lamps.next(&[lamp(1, 3, 1.0), lamp(2, 2, 0.0)], vec![1, 2], false), []);
        assert_eq!(lamps.next(&[lamp(1, 3, 1.0), lamp(2, 2, 0.1)], vec![1, 2], false), []);
        assert_eq!(lamps.next(&[lamp(1, 3, 1.0), lamp(2, 2, 0.6)], vec![1, 2], false), []);
        assert_eq!(lamps.next(&[lamp(2, 2, 1.0), lamp(1, 3, 1.0)], vec![1, 2], false), [told(2, 0, 2, 2, false)]);
        // Another size at once, and a lamp that comes with its shadow.
        assert_eq!(lamps.next(&[lamp(1, 4, 1.0), lamp(2, 2, 1.0), lamp(3, 1, 1.0)], vec![1, 2, 3], false), [told(1, 3, 4, 0, false), told(3, 0, 1, 0, true)]);
    }

    #[test]
    fn a_shadow_that_is_gone_is_told_at_once() {
        let mut lamps = Lamps::new();
        lamps.next(&[lamp(1, 3, 1.0), lamp(2, 3, 1.0)], vec![1, 2], false);
        lamps.next(&[lamp(1, 3, 0.5), lamp(2, 3, 1.0)], vec![1, 2], false);
        assert_eq!(lamps.next(&[], vec![1], false), [told(1, 3, 0, 1, false), told(2, 3, 0, 0, true)]);
        // Not to be seen yet when it went: nothing. For the greater part: a shadow that is gone.
        lamps.next(&[lamp(1, 3, 0.1), lamp(2, 2, 0.7)], vec![1, 2], false);
        assert_eq!(lamps.next(&[], vec![1, 2], false), [told(2, 2, 0, 0, false)]);
    }

    #[test]
    fn a_shadow_that_fades_out_is_gone_when_nothing_of_it_is_left() {
        let mut lamps = Lamps::new();
        lamps.next(&[lamp(1, 3, 1.0)], vec![1], false);
        assert_eq!([0.8, 0.5, 0.2].map(|there| lamps.next(&[lamp(1, 3, there)], vec![1], false).len()), [0; 3]);
        assert_eq!(lamps.next(&[lamp(1, 3, 0.0)], vec![1], false), [told(1, 3, 0, 3, false)]);
        assert_eq!([lamps.next(&[lamp(1, 3, 0.0)], vec![1], false), lamps.next(&[], vec![1], false)], [[], []], "told once");
    }

    #[test]
    fn a_lamp_with_a_second_shadow_is_told_by_its_first() {
        let mut lamps = Lamps::new();
        lamps.next(&[lamp(1, 4, 1.0), lamp(2, 2, 1.0), lamp(1, 3, 1.0)], vec![1, 2], false);
        assert_eq!(lamps.next(&[lamp(1, 4, 1.0), lamp(2, 2, 1.0), lamp(1, 3, 1.0)], vec![1, 2], false), []);
        assert_eq!(lamps.next(&[lamp(1, 4, 1.0), lamp(2, 2, 1.0)], vec![1, 2], false), [], "the second one came or went");
        assert_eq!(lamps.next(&[lamp(1, 3, 1.0), lamp(2, 2, 1.0), lamp(1, 3, 1.0)], vec![1, 2], false), [told(1, 4, 3, 0, false)]);
        assert_eq!(lamps.next(&[lamp(2, 2, 1.0)], vec![1, 2], false), [told(1, 3, 0, 0, false)]);
    }

    #[test]
    fn somewhere_else_all_begins_anew() {
        let mut lamps = Lamps::new();
        lamps.next(&[lamp(1, 3, 1.0)], vec![1], false);
        assert_eq!(lamps.next(&[lamp(5, 3, 1.0)], vec![5], true), []);
        assert_eq!(lamps.next(&[], vec![5], false), [told(5, 3, 0, 0, false)]);
    }

    #[test]
    fn the_suns_zones_jump_or_glide() {
        assert!(covers(0.0).is_nan() && covers(2e-6 / 2048.0).is_nan() && covers(f32::NAN).is_nan() && covers(0.02) == 0.02);
        let sun = Sun { ends: [10.0, 30.0, 90.0, f32::NAN], pixels: [0.01, 0.03, 0.09, f32::NAN], map: 2048 };
        assert_eq!(Sun { ends: [10.2, 30.5, 92.0, f32::NAN], ..sun }.jumped(&sun), [false; 4]);
        assert_eq!(Sun { ends: [10.0, 45.0, 90.0, f32::NAN], ..sun }.jumped(&sun), [false, true, false, false]);
        assert_eq!(Sun { ends: [10.0, 30.0, 90.0, 300.0], ..sun }.jumped(&sun), [false, false, false, true]);
        assert_eq!(Sun { map: 1024, ..sun }.jumped(&sun), [true, true, true, false]);
    }
}
