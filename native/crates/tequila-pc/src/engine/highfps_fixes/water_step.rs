//! Shallow water goes as far in a second at any frame rate.
//!
//! The card works out the water of shores, pools and puddles, one step in every
//! frame for each of the title's two waters. [`super::super::water_step`] gives
//! that step the length of the frame (`LARP_WATER_STEP`). Three things in the step
//! do not follow from its length, and are put right here:
//!
//! - **The waves.** They go in one to three passes of 0.8 times the step, or of
//!   what keeps them stable if that is less. The number of passes is rounded up.
//!   So the way the waves go in a second jumps with the frame rate, by up to half.
//!   Each frame gets as few passes as it needs at the title's length, and all of
//!   them are shortened alike so that together they go the title's way.
//! - **The bed.** What the water loses to the ground it loses once a frame as it
//!   flows with its current, and once a pass in the waves. Both are made smaller
//!   with the frame and the pass.
//! - **The foam.** A trail behind people and boats loses a tenth of the step in a
//!   texture of 8 bits. In a frame shorter than 1/51 s that rounds to nothing, and
//!   the trail stays. It gets the title's whole step, 30 times a second, and none
//!   in the frames between.
//!
//! The title builds all its numbers for the water in one function and hands them
//! over in one call. Ours stands in that call and changes the few that matter; the
//! function runs once more for each of the three parts of a frame. A frame of
//! 1/30 s or longer is the title's own, without any of this.
//!
//! The places and the method are from EngineHook (GPL-3.0-or-later), written anew for Native.

use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

use super::beat::Beat;
use super::{Change, Place, TITLE_FRAME, place, put_in};

/// The title's `void build(water, recorder, u8 reset, f32 step)`.
const BUILD_TITLE: usize = 0x88_D4F0;
/// Where it hands the numbers over: `call [rax + 0B8h]`, a recorder's function.
const HAND_OVER: Place = place(0x88_D5EC, &[0xFF, 0x90, 0xB8, 0, 0, 0]);
/// The call that draws the foam, the first to use the numbers of a frame.
const FOAM: Place = place(0xAA_2A87, &[0xE8, 0x64, 0, 0, 0]);
const FOAM_TITLE: usize = 0xAA_2AF0;
/// The title's `void passes(water, recorder, u8 reset, f32 *step)`: first what
/// flows with the current, then the waves.
const PASSES: Place = place(0xAA_2D40, &[0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28]);
/// The call for the last work before the waves.
const READY: Place = place(0xAA_2E17, &[0xE8, 0x44, 0x08, 0, 0]);
const READY_TITLE: usize = 0xAA_3660;
/// How many passes the title makes: its numbers in [`Water`], the most of them,
/// and 9.81, 0.8 and 10.
const COUNTS: Place = place(
    0xAA_2D7B,
    &[
        0xC5, 0xFA, 0x10, 0x47, 0x08, // vmovss xmm0, [rdi + 8]
        0xC5, 0xFA, 0x10, 0x4F, 0x18, // vmovss xmm1, [rdi + 18h]
        0xC5, 0xFA, 0x10, 0x13, // vmovss xmm2, [rbx]
        0x8B, 0x05, 0xE1, 0xF4, 0x1D, 0x07, // mov eax, [most]
        0xBD, 0x01, 0, 0, 0, // mov ebp, 1
        0x48, 0x89, 0xF2, // mov rdx, rsi
        0xC5, 0xFA, 0x5D, 0x47, 0x0C, // vminss xmm0, xmm0, [rdi + 0Ch]
        0xC5, 0xF2, 0x59, 0x0D, 0x0C, 0x5F, 0x6C, 0x05, // vmulss xmm1, xmm1, [9.81]
        0xC5, 0xFA, 0x59, 0x05, 0xE0, 0x41, 0x52, 0x05, // vmulss xmm0, xmm0, [0.8]
        0xC5, 0xF2, 0x51, 0xC9, // vsqrtss xmm1, xmm1, xmm1
        0xC5, 0xF2, 0x58, 0x0D, 0x18, 0x6E, 0x6B, 0x05, // vaddss xmm1, xmm1, [10]
    ],
);
const MOST: usize = 0x7C8_2270;
/// `mov bl, [rsi + 2D1C0h]`: whether the water starts anew.
const ANEW: Place = place(0xAA_2A28, &[0x8A, 0x9E, 0xC0, 0xD1, 0x02, 0]);
const ANEW_AT: usize = 0x2_D1C0;

/// Bytes of the numbers, and where those lie that are read or changed.
const LEN: u32 = 0x70;
const STEP_AT: usize = 0x20;
/// 0.8: how much of its limit a pass goes.
const REACH_AT: usize = 0x28;
/// 17.5: what the loss to the bed is divided by, once a frame.
const FLOW_AT: usize = 0x38;
/// What the bed takes in a pass.
const BED_AT: usize = 0x40;

/// A limiter is never quite even. A frame that is a little longer than its passes
/// does not get one more for it.
const EVEN: f32 = 0.02;

static BASE: AtomicUsize = AtomicUsize::new(0);
static PASSES_TITLE: AtomicUsize = AtomicUsize::new(0);
static TRAILS: Mutex<[(usize, Beat); 2]> = Mutex::new([(0, Beat { since: 0.0 }); 2]);

/// What becomes of the numbers as they are handed over.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    /// As the title built them.
    Title,
    /// For what flows: the frame in thirtieths of a second.
    Flow(f32),
    /// For the waves: the length of a pass, of the title's.
    Waves(f32),
}

thread_local! {
    static PART: Cell<Part> = const { Cell::new(Part::Title) };
    /// The step of the numbers that were handed over last.
    static HANDED: Cell<f32> = const { Cell::new(TITLE_FRAME) };
}

/// The title's numbers for its water.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub(super) struct Numbers([f32; LEN as usize / 4]);

impl Numbers {
    fn at(&mut self, offset: usize) -> &mut f32 {
        &mut self.0[offset / 4]
    }

    fn become_part(&mut self, part: Part) {
        match part {
            Part::Title => {}
            Part::Flow(frame) => *self.at(FLOW_AT) /= frame,
            Part::Waves(pass) => {
                *self.at(REACH_AT) *= pass;
                *self.at(BED_AT) *= pass;
            }
        }
    }
}

type Take = extern "system" fn(usize, u32, *const Numbers, u32);

/// In place of the title's call of its recorder's function.
unsafe extern "system" fn hand_over(recorder: usize, slot: u32, numbers: *const Numbers, len: u32) {
    // SAFETY: the title's arguments: a recorder with its table of functions, and
    // `len` bytes on the title's stack, which the recorder copies.
    unsafe {
        let take: Take = std::mem::transmute(((recorder as *const usize).read() as *const usize).add(0xB8 / 8).read());
        if len != LEN {
            return take(recorder, slot, numbers, len);
        }
        let mut ours = numbers.read_unaligned();
        HANDED.set(*ours.at(STEP_AT));
        ours.become_part(PART.get());
        take(recorder, slot, &ours, len);
    }
}

/// What the title's count of passes comes from.
#[derive(Clone, Copy, Debug)]
struct Water {
    /// The shorter side of a cell, and the depth at rest, in metres.
    cell: f32,
    depth: f32,
    /// The most passes in a frame.
    most: i32,
}

/// The waves of a frame that is shorter than the title's.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Waves {
    passes: i32,
    /// The length of each, of the title's.
    pass: f32,
    /// The step from which the title counts that many passes.
    step: f32,
}

impl Water {
    /// # Safety
    /// `water` is one of the title's, and the title is mapped at `base`.
    unsafe fn of(base: usize, water: usize) -> Self {
        // SAFETY: what the title reads for the same sum.
        unsafe {
            let number = |at: usize| ((water + at) as *const f32).read();
            Water {
                cell: number(0x8).min(number(0xC)),
                depth: number(0x18),
                most: ((base + MOST) as *const i32).read(),
            }
        }
    }

    /// Passes for a second, not yet whole.
    fn rate(self) -> f32 {
        ((self.depth * 9.81).sqrt() + 10.0) / (self.cell * 0.8)
    }

    /// The passes the title makes in a step.
    fn passes(self, step: f32) -> i32 {
        // (`as` gives the largest number where the title's conversion gives the
        // smallest. No water has so many, and `waves` leaves it to the title.)
        ((self.rate() * step).ceil() as i32).min(self.most).max(1)
    }

    /// The waves in a frame of `frame` thirtieths, less than one. `None`: a water
    /// that is none, which the title may have as it is.
    fn waves(self, frame: f32) -> Option<Waves> {
        let rate = self.rate();
        if !(rate.is_finite() && rate > 0.0 && frame > 0.0) {
            return None;
        }
        let due = frame * self.passes(TITLE_FRAME) as f32;
        let passes = ((due - EVEN).ceil() as i32).max(1);
        // (From the middle of the steps that give so many.)
        let step = (passes as f32 - 0.5) / rate;
        (self.passes(step) == passes).then_some(Waves {
            passes,
            pass: (due / passes as f32).min(1.0),
            step,
        })
    }
}

/// The frame in thirtieths of a second, if it is shorter than the title's.
fn short(step: f32) -> Option<f32> {
    let frame = step / TITLE_FRAME;
    (frame > 0.0 && frame < 0.99).then_some(frame)
}

/// Has the title build its numbers once more, for `step`, and hands them over as
/// `part`.
///
/// # Safety
/// The title's own water and recorder; its places were compared.
unsafe fn give(water: usize, recorder: usize, step: f32, part: Part) {
    type Build = extern "system" fn(usize, usize, u32, f32);
    // SAFETY: by contract; the byte is the one the title passes for the same.
    unsafe {
        let anew = ((water + ANEW_AT) as *const u8).read();
        let build: Build = std::mem::transmute(BASE.load(Relaxed) + BUILD_TITLE);
        PART.set(part);
        build(water, recorder, anew.into(), step);
        PART.set(Part::Title);
    }
}

thread_local! {
    /// The waves of the water at work, between [`passes`] and [`ready`].
    static WAVES: Cell<Option<Waves>> = const { Cell::new(None) };
}

/// Whether the trail of `water` gets its step in a frame of `time` seconds.
fn trail(trails: &mut [(usize, Beat); 2], water: usize, time: f32) -> bool {
    let known = trails.iter().position(|&(of, _)| of == water);
    let at = known.or_else(|| trails.iter().position(|&(of, _)| of == 0)).unwrap_or(0);
    if known.is_none() {
        trails[at] = (water, Beat::default());
    }
    trails[at].1.ends(time)
}

unsafe extern "system" fn foam(water: usize, recorder: usize) {
    // The title has just built the frame's numbers, and nothing used them yet.
    let step = HANDED.get();
    let whole = trail(&mut TRAILS.lock().unwrap_or_else(PoisonError::into_inner), water, step);
    // SAFETY: the title's arguments and functions.
    unsafe {
        if short(step).is_some() {
            give(water, recorder, if whole { TITLE_FRAME } else { 0.0 }, Part::Title);
        }
        std::mem::transmute::<usize, extern "system" fn(usize, usize)>(BASE.load(Relaxed) + FOAM_TITLE)(water, recorder);
    }
}

unsafe extern "system" fn passes(water: usize, recorder: usize, anew: u32, step: *mut f32) {
    // SAFETY: the title's arguments and functions; the step is on its stack, and
    // nothing but the count of the passes is made from it behind this.
    unsafe {
        let base = BASE.load(Relaxed);
        if let Some(frame) = short(step.read()) {
            let waves = Water::of(base, water).waves(frame);
            give(water, recorder, step.read(), Part::Flow(frame));
            if let Some(waves) = waves {
                step.write(waves.step);
            }
            WAVES.set(waves);
        }
        type Passes = extern "system" fn(usize, usize, u32, *mut f32);
        std::mem::transmute::<usize, Passes>(PASSES_TITLE.load(Relaxed))(water, recorder, anew, step);
        WAVES.set(None);
    }
}

unsafe extern "system" fn ready(water: usize, recorder: usize) {
    // SAFETY: the title's arguments and functions.
    unsafe {
        std::mem::transmute::<usize, extern "system" fn(usize, usize)>(BASE.load(Relaxed) + READY_TITLE)(water, recorder);
        if let Some(waves) = WAVES.get() {
            give(water, recorder, TITLE_FRAME, Part::Waves(waves.pass));
        }
    }
}

/// # Safety
/// As [`super::install`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    BASE.store(base, Relaxed);
    let changes = [
        (HAND_OVER, Change::Inline(hand_over as *const () as usize)),
        (FOAM, Change::Call(foam as *const () as usize)),
        (READY, Change::Call(ready as *const () as usize)),
        (PASSES, Change::Entry(passes as *const () as usize, &PASSES_TITLE)),
    ];
    // SAFETY: by contract. The call handed over from is a whole instruction whose
    // arguments stay in their registers.
    unsafe { put_in(base, &[COUNTS, ANEW], &changes) }
}

#[cfg(test)]
pub(super) const PLACES: &[Place] = &[HAND_OVER, FOAM, PASSES, READY, COUNTS, ANEW];

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    const WATERS: [Water; 4] = [
        Water { cell: 0.25, depth: 1.0, most: 3 },
        Water { cell: 0.4, depth: 2.0, most: 3 },
        Water { cell: 0.5, depth: 0.5, most: 3 },
        Water { cell: 1.0, depth: 3.0, most: 3 },
    ];

    #[test]
    fn waves_go_the_titles_way_in_a_second() {
        for water in WATERS {
            let title = 30.0 * water.passes(TITLE_FRAME) as f32;
            for rate in [31.0f32, 45.0, 60.0, 75.0, 90.0, 120.0, 144.0, 240.0, 1000.0] {
                let waves = water.waves(30.0 / rate).unwrap();
                let way = rate * waves.passes as f32 * waves.pass;
                assert!((way - title).abs() <= title * 0.021, "{water:?} at {rate}: {way} for {title}");
                assert!(waves.pass <= 1.0 && waves.passes <= water.passes(TITLE_FRAME));
                // The title counts what it is told to.
                assert_eq!(water.passes(waves.step), waves.passes);
            }
        }
    }

    #[test]
    fn a_water_that_is_none_is_left_to_the_title() {
        for (cell, depth) in [(0.0, 1.0), (1.0, -1.0), (f32::NAN, 1.0), (-1.0, 1.0), (1.0, f32::INFINITY)] {
            assert_eq!(Water { cell, depth, most: 3 }.waves(0.5), None, "{cell} {depth}");
        }
        assert_eq!(WATERS[0].waves(0.0), None);
    }

    #[test]
    fn the_titles_frame_is_not_touched() {
        for step in [TITLE_FRAME, TITLE_FRAME * 0.995, 0.05, 0.0, -1.0, f32::NAN] {
            assert_eq!(short(step), None, "{step}");
        }
        assert_eq!(short(TITLE_FRAME / 2.0), Some(0.5));
    }

    #[test]
    fn each_trail_has_its_own_thirtieths() {
        let mut trails = [(0, Beat::default()); 2];
        let mut whole = [0; 2];
        for frame in 0..1200 {
            // (The second water is there in every other frame only.)
            whole[0] += u32::from(trail(&mut trails, 0x1000, 1.0 / 120.0));
            if frame % 2 == 0 {
                whole[1] += u32::from(trail(&mut trails, 0x2000, 1.0 / 120.0));
            }
        }
        assert_eq!(whole, [300, 150]);
    }

    /// A recorder as the title's function for the water's numbers uses it.
    #[repr(C)]
    pub(in super::super) struct Recorder {
        table: *const usize,
        functions: [usize; 0xB8 / 8 + 1],
        pub taken: Vec<Numbers>,
    }

    impl Recorder {
        pub fn new() -> Box<Self> {
            let mut functions = [0; 0xB8 / 8 + 1];
            functions[0xB8 / 8] = taken as *const () as usize;
            let mut recorder = Box::new(Recorder { table: std::ptr::null(), functions, taken: vec![] });
            recorder.table = recorder.functions.as_ptr();
            recorder
        }
    }

    impl Numbers {
        pub fn read(mut self, offset: usize) -> f32 {
            *self.at(offset)
        }
    }

    extern "system" fn taken(recorder: *mut Recorder, _slot: u32, numbers: *const Numbers, len: u32) {
        assert_eq!(len, LEN);
        // SAFETY: the test's recorder, and the numbers on the caller's stack.
        unsafe { (*recorder).taken.push(numbers.read_unaligned()) };
    }

    #[test]
    fn numbers_change_only_where_they_must() {
        let numbers = Numbers(std::array::from_fn(|i| 1.0 + i as f32));
        let mut recorder = Recorder::new();
        let at = &raw mut *recorder as usize;
        for (part, changed) in [
            (Part::Title, vec![]),
            (Part::Flow(0.5), vec![(FLOW_AT, 30.0)]),
            (Part::Waves(0.5), vec![(REACH_AT, 5.5), (BED_AT, 8.5)]),
        ] {
            PART.set(part);
            // SAFETY: the test's recorder.
            unsafe { hand_over(at, 3, &numbers, LEN) };
            let mut wanted = numbers;
            changed.into_iter().for_each(|(offset, value)| *wanted.at(offset) = value);
            assert_eq!(recorder.taken.pop().unwrap().0, wanted.0, "{part:?}");
            assert_eq!(HANDED.get(), numbers.read(STEP_AT));
        }
        PART.set(Part::Title);
    }

    #[test]
    fn the_places_name_what_is_read() {
        let named = |place: Place, operand: usize, behind: usize| {
            let by = i32::from_le_bytes(place.bytes[operand..operand + 4].try_into().unwrap());
            (place.at + behind).checked_add_signed(by as isize).unwrap()
        };
        assert_eq!(named(COUNTS, 16, 20), MOST);
        assert_eq!(named(FOAM, 1, 5), FOAM_TITLE);
        assert_eq!(named(READY, 1, 5), READY_TITLE);
        assert_eq!(ANEW.bytes[2..], (ANEW_AT as u32).to_le_bytes());
    }
}
