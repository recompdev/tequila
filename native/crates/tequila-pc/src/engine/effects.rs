//! What the engine lays over the whole picture and the player can leave out: darker corners, darker edges, a texture, the flares in the lens, the
//! shimmer over hot ground, and the blur of what is out of focus.
//!
//! The engine has a way without each of them, for frames that want none. It takes that way whenever the player wants it to; a change counts from
//! the next frame on. The blur of what is out of focus can also be had in cutscenes alone. (The corners that go dark when the player aims or moves fast are another matter: `small.rs`.)
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*};

use larp_game::hooks::Function;
use larp_game::settings::ScreenEffect;

const CORNERS: usize = 0;
const EDGES: usize = 1;
const HAZE: usize = 2;
const FOCUS: usize = 3;
const OVERLAY: usize = 4;
const FLARES: usize = 5;
/// Which of them are left out.
static WITHOUT: [AtomicBool; 6] = [const { AtomicBool::new(false) }; 6];

fn left_out(effect: usize) -> bool {
    WITHOUT[effect].load(Relaxed)
}

/// Whether the player wants an effect.
pub fn keep(effect: ScreenEffect, kept: bool) {
    let effect = match effect {
        ScreenEffect::Vignette => CORNERS,
        ScreenEffect::DarkEdges => EDGES,
        ScreenEffect::HeatHaze => HAZE,
        ScreenEffect::DepthOfField => FOCUS,
        ScreenEffect::Overlay => OVERLAY,
        ScreenEffect::LensFlare => FLARES,
        ScreenEffect::AimVignette => return,
    };
    WITHOUT[effect].store(!kept, Relaxed);
}

/// The blur of what is out of focus is wanted while a cutscene plays, and not else.
static FOCUS_IN_CUTSCENES_ONLY: AtomicBool = AtomicBool::new(false);

pub fn focus_in_cutscenes_only(only: bool) {
    FOCUS_IN_CUTSCENES_ONLY.store(only, Relaxed);
}

/// Whether the blur is left out of the frame to come. A cutscene is only asked about where that decides it: the first question starts the looking.
fn focus_left_out(cutscene_plays: impl FnOnce() -> bool) -> bool {
    left_out(FOCUS) || FOCUS_IN_CUTSCENES_ONLY.load(Relaxed) && !cutscene_plays()
}

/// How much there is of the darker edges and of what is laid over the picture, the bits of it. [`BY_EACH`]: whether there is all or nothing of each is
/// the player's choice for it.
static DARKENING: AtomicU32 = AtomicU32::new(BY_EACH);
const BY_EACH: u32 = u32::MAX;

/// A part of the whole, or nothing (also less than 0) for [`BY_EACH`].
pub fn darken(part: Option<f32>) {
    DARKENING.store(part.filter(|p| *p >= 0.0).map_or(BY_EACH, |p| p.min(1.0).to_bits()), Relaxed);
}

/// How much there is of one of the two.
fn part_of(effect: usize) -> f32 {
    match DARKENING.load(Relaxed) {
        BY_EACH => f32::from(!left_out(effect)),
        bits => f32::from_bits(bits),
    }
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static ENGINES_EDGES: AtomicUsize = AtomicUsize::new(0);
static ENGINES_CORNERS: AtomicUsize = AtomicUsize::new(0);
static ENGINES_HAZE: AtomicUsize = AtomicUsize::new(0);

/// What the picture is multiplied with, for the programs that do it: a colour each for the top, the middle and the bottom, and for the left, the
/// middle and the right. Of colours that follow what is in the picture some goes on top of each. The rest says where they run into each other.
type Edges = [f32; 40];
const COLOURS: [usize; 6] = [0, 4, 8, 17, 21, 25];
const MORE: [usize; 6] = [14, 15, 16, 31, 32, 33];

/// The engine works that out for a frame. Both the program that adapts the brightness of parts of the picture and the last one over it get this.
extern "system" fn edges(settings: usize, out: *mut Edges) {
    // SAFETY: the engine's function, with its own arguments; it gives room for all of it.
    let out = unsafe {
        let engine: extern "system" fn(usize, *mut Edges) = std::mem::transmute(ENGINES_EDGES.load(Acquire));
        engine(settings, out);
        &mut *out
    };
    let part = part_of(EDGES);
    if part < 1.0 {
        COLOURS.iter().flat_map(|&c| c..c + 3).for_each(|c| out[c] = 1.0 + (out[c] - 1.0) * part);
        MORE.iter().for_each(|&m| out[m] *= part);
    }
}

/// What the engine lays over the whole picture: a colour and how much there is of it (at nought its program leaves it out), and which part of its
/// texture.
type Overlay = [f32; 8];
const OF_IT: usize = 3;
static ENGINES_OVERLAY: AtomicUsize = AtomicUsize::new(0);

extern "system" fn overlay(this: usize, out: *mut Overlay, settings: usize) {
    // SAFETY: the engine's function, with its own arguments; it gives room for all of it.
    unsafe {
        let engine: extern "system" fn(usize, *mut Overlay, usize) = std::mem::transmute(ENGINES_OVERLAY.load(Acquire));
        engine(this, out, settings);
        (*out)[OF_IT] *= part_of(OVERLAY);
    }
}

/// The engine changes a frame's picture by named sets of numbers. One of them, for its camera for photos, has no flares in the lens. (Found by ZiZc3:
/// VI-Patch, by way of Darner's `title_patch.rs`, GPL-3.0-or-later.)
mod flares {
    /// Where the sets are.
    pub(super) const SETS: usize = 0xAB4_68C0;
    /// Finds one by the sum of its name.
    pub(super) const FIND: usize = 0x49_4D20;
    /// Has the frame changed by one: how much of it, and in which order (-1: its own).
    pub(super) const APPLY: usize = 0x52A_9890;
    pub(super) const WITHOUT: u32 = 0x17E9_AD94;
    /// Where the engine calls [`BEFORE`], every frame, as it goes through what changes the picture.
    pub(super) const CALLED: usize = 0x49_4DCB;
    pub(super) const CALL: [u8; 5] = [0xE8, 0xE0, 0, 0, 0];
    pub(super) const BEFORE: usize = 0x49_4EB0;
    pub(super) const FIND_ENTRY: [u8; 9] = [0x56, 0x85, 0xD2, 0x0F, 0x84, 0x81, 0, 0, 0];
    pub(super) const APPLY_ENTRY: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xEC, 0x38];
}

/// In place of the engine's call.
extern "system" fn flares(of: usize) {
    let base = BASE.load(Relaxed);
    // SAFETY: the engine's functions, on the thread and at the point where it calls such ones itself.
    unsafe {
        let before: extern "system" fn(usize) = std::mem::transmute(base + flares::BEFORE);
        before(of);
        if left_out(FLARES) {
            let find: extern "system" fn(usize, u32) -> usize = std::mem::transmute(base + flares::FIND);
            let apply: extern "system" fn(usize, f32, i32) = std::mem::transmute(base + flares::APPLY);
            let set = find(base + flares::SETS, flares::WITHOUT);
            if set != 0 {
                apply(set, 1.0, -1);
            }
        }
    }
}

/// Where darker corners lie, how they run out, their colour, and how much there is of them: at nought the engine's programs leave them out.
type Corners = [f32; 16];
const HOW_MUCH: usize = 7;
/// The engine has two of them. This is what it knows of the one that is always there.
const ALWAYS: usize = 0x765_9A80;

extern "system" fn corners(which: usize, out: *mut Corners, settings: usize) {
    // SAFETY: the engine's function, with its own arguments; it gives room for all of it.
    unsafe {
        let engine: extern "system" fn(usize, *mut Corners, usize) = std::mem::transmute(ENGINES_CORNERS.load(Acquire));
        engine(which, out, settings);
        if left_out(CORNERS) && which == BASE.load(Relaxed) + ALWAYS {
            (*out)[HOW_MUCH] = 0.0;
        }
    }
}

/// Whether a frame has shimmering air. The engine asks this before it draws anything of a frame, and leaves out all that has to do with it if not.
extern "system" fn haze(settings: usize) -> u8 {
    // SAFETY: the engine's own object, on a thread of its that is not at it yet.
    unsafe { focus(BASE.load(Relaxed) + focus::OBJECT, crate::trainer::cutscene_plays) };
    if left_out(HAZE) {
        return 0;
    }
    // SAFETY: the engine's function, with its own argument.
    unsafe {
        let engine: extern "system" fn(usize) -> u8 = std::mem::transmute(ENGINES_HAZE.load(Acquire));
        engine(settings)
    }
}

/// What blurs that which is out of focus.
mod focus {
    /// Where the engine keeps it.
    pub(super) const OBJECT: usize = 0x9E2_4E70;
    /// In which of its ways it works. Nought: not at all, as when it could not be set up.
    pub(super) const WAY: usize = 0x1B8;
    /// The way it was set up for.
    pub(super) const MADE_FOR: usize = 0xA4;
}

/// The way was set to nought for the player, and not set back since.
static TAKEN: AtomicBool = AtomicBool::new(false);

/// Without the player's word the way is left as it is: a mod may have set it for its own camera. (Found by TheBen, Darner issue 1315.)
///
/// # Safety
/// The engine keeps its object, or nothing, at `kept`; nobody else is at it.
unsafe fn focus(kept: usize, cutscene_plays: impl FnOnce() -> bool) {
    // SAFETY: by contract.
    unsafe {
        let object = (kept as *const usize).read();
        if object == 0 {
            return;
        }
        let way = (object + focus::WAY) as *mut u32;
        let out = focus_left_out(cutscene_plays);
        let wanted = match out {
            true => 0,
            false if TAKEN.load(Relaxed) => ((object + focus::MADE_FOR) as *const u32).read(),
            false => return,
        };
        TAKEN.store(out, Relaxed);
        if way.read() != wanted {
            way.write(wanted);
        }
    }
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    let at = |rva, entry| Function { rva, entry, rip_relative: &[] };
    BASE.store(base, Relaxed);
    // SAFETY: by contract; the signatures are read in the engine's code.
    unsafe {
        super::before(base, &at(0x25F_2A60, &[0x48, 0x81, 0xEC, 0xD8, 0, 0, 0]), edges as *const () as usize, &ENGINES_EDGES, "the darker edges")?;
        let entry = &[0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0xA0, 0, 0, 0];
        super::before(base, &at(0x67_E110, entry), corners as *const () as usize, &ENGINES_CORNERS, "the darker corners")?;
        super::before(base, &at(0xAA_1290, &[0x56, 0x48, 0x83, 0xEC, 0x20]), haze as *const () as usize, &ENGINES_HAZE, "the shimmering air")?;
        let entry = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x38];
        super::before(base, &at(0x1FB_4190, entry), overlay as *const () as usize, &ENGINES_OVERLAY, "what is laid over the picture")?;
        for (rva, entry) in [(flares::FIND, &flares::FIND_ENTRY[..]), (flares::APPLY, &flares::APPLY_ENTRY[..])] {
            if std::slice::from_raw_parts((base + rva) as *const u8, entry.len()) != entry {
                return Err(format!("the engine: what changes the picture at +{rva:#x} is another"));
            }
        }
        larp_loader::call_site(base + flares::CALLED, &flares::CALL, flares as *const () as usize).map_err(|e| format!("the engine: the lens' flares: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    /// (The switches are the whole program's.)
    static ONE: Mutex<()> = Mutex::new(());

    fn without<T>(effect: ScreenEffect, f: impl FnOnce() -> T) -> T {
        keep(effect, false);
        let got = f();
        keep(effect, true);
        got
    }

    #[test]
    fn without_darker_edges_the_picture_is_multiplied_with_one() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        extern "system" fn engine(settings: usize, out: *mut Edges) {
            // SAFETY: this test's.
            unsafe { *out = std::array::from_fn(|i| (settings + i) as f32) };
        }
        ENGINES_EDGES.store(engine as *const () as usize, Release);
        let ask = || {
            let mut out = [0.0; 40];
            edges(100, &mut out);
            out
        };
        let whole = ask();
        assert_eq!(whole, std::array::from_fn(|i| (100 + i) as f32));
        let plain = without(ScreenEffect::DarkEdges, ask);
        // As the program reads them: three colours down and three across, and what goes on top of each.
        for (colour, more) in [(0, 14), (4, 15), (8, 16), (17, 31), (21, 32), (25, 33)] {
            assert_eq!((&plain[colour..colour + 3], plain[more]), (&[1.0; 3][..], 0.0));
        }
        let changed = (0..40).filter(|&i| plain[i] != whole[i]).count();
        assert_eq!(changed, 24, "the rest stays");
        assert_eq!(ask(), whole, "and it comes back");
    }

    #[test]
    fn there_may_be_a_part_of_the_edges_and_the_overlay() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        extern "system" fn engines_edges(_: usize, out: *mut Edges) {
            // SAFETY: this test's.
            unsafe { *out = [0.5; 40] };
        }
        extern "system" fn engines_overlay(this: usize, out: *mut Overlay, settings: usize) {
            // SAFETY: this test's.
            unsafe { *out = [(this + settings) as f32; 8] };
        }
        ENGINES_EDGES.store(engines_edges as *const () as usize, Release);
        ENGINES_OVERLAY.store(engines_overlay as *const () as usize, Release);
        let ask = || {
            let (mut e, mut o) = ([0.0; 40], [0.0; 8]);
            edges(0, &mut e);
            overlay(1, &mut o, 3);
            (e[COLOURS[2]], e[MORE[0]], o)
        };
        let laid = |much: f32| std::array::from_fn(|i| if i == OF_IT { much } else { 4.0 });
        assert_eq!(ask(), (0.5, 0.5, laid(4.0)));
        assert_eq!(without(ScreenEffect::Overlay, ask), (0.5, 0.5, laid(0.0)));
        darken(Some(0.25));
        assert_eq!(ask(), (0.875, 0.125, laid(1.0)));
        assert_eq!(without(ScreenEffect::DarkEdges, ask), (0.875, 0.125, laid(1.0)), "the part has the say");
        darken(Some(-1.0));
        assert_eq!(ask(), (0.5, 0.5, laid(4.0)));
    }

    #[test]
    fn only_the_corners_that_are_always_dark_are_left_out() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        extern "system" fn engine(_: usize, out: *mut Corners, settings: usize) {
            // SAFETY: this test's.
            unsafe { *out = [settings as f32; 16] };
        }
        ENGINES_CORNERS.store(engine as *const () as usize, Release);
        let ask = |which| {
            let mut out = [0.0; 16];
            corners(BASE.load(Relaxed) + which, &mut out, 3);
            out
        };
        assert_eq!(ask(ALWAYS), [3.0; 16]);
        let (always, other) = without(ScreenEffect::Vignette, || (ask(ALWAYS), ask(ALWAYS + 0x110)));
        assert_eq!(always, std::array::from_fn(|i| if i == HOW_MUCH { 0.0 } else { 3.0 }));
        assert_eq!(other, [3.0; 16]);
    }

    #[test]
    fn what_is_out_of_focus_is_blurred_as_it_was_set_up_or_not_at_all() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut object = vec![0u32; 0x2A0 / 4];
        let (way, made_for) = (focus::WAY / 4, focus::MADE_FOR / 4);
        (object[way], object[made_for]) = (4, 4);
        let kept = object.as_mut_ptr() as usize;
        // SAFETY: this test's own.
        let turn = || unsafe { focus(&raw const kept as usize, || panic!("nobody is to be asked")) };
        let now = || unsafe { ((kept + focus::WAY) as *const u32).read() };
        turn();
        assert_eq!(now(), 4);
        without(ScreenEffect::DepthOfField, turn);
        assert_eq!(now(), 0);
        turn();
        assert_eq!(now(), 4);
        // Somebody else's choice, as a mod's for its own camera, stays: only what was taken away here comes back.
        // SAFETY: this test's own.
        unsafe { ((kept + focus::WAY) as *mut u32).write(0) };
        turn();
        assert_eq!(now(), 0);
        without(ScreenEffect::DepthOfField, turn);
        turn();
        assert_eq!(now(), 4);
        // There is none yet.
        // SAFETY: as above.
        unsafe { focus(&raw const *Box::new(0usize) as usize, || false) };
    }

    #[test]
    fn the_blur_is_there_by_the_choice_and_the_cutscene() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut object = vec![0u32; 0x2A0 / 4];
        let (way, made_for) = (focus::WAY / 4, focus::MADE_FOR / 4);
        (object[way], object[made_for]) = (4, 4);
        let kept = object.as_mut_ptr() as usize;
        // SAFETY: this test's own.
        let turn = |plays: bool| unsafe {
            focus(&raw const kept as usize, || plays);
            ((kept + focus::WAY) as *const u32).read()
        };
        // Off, cutscenes only and on, each in play, in a cutscene and in play again.
        for (kept_at_all, only, want) in [(false, false, [0, 0, 0]), (true, true, [0, 4, 0]), (true, false, [4, 4, 4])] {
            keep(ScreenEffect::DepthOfField, kept_at_all);
            focus_in_cutscenes_only(only);
            assert_eq!([turn(false), turn(true), turn(false)], want, "kept {kept_at_all}, only {only}");
        }
        keep(ScreenEffect::DepthOfField, true);
        focus_in_cutscenes_only(false);
        assert_eq!(turn(false), 4);
    }
}
