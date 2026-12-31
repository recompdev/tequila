//! A frame without projected decals: their target is not cleared again, and not looked through.
//!
//! One pass of the title's (title+0x3355630) clears a target of 128 bits a pixel and draws what is in a set into it, by the numbers of triangles
//! ("vfxvbuffer"). Nothing else writes that target. Right behind the pass a function (title+0x150ED50) sorts the screen's tiles by what lies there
//! (`shaders/programs/0e90505eff274aa4.compute.hlsl`) and blends the decals of those that have some into the G-buffer: a dispatch over all the
//! picture, four with arguments of the card's, and six targets that become writable for them and targets again. In a target of zeros it finds no tile:
//! it writes nothing, and all four are of no groups. Most frames are like that.
//!
//! The pass begins by setting the title's own two counts of such draws to nought, so just before that they say what the last pass drew. A pass that
//! began with an empty set and counted no draw left the target as it was.
//!
//! The clear goes through a function that is told whether to clear, and the title itself says no in the second pass of a frame. [`bind_and_clear`]
//! says the same. The targets, the barriers and what the list has bound stay the title's.
//!
//! From EngineHook (`crates/enginehook-adapter/src/wide_clear`, `sites/wide-clear.toml`, dfd0ad8, GPL-3.0-or-later), which leaves the clear out
//! before a pass that draws as well. Not here: the renderer can give a target back that nothing used for 300 frames (`Textures::rest`) and make it
//! anew for the same object, with anything in it. So it is always cleared before something is drawn, and once in [`AGAIN`] passes at least.
//!
//! `LARP_WIDE_CLEAR=0` leaves the title's code as it is.

use std::sync::atomic::{
    AtomicU32, AtomicU64, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};

use crate::engine::title_code::{self, Site};

const SWITCH: &str = "LARP_WIDE_CLEAR";

/// Where the pass begins, and what it calls there.
const BEGINS: Site = Site { at: 0x335_5677, bytes: &BEGINS_CALL };
const BEGINS_CALL: [u8; 5] = [0xE8, 0x24, 0x01, 0xCC, 0xFE];
const BEGIN: usize = 0x201_57A0;
/// In there: `mov qword ptr [DRAWN], 0`, both counts.
const NONE_DRAWN: Site = Site { at: 0x201_57DD, bytes: &[0x48, 0xC7, 0x05, 0xF4, 0x33, 0x17, 0x07, 0, 0, 0, 0] };
/// The branch for the first pass of a frame: `mov al, 1`, which goes to the arguments "leave the depth" and "clear the colours", and the call.
const CLEARS: Site = Site { at: 0xCF_0346, bytes: &[0xB0, 0x01, 0x88, 0x44, 0x24, 0x30, 0x88, 0x44, 0x24, 0x20, 0xE8, 0x9B, 0, 0, 0] };
const CLEARS_AT: usize = CLEARS.at + 10;
const CLEARS_CALL: [u8; 5] = [0xE8, 0x9B, 0, 0, 0];
const BIND_AND_CLEAR: usize = 0xCF_03F0;
/// The first call of the function that makes the target: it asks how wide.
const MAKES: Site = Site { at: 0x577_A4DC, bytes: &MAKES_CALL };
const MAKES_CALL: [u8; 5] = [0xE8, 0xDF, 0xA8, 0x03, 0xFB];
const WIDTH: usize = 0x7B_4DC0;
/// The call of the pass, and right behind it the one of what reads the target.
const READS: Site = Site { at: 0x329_6522, bytes: &[0xE8, 0x09, 0xF1, 0x0B, 0, 0xE8, 0x24, 0x88, 0x27, 0xFE] };
const READS_AT: usize = READS.at + 5;
const READS_CALL: [u8; 5] = [0xE8, 0x24, 0x88, 0x27, 0xFE];
const READ: usize = 0x150_ED50;
/// Something comes into the set: `inc dword ptr [ENTRIES]`.
const ENTERS: Site = Site { at: 0x44_5AA0, bytes: &[0xFF, 0x05, 0x26, 0x31, 0xD4, 0x08] };
/// A draw is counted, in one of two places: `mov r14d, [count]; lea eax, [r14+1]; mov [count], eax`.
const COUNTS: [Site; 2] = [
    Site { at: 0x4F8_0411, bytes: &[0x44, 0x8B, 0x35, 0xC4, 0x87, 0x20, 0x04, 0x41, 0x8D, 0x46, 0x01, 0x89, 0x05, 0xBA, 0x87, 0x20, 0x04] },
    Site { at: 0x4F8_0520, bytes: &[0x44, 0x8B, 0x35, 0xB9, 0x86, 0x20, 0x04, 0x41, 0x8D, 0x46, 0x01, 0x89, 0x05, 0xAF, 0x86, 0x20, 0x04] },
];
const SITES: [&Site; 8] = [&BEGINS, &NONE_DRAWN, &CLEARS, &MAKES, &READS, &ENTERS, &COUNTS[0], &COUNTS[1]];

/// How much is in the set.
const ENTRIES: usize = 0x918_8BCC;
/// The two counts of draws.
const DRAWN: [usize; 2] = [0x918_8BDC, 0x918_8BE0];
/// In a target of the engine's: its texture.
const TEXTURE: usize = 8;

/// So many clears in a row are left out at most: fewer than the frames after which the renderer gives a target back.
const AGAIN: u32 = 240;

/// The image's base, set before a hook goes in.
static BASE: AtomicUsize = AtomicUsize::new(0);
static ZERO: Zero = Zero::new();
/// How often the target would have been looked through, how often it was not, and the clears left out.
static ASKED: AtomicU64 = AtomicU64::new(0);
static LEFT_OUT: AtomicU64 = AtomicU64::new(0);
static KEPT: AtomicU64 = AtomicU64::new(0);

/// What is known of the target. Written by the thread that records the pass, one pass after the other, as the title's own counts are, and when the
/// target is made, which no pass goes on beside.
struct Zero {
    /// The texture cleared last. 0: something may be in it.
    texture: AtomicUsize,
    /// How much was in the set when the last pass began.
    entries: AtomicU32,
    /// Clears left out since the last one.
    kept: AtomicU32,
}

impl Zero {
    const fn new() -> Self {
        Self { texture: AtomicUsize::new(0), entries: AtomicU32::new(0), kept: AtomicU32::new(0) }
    }

    /// A pass begins with so much in the set. `drew`: something was counted since the last one began.
    fn begins(&self, drew: bool, entries: u32) {
        let before = self.entries.swap(entries, Relaxed);
        if drew || before != 0 {
            self.forget();
        }
    }

    /// The title clears `texture`. Whether that can be left out; the texture holds nothing but zero behind it either way.
    fn clears(&self, texture: usize) -> bool {
        let zero = self.texture.swap(texture, Relaxed) == texture && texture != 0;
        let kept = self.kept.load(Relaxed);
        let keep = zero && self.entries.load(Relaxed) == 0 && kept < AGAIN;
        self.kept.store(if keep { kept + 1 } else { 0 }, Relaxed);
        keep
    }

    /// Whether the target holds nothing but zero behind the pass. `drew`: something was counted since it began.
    fn still(&self, drew: bool) -> bool {
        !drew && self.entries.load(Relaxed) == 0 && self.texture.load(Relaxed) != 0
    }

    /// Something else may be in the target.
    fn forget(&self) {
        self.texture.store(0, Relaxed);
    }
}

/// A number of the title's.
fn number(rva: usize) -> u32 {
    // SAFETY: a word of the image's data that the compared code names, aligned; other threads of the title write it.
    unsafe { AtomicU32::from_ptr((BASE.load(Acquire) + rva) as *mut u32) }.load(Relaxed)
}

/// Whether a draw was counted since the last pass began.
fn drew() -> bool {
    DRAWN.iter().any(|&count| number(count) != 0)
}

/// In place of what the pass calls first.
extern "system" fn begins() {
    ZERO.begins(drew(), number(ENTRIES));
    // SAFETY: the function this call named; it takes nothing and answers nothing.
    let title: extern "system" fn() = unsafe { std::mem::transmute(BASE.load(Acquire) + BEGIN) };
    title();
}

type BindAndClear = extern "system" fn(usize, u32, *const usize, usize, u8, u8, u8) -> usize;

/// In place of the function that binds the target and the depth, and clears what it is told to.
extern "system" fn bind_and_clear(
    list: usize,
    count: u32,
    targets: *const usize,
    depth: usize,
    colours: u8,
    clear_depth: u8,
    keep_depth: u8,
) -> usize {
    // SAFETY: the title's array of one target, which is 0 or a live one.
    let texture = unsafe {
        match targets.read() {
            0 => 0,
            target => ((target + TEXTURE) as *const usize).read(),
        }
    };
    let keep = ZERO.clears(texture);
    KEPT.fetch_add(keep.into(), Relaxed);
    // SAFETY: the function this call named, with its own arguments, or the "no" the title says itself.
    let title: BindAndClear = unsafe { std::mem::transmute(BASE.load(Acquire) + BIND_AND_CLEAR) };
    title(list, count, targets, depth, if keep { 0 } else { colours }, clear_depth, keep_depth)
}

/// In place of the first thing asked where the target is made.
extern "system" fn makes(screen: usize) -> usize {
    ZERO.forget();
    // SAFETY: the function this call named, with its own argument.
    let title: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(BASE.load(Acquire) + WIDTH) };
    title(screen)
}

/// In place of what looks the target through. It answers nothing, and nothing but what it runs itself reads its lists of tiles.
extern "system" fn reads() {
    let asked = ASKED.fetch_add(1, Relaxed) + 1;
    if ZERO.still(drew()) {
        let left_out = LEFT_OUT.fetch_add(1, Relaxed) + 1;
        if title_code::to_say(left_out) {
            let kept = KEPT.load(Relaxed);
            tracing::info!(
                "projected decals: {left_out} of {asked} frames had none, and their target was not looked through; it was not cleared again {kept} \
                 times (said at 1, 2, 4, 8, ...)"
            );
        }
        return;
    }
    // SAFETY: the function this call named; it takes nothing.
    let title: extern "system" fn() = unsafe { std::mem::transmute(BASE.load(Acquire) + READ) };
    title();
}

/// Compares every site, and then puts ours in the four calls. The two that only take notice come first, so that whatever cannot be written, nothing is
/// left out that the others do not know of.
///
/// # Safety
/// `base` is a mapped image that holds every site for good, and no title code runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: by the contract.
    unsafe { title_code::compare(base, &SITES) }?;
    BASE.store(base, Release);
    for (at, call, ours) in [
        (MAKES.at, &MAKES_CALL, makes as *const () as usize),
        (BEGINS.at, &BEGINS_CALL, begins as *const () as usize),
        (CLEARS_AT, &CLEARS_CALL, bind_and_clear as *const () as usize),
        (READS_AT, &READS_CALL, reads as *const () as usize),
    ] {
        // SAFETY: a direct call, compared above; ours takes and answers what the function it named does.
        unsafe { larp_loader::call_site(base + at, call, ours) }.map_err(|e| format!("title+{at:#x}: {e}"))?;
    }
    Ok(())
}

/// Call once, before the title runs.
pub(super) fn install(base: usize) {
    title_code::guard(
        SWITCH,
        "frames without projected decals",
        "their target is cleared and looked through all the same",
        // SAFETY: the mapped image of the build, before any title thread runs.
        || unsafe { place(base) },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: usize = 0x1000;
    const B: usize = 0x2000;

    /// The end of the instruction at `at`, and the displacement in its last four bytes, or those before `behind` more.
    fn goes_to(at: usize, code: &[u8], behind: usize) -> usize {
        let end = code.len() - behind;
        let far = i32::from_le_bytes(code[end - 4..end].try_into().unwrap());
        (at + code.len()).wrapping_add_signed(far as isize)
    }

    #[test]
    fn the_calls_and_the_numbers_are_the_ones_meant() {
        assert_eq!(goes_to(BEGINS.at, &BEGINS_CALL, 0), BEGIN);
        assert_eq!(goes_to(CLEARS_AT, &CLEARS_CALL, 0), BIND_AND_CLEAR);
        assert_eq!(goes_to(MAKES.at, &MAKES_CALL, 0), WIDTH);
        assert_eq!(goes_to(READS_AT, &READS_CALL, 0), READ);
        assert_eq!((&CLEARS.bytes[10..], &READS.bytes[5..]), (&CLEARS_CALL[..], &READS_CALL[..]));
        // The call before the reader's is the one of the pass, and the pass begins behind its prologue.
        let pass = goes_to(READS.at, &READS.bytes[..5], 0);
        assert_eq!((pass, BEGINS.at - pass), (0x335_5630, 0x47));

        assert_eq!(goes_to(ENTERS.at, ENTERS.bytes, 0), ENTRIES);
        for (site, count) in COUNTS.iter().zip(DRAWN) {
            assert_eq!((goes_to(site.at, &site.bytes[..7], 0), goes_to(site.at + 11, &site.bytes[11..], 0)), (count, count));
        }
        // One store of eight bytes sets both counts to nought.
        assert!((BEGIN..BEGIN + 0x54).contains(&NONE_DRAWN.at));
        assert_eq!((goes_to(NONE_DRAWN.at, NONE_DRAWN.bytes, 4), DRAWN[1] - DRAWN[0]), (DRAWN[0], 4));
    }

    /// One pass: what the one before drew, the set now, and the clear.
    fn pass(zero: &Zero, drew: bool, entries: u32, texture: usize) -> bool {
        zero.begins(drew, entries);
        zero.clears(texture)
    }

    #[test]
    fn the_first_clear_stays_and_the_next_goes_while_nothing_is_drawn() {
        let zero = Zero::new();
        assert!(!pass(&zero, false, 0, A), "never cleared yet");
        assert!(pass(&zero, false, 0, A));
        assert!(!pass(&zero, false, 3, A), "this pass may draw");
        assert!(!pass(&zero, true, 0, A), "drawn into");
        assert!(pass(&zero, false, 0, A));
    }

    #[test]
    fn a_draw_nobody_counted_and_one_from_an_empty_set_keep_the_clear() {
        let zero = Zero::new();
        pass(&zero, false, 2, A);
        assert!(!pass(&zero, false, 0, A), "the set had something");
        assert!(pass(&zero, false, 0, A));
        assert!(!pass(&zero, true, 0, A), "the set was empty, and yet something was drawn");
    }

    #[test]
    fn a_second_pass_of_a_frame_has_no_clear_and_counts() {
        let zero = Zero::new();
        pass(&zero, false, 0, A);
        assert!(zero.still(false));
        // (The title's own branch without a clear: only the beginning is seen.)
        zero.begins(false, 1);
        assert!(!zero.still(true));
        assert!(!pass(&zero, true, 0, A));
        // The first drew, the second did not: what the first drew is there.
        assert!(!zero.still(true));
        zero.begins(true, 0);
        assert!(!zero.still(false));
    }

    #[test]
    fn another_target_a_new_one_and_none_are_cleared() {
        let zero = Zero::new();
        pass(&zero, false, 0, A);
        assert!(!pass(&zero, false, 0, B));
        assert!(!pass(&zero, false, 0, A));
        zero.forget();
        assert!(!zero.still(false), "made anew");
        assert!(!pass(&zero, false, 0, A), "at the same address");
        for _ in 0..2 {
            assert!(!pass(&zero, false, 0, 0));
            assert!(!zero.still(false), "no target");
        }
    }

    #[test]
    fn it_is_looked_through_unless_the_pass_began_empty_and_drew_nothing() {
        let zero = Zero::new();
        zero.begins(false, 0);
        assert!(!zero.still(false), "never cleared");
        zero.clears(A);
        assert!(zero.still(false));
        assert!(!zero.still(true), "drawn from an empty set");
        pass(&zero, false, 2, A);
        assert!(!zero.still(false), "something in the set");
    }

    #[test]
    fn it_is_cleared_again_before_the_renderer_would_give_it_back() {
        let zero = Zero::new();
        let cleared: Vec<usize> = (0..2000).filter(|_| !pass(&zero, false, 0, A)).collect();
        assert_eq!(cleared[0], 0);
        assert!(cleared.windows(2).all(|two| two[1] - two[0] == AGAIN as usize + 1), "{cleared:?}");
        // `Textures::rest`: 300 frames.
        const { assert!(AGAIN + 1 < 300) };
        // One in between counts.
        let zero = Zero::new();
        (0..100).for_each(|_| _ = pass(&zero, false, 0, A));
        pass(&zero, false, 1, A);
        pass(&zero, false, 0, A);
        assert_eq!((0..2000).take_while(|_| pass(&zero, false, 0, A)).count(), AGAIN as usize);
        assert!(zero.still(false), "zero behind the clear too");
    }

    /// Everything a few frames can do, beside a target that is cleared and looked through as the title has it.
    mod all {
        use super::*;

        /// What happens to the target before a frame's pass.
        #[derive(Clone, Copy, Debug)]
        enum Before {
            Nothing,
            MadeAnew,
            Another,
        }

        #[derive(Clone, Copy, Debug)]
        struct Frame {
            before: Before,
            /// The first pass of its frame, with a clear.
            first: bool,
            entries: u32,
            /// Draws the title counts, and whether something came into the target.
            counted: u32,
            writes: bool,
        }

        /// What is in the target: `None`, anything; else the frames that drew into it since a clear.
        type Holds = Option<Vec<usize>>;

        #[derive(Clone)]
        struct Now {
            zero: (usize, u32, u32),
            texture: usize,
            count: u32,
            titles: Holds,
            ours: Holds,
        }

        fn frames() -> Vec<Frame> {
            let mut all = Vec::new();
            for before in [Before::Nothing, Before::MadeAnew, Before::Another] {
                for first in [true, false] {
                    // (The title changes its target only where it makes one, and clears that first.)
                    if !first && matches!(before, Before::Another) {
                        continue;
                    }
                    for (entries, counted, writes) in
                        [(0, 0, false), (0, 1, false), (0, 1, true), (2, 0, false), (2, 1, false), (2, 1, true), (2, 0, true)]
                    {
                        all.push(Frame { before, first, entries, counted, writes });
                    }
                }
            }
            all
        }

        /// How many times the target was not looked through, and not cleared.
        fn go(now: &Now, left: usize, frames: &[Frame], past: &mut Vec<Frame>, found: &mut [u64; 2]) {
            if left == 0 {
                return;
            }
            for &f in frames {
                past.push(f);
                let mut n = now.clone();
                let (texture, entries, kept) = n.zero;
                let zero = Zero { texture: texture.into(), entries: entries.into(), kept: kept.into() };
                match f.before {
                    Before::Nothing => {}
                    Before::MadeAnew => {
                        zero.forget();
                        (n.titles, n.ours) = (None, None);
                    }
                    // (Two that take turns: what the other holds is of no use to either.)
                    Before::Another => {
                        n.texture = A + B - n.texture;
                        (n.titles, n.ours) = (None, None);
                    }
                }
                zero.begins(n.count != 0, f.entries);
                n.count = 0;
                if f.first {
                    n.titles = Some(Vec::new());
                    if zero.clears(n.texture) {
                        assert_eq!(n.ours, Some(Vec::new()), "not cleared: {past:?}");
                        assert_eq!(f.entries, 0, "not cleared before a draw: {past:?}");
                        found[1] += 1;
                    } else {
                        n.ours = Some(Vec::new());
                    }
                }
                n.count += f.counted;
                if f.writes {
                    [&mut n.titles, &mut n.ours].into_iter().flatten().for_each(|drew| drew.push(past.len()));
                }
                if zero.still(n.count != 0) {
                    assert_eq!(n.titles, Some(Vec::new()), "not looked through: {past:?}");
                    found[0] += 1;
                } else {
                    assert_eq!(n.ours, n.titles, "looked through: {past:?}");
                }
                n.zero = (zero.texture.into_inner(), zero.entries.into_inner(), zero.kept.into_inner());
                go(&n, left - 1, frames, past, found);
                past.pop();
            }
        }

        #[test]
        fn what_is_left_out_would_have_done_nothing() {
            let start = Now { zero: (0, 0, 0), texture: A, count: 0, titles: None, ours: None };
            let mut found = [0; 2];
            go(&start, 4, &frames(), &mut Vec::new(), &mut found);
            assert!(found.iter().all(|&n| n > 10_000), "{found:?}");
        }
    }

    mod run {
        use super::*;
        use crate::engine::title_code::image::Image;
        use std::sync::Mutex;
        use std::sync::atomic::Ordering::SeqCst;

        /// (What the hooks know is the whole program's.)
        static ONE: Mutex<()> = Mutex::new(());

        /// The frame that is run: what is in the set, and what the pass draws. `CLEAR_AT`: the code round the clear.
        static DRAWS: AtomicU32 = AtomicU32::new(0);
        static CLEAR_AT: AtomicUsize = AtomicUsize::new(0);
        static BEGIN_AT: AtomicUsize = AtomicUsize::new(0);
        static TARGET: AtomicUsize = AtomicUsize::new(0);
        /// What the title's functions were called with, and how often the target was looked through.
        static CLEARED: Mutex<Vec<[usize; 7]>> = Mutex::new(Vec::new());
        static LOOKED: AtomicU32 = AtomicU32::new(0);

        fn word(rva: usize) -> &'static AtomicU32 {
            // SAFETY: the test's image, which lives while a frame runs.
            unsafe { AtomicU32::from_ptr((BASE.load(SeqCst) + rva) as *mut u32) }
        }

        /// The title's pass, as far as it matters: it begins, binds and clears, and draws.
        extern "system" fn title_pass() {
            let targets = [TARGET.load(SeqCst)];
            // SAFETY: the code round the two calls, for these signatures.
            unsafe {
                std::mem::transmute::<usize, extern "system" fn()>(BEGIN_AT.load(SeqCst))();
                let clear: extern "system" fn(usize, u32, *const usize, usize) -> usize = std::mem::transmute(CLEAR_AT.load(SeqCst));
                assert_eq!(clear(11, 1, targets.as_ptr(), 13), 77);
            }
            word(DRAWN[1]).fetch_add(DRAWS.load(SeqCst), SeqCst);
        }
        extern "system" fn title_begin() {
            DRAWN.iter().for_each(|&count| word(count).store(0, SeqCst));
        }
        extern "system" fn title_clear(a: usize, b: u32, c: *const usize, d: usize, e: u8, f: u8, g: u8) -> usize {
            // SAFETY: the pass' array.
            CLEARED.lock().unwrap().push([a, b as usize, unsafe { c.read() }, d, e.into(), f.into(), g.into()]);
            77
        }
        extern "system" fn title_width(screen: usize) -> usize {
            screen + 1
        }
        extern "system" fn title_read() {
            LOOKED.fetch_add(1, SeqCst);
        }

        /// The title's own code of [`SITES`], with stand-ins for what it calls.
        fn image() -> Image {
            let image = Image::new(&SITES);
            for (rva, ours) in [
                (0x335_5630, title_pass as *const () as usize),
                (BEGIN, title_begin as *const () as usize),
                (BIND_AND_CLEAR, title_clear as *const () as usize),
                (WIDTH, title_width as *const () as usize),
                (READ, title_read as *const () as usize),
            ] {
                // jmp [rip]; the address
                let jump: Vec<u8> = [0xFF, 0x25, 0, 0, 0, 0].into_iter().chain((ours as u64).to_le_bytes()).collect();
                image.write(rva, &jump);
            }
            for site in [&BEGINS, &MAKES, &READS] {
                image.write(site.at - 4, &[0x48, 0x83, 0xEC, 0x28]); // sub rsp, 28h
                image.write(site.at + site.bytes.len(), &[0x48, 0x83, 0xC4, 0x28, 0xC3]); // add rsp, 28h; ret
            }
            // sub rsp, 48h; mov byte ptr [rsp+28h], 0
            image.write(CLEARS.at - 9, &[0x48, 0x83, 0xEC, 0x48, 0xC6, 0x44, 0x24, 0x28, 0]);
            image.write(CLEARS.at + CLEARS.bytes.len(), &[0x48, 0x83, 0xC4, 0x48, 0xC3]); // add rsp, 48h; ret
            image.write(ENTRIES, &[0; 4]);
            image.write(DRAWN[0], &[0; 8]);
            image
        }

        #[test]
        fn the_titles_code_runs_as_before_but_for_what_is_left_out() {
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            let image = image();
            BEGIN_AT.store(image.base + BEGINS.at - 4, SeqCst);
            CLEAR_AT.store(image.base + CLEARS.at - 9, SeqCst);
            BASE.store(image.base, SeqCst);
            let target = [0usize, A];
            TARGET.store(target.as_ptr() as usize, SeqCst);
            // Whether a frame's target was cleared, and looked through.
            let frame = |entries: u32, draws: u32| {
                word(ENTRIES).store(entries, SeqCst);
                DRAWS.store(draws, SeqCst);
                let looked = LOOKED.load(SeqCst);
                // SAFETY: the code round the two calls: the pass, and what looks its target through.
                unsafe { std::mem::transmute::<usize, extern "system" fn()>(image.base + READS.at - 4)() };
                let called = std::mem::take(&mut *CLEARED.lock().unwrap());
                let [[11, 1, of, 13, colours, 0, 1]] = called[..] else { panic!("{called:?}") };
                assert_eq!(of, TARGET.load(SeqCst));
                (colours == 1, LOOKED.load(SeqCst) != looked)
            };
            for _ in 0..3 {
                assert_eq!(frame(0, 0), (true, true), "as the title has it");
            }

            // SAFETY: the code of the test's own image, which nothing runs now.
            unsafe { place(image.base) }.unwrap();
            assert_eq!(frame(0, 0), (true, false), "the first clear");
            assert_eq!(frame(0, 0), (false, false));
            assert_eq!(frame(2, 0), (true, true), "something in the set");
            assert_eq!(frame(2, 5), (true, true));
            assert_eq!(frame(0, 0), (true, false), "what was drawn goes");
            assert_eq!(frame(0, 0), (false, false));
            assert_eq!(frame(0, 1), (false, true), "drawn from an empty set");
            assert_eq!(frame(0, 0), (true, false));
            // SAFETY: the code round the call where the target is made.
            let made = unsafe { std::mem::transmute::<usize, extern "system" fn(usize) -> usize>(image.base + MAKES.at - 4) }(41);
            assert_eq!(made, 42);
            assert_eq!(frame(0, 0), (true, false), "made anew");
            assert_eq!(frame(0, 0), (false, false));
            TARGET.store(0, SeqCst);
            for _ in 0..2 {
                assert_eq!(frame(0, 0), (true, true), "there is no target");
            }
            assert_eq!([&ASKED, &LEFT_OUT, &KEPT].map(|n| n.load(SeqCst)), [12, 7, 4]);
            ZERO.forget();
        }

        #[test]
        fn other_code_is_left_as_it_is() {
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            Image::new(&SITES).refuses_other_code(&SITES, place);
        }

        #[test]
        #[ignore = "requires LARP_TEST_TITLE_EXE, the shipped title executable"]
        fn the_shipped_title_has_every_site() {
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            let path = std::env::var_os("LARP_TEST_TITLE_EXE").expect("LARP_TEST_TITLE_EXE names the shipped executable");
            let file = std::fs::read(path).unwrap();
            assert_eq!(blake3::hash(&file).to_hex().as_str(), crate::title::BUILD);
            let info = larp_pe::ImageInfo::parse(&file).unwrap();
            let shipped = |at: usize, len: usize| {
                let section = info.sections.iter().find(|s| (s.rva as usize..(s.rva + s.file_size) as usize).contains(&at)).unwrap();
                let from = section.file_offset as usize + at - section.rva as usize;
                &file[from..from + len]
            };
            let image = Image::new(&[]);
            for site in SITES {
                assert_eq!(shipped(site.at, site.bytes.len()), site.bytes, "+{:#x}", site.at);
                image.write(site.at, shipped(site.at, site.bytes.len()));
            }
            // SAFETY: the code of the test's own image, which nothing runs.
            unsafe { place(image.base) }.unwrap();
            // Four calls go elsewhere now, and nothing else is another.
            let calls = [BEGINS.at, CLEARS_AT, MAKES.at, READS_AT];
            for site in SITES {
                let now = image.read(site.at, site.bytes.len());
                let changed = |n: usize| calls.iter().any(|&call| (call + 1..call + 5).contains(&(site.at + n)));
                assert!((0..now.len()).all(|n| changed(n) || now[n] == site.bytes[n]), "+{:#x}", site.at);
            }
            assert!(calls.iter().all(|&call| image.read(call, 5) != shipped(call, 5)));
        }
    }
}
