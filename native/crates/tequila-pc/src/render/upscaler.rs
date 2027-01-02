//! Who makes the engine's picture as large as the screen, and how large the engine draws for it: what the player chose, changed while the game runs.
//!
//! The engine asks which upscaler it has and how large to draw at its start and whenever it makes its targets anew (its frame reset). So what is
//! wished ([`ask`], [`ask_part`]) counts from the moment the reset sets its sizes ([`resetting`]): every size it reads is a new one, and none before.
//! A reset is asked for the way the engine's own settings do it, by a byte, and on the thread that begins the engine's frames ([`frame_begins`]): the
//! engine looks at that byte twice at a frame's end, and a reset it only finds the second time runs beside the making of the next frame, which then
//! holds what the reset let go of. The upscaler itself is told anew by every reset, so a change of it is only a context of another kind
//! ([`super::dlss`]). All from Darner's `dlss.rs` (GPL-3.0-or-later).
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicUsize, Ordering::*};
use std::time::{Duration, Instant};

use larp_game::hooks::Hooks;

/// Who does it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Who {
    /// The engine's own temporal resolve. Explicit Off draws at output size.
    Own,
    Dlss,
    Fsr,
    /// Never chosen for the player: Intel's library is loaded only for somebody who asks for it.
    Xess,
    /// Apex Neural Rendering, experimental and never chosen for the player, who puts the library there ([`super::anr`]).
    Anr,
}

impl Who {
    /// Whether it is to be had.
    pub(super) fn there(self) -> bool {
        match self {
            Who::Own => true,
            Who::Dlss => super::dlss::there(),
            Who::Fsr => super::fsr::there(),
            Who::Xess => super::xess::there(),
            Who::Anr => super::anr::there(),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Who::Own => "the engine's own",
            Who::Dlss => "DLSS",
            Who::Fsr => "FSR",
            Who::Xess => "XeSS",
            Who::Anr => "ANR",
        }
    }
}

/// Those of ours, the best first.
const OURS: [Who; 2] = [Who::Dlss, Who::Fsr];

/// Whether there is one of ours at all.
pub(super) fn any() -> bool {
    OURS.into_iter().any(Who::there) || asked().who != Who::Own || wants_anr() && super::anr::may_come()
}

/// The player chose ANR, which may not be ready yet.
pub(crate) fn wants_anr() -> bool {
    ASKED.load(Relaxed) == ANR
}

/// Whether the player has put ANR where it is looked for, and it did not fail in this run.
pub(crate) fn anr_may_come() -> bool {
    super::anr::may_come()
}

/// How ANR stands, for the menu.
pub(crate) fn anr_stands() -> String {
    super::anr::stands()
}

/// An upscaler and how much of the output's width and height is drawn for it (bits of a float).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Choice {
    who: Who,
    part: u32,
    /// FSR 3.1 in the place of the version AMD's library picks. Only ever with FSR.
    three: bool,
}

/// How much is drawn if nothing is said.
const PART: f32 = 2.0 / 3.0;
const NOTHING: u32 = u32::MAX;
const ANR: u32 = 4;
/// The number of the choice in the settings.
static ASKED: AtomicU32 = AtomicU32::new(NOTHING);
static ASKED_PART: AtomicU32 = AtomicU32::new(PART.to_bits());
/// What the engine was told; nothing before it asks.
static TAKEN: Mutex<Option<Choice>> = Mutex::new(None);

/// Whether what the engine was told leaves DLSS out, and whether it is ANR that does. Ray Reconstruction asks for every draw, so this is beside
/// [`TAKEN`], without its lock.
struct LeftOut(AtomicU8);

impl LeftOut {
    /// Before the engine has asked, nobody is left out.
    const fn new() -> Self {
        Self(AtomicU8::new(0))
    }

    fn told(&self, who: Who) {
        self.0.store(match who { Who::Dlss => 0, Who::Anr => 2, _ => 1 }, Relaxed);
    }

    fn dlss_stands_in(&self) {
        self.0.store(0, Relaxed);
    }

    fn may_be_dlss(&self) -> bool {
        self.0.load(Relaxed) == 0
    }

    fn by_anr(&self) -> bool {
        self.0.load(Relaxed) == 2
    }
}

static DLSS_LEFT_OUT: LeftOut = LeftOut::new();

/// Whether DLSS may make the picture: it was chosen, it stands in, or the engine has not asked yet.
#[inline]
pub(super) fn may_be_dlss() -> bool {
    DLSS_LEFT_OUT.may_be_dlss()
}

/// Whether ANR makes the picture.
#[inline]
pub(super) fn by_anr() -> bool {
    DLSS_LEFT_OUT.by_anr()
}

/// DLSS makes the picture after all: the context of the chosen one could not be made.
pub(super) fn dlss_stands_in() {
    DLSS_LEFT_OUT.dlss_stands_in();
}

/// An upscaler by its number in the settings (none: the best there is).
pub(crate) fn ask(which: Option<u32>) {
    ASKED.store(which.unwrap_or(NOTHING), Relaxed);
}

pub(crate) fn ask_part(part: Option<f64>) {
    ASKED_PART.store((part.unwrap_or(f64::from(PART)).clamp(0.2, 1.0) as f32).to_bits(), Relaxed);
}

/// Who that number means: one that is not to be had leaves the engine's own. Only ANR takes a while to get ready, and until then the best of the others
/// does it.
fn meant(which: u32, there: impl Fn(Who) -> bool) -> Who {
    let one = match which {
        NOTHING => OURS.into_iter().find(|&w| there(w)),
        1 => Some(Who::Dlss),
        2 => Some(Who::Fsr),
        3 => Some(Who::Xess),
        ANR => std::iter::once(Who::Anr).chain(OURS).find(|&w| there(w)),
        _ => None,
    };
    one.filter(|&w| there(w)).unwrap_or(Who::Own)
}

/// FSR or XeSS as the one the engine was told last (0: another), beside [`TAKEN`], which is locked while some ask.
static STAYS: AtomicU8 = AtomicU8::new(0);

fn told_engine(who: Who) {
    DLSS_LEFT_OUT.told(who);
    STAYS.store(match who { Who::Fsr => 2, Who::Xess => 3, _ => 0 }, Relaxed);
}

/// While ANR gets ready the one that makes the pictures goes on, rather than a third for a second.
fn until_ready(which: u32, who: Who, stays: u8, comes: bool) -> Who {
    match stays {
        2 if which == ANR && who != Who::Anr && comes => Who::Fsr,
        3 if which == ANR && who != Who::Anr && comes => Who::Xess,
        _ => who,
    }
}

fn asked() -> Choice {
    let which = ASKED.load(Relaxed);
    let who = until_ready(which, meant(which, Who::there), STAYS.load(Relaxed), which == ANR && super::anr::may_come());
    let who = super::raw::held_by(who);
    let part = if who == Who::Own { super::true_native::part(which) } else { ASKED_PART.load(Relaxed) };
    Choice { who, part, three: who == Who::Fsr && super::fsr::asked_3_1() }
}

/// Who does it if it goes as the player wishes.
pub(super) fn wish() -> Who {
    asked().who
}

/// How much of the output's width is drawn if it goes as the player wishes; none: the engine's own upscaler has the say.
pub(crate) fn part() -> Option<f32> {
    let wish = asked();
    (wish.who != Who::Own).then(|| f32::from_bits(wish.part))
}

/// The same of what the engine was told last, which is what it draws ([`frame_begins`] has it told anew a moment after the player's wish): the size it
/// got by the size of the output, once it has asked. (Whole tiles, the bound for very wide pictures and Series S make that another than the wish.)
pub(super) fn drawn_part() -> Option<f32> {
    let now = (*held(&TAKEN)).unwrap_or_else(asked);
    let told = Some(DRAWN.load(Relaxed)).filter(|&bits| bits != 0);
    (now.who != Who::Own).then(|| f32::from_bits(told.unwrap_or(now.part)))
}

/// Streaming also needs the render fraction when the title uses its own temporal upscaler.
pub(crate) fn streaming_part() -> f32 {
    let Some(now) = *held(&TAKEN) else { return 1.0 };
    let drawn = DRAWN.load(Relaxed);
    f32::from_bits(if drawn == 0 || now.who == Who::Own { now.part } else { drawn })
}

/// The part of the output's width the engine was told to draw, the bits of it (0: it has not asked since the last reset).
static DRAWN: AtomicU32 = AtomicU32::new(0);

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}{}, the engine draws {:.3} of the output's width and height", self.who.name(), if self.three { " 3.1" } else { "" }, f32::from_bits(self.part))
    }
}

fn held<T>(lock: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

fn taken() -> Choice {
    *held(&TAKEN).get_or_insert_with(|| {
        let choice = asked();
        told_engine(choice.who);
        choice
    })
}

/// How much of the output's width and height the engine draws for its own upscaler, as the bits of a number.
pub(crate) fn own_part() -> u32 {
    let taken = taken();
    if taken.who == Who::Own { taken.part } else { crate::scale::wished() }
}

/// Whether FSR is to be 3.1 now.
pub(super) fn fsr_3_1() -> bool {
    taken().three
}

/// For the menu: which version of FSR works, and whether that is the one that was asked for.
pub(crate) fn fsr_status() -> String {
    let Some(now) = (*held(&TAKEN)).filter(|now| now.who == Who::Fsr) else { return String::new() };
    super::fsr::version().map(|version| said_of_fsr(&version, now.three)).unwrap_or_default()
}

fn said_of_fsr(version: &str, three: bool) -> String {
    let not = if three && !version.starts_with("3.1") { " FSR 3.1 is not to be had here." } else { "" };
    format!("Runs now: FSR {version}.{not}")
}

/// Who does it now.
pub(crate) fn who() -> Who {
    taken().who
}

/// Which one in the place of the engine's own it has, and the size it draws in for a picture so large (none: its own, or nobody has asked yet).
pub(super) fn draws_for([width, height]: [u32; 2]) -> Option<(&'static str, [u32; 2])> {
    let Choice { who, part, .. } = (*held(&TAKEN)).filter(|taken| taken.who != Who::Own)?;
    Some((who.name(), drawn(who, [width, height].map(|n| n as i32), f32::from_bits(part)).map(|n| n as u32)))
}

/// How long a wish stands before a reset is asked for: the card holds all the old targets until it is through with them, and somebody who goes
/// through the menu's list means the last one.
const SETTLES: Duration = Duration::from_millis(1200);
/// With so much given up for want of room the engine does not make everything anew.
const GIVEN_UP: u64 = 512 << 20;

/// Whether `wish` has stood long enough; `since`: what stood, and from when.
fn settled(since: &mut Option<(Choice, Instant)>, wish: Choice, now: Instant) -> bool {
    match *since {
        Some((was, at)) if was == wish => now.saturating_duration_since(at) >= SETTLES,
        _ => {
            *since = Some((wish, now));
            false
        }
    }
}

/// The byte that asks for a reset, as an address.
static REQUEST: AtomicUsize = AtomicUsize::new(0);

/// The engine's thread for drawing begins a frame. (Called by [`super::reflex`], which takes the place of the function for that.)
pub(crate) fn frame_begins() {
    super::flush::frame();
    static SINCE: Mutex<Option<(Choice, Instant)>> = Mutex::new(None);
    let request = REQUEST.load(Relaxed);
    let Some(taken) = *held(&TAKEN) else { return };
    let (wish, mut since) = (asked(), held(&SINCE));
    let pt_reset = super::pt::needs_reset() || super::flush::wants_reset();
    if (wish == taken && !pt_reset) || request == 0 {
        *since = None;
        return;
    }
    // (Before the world is there the engine has not made all that a reset calls.)
    if settled(&mut since, wish, Instant::now()) && super::frames::world_drawn() && super::pictures_given_up() < GIVEN_UP {
        // SAFETY: a byte of the engine's, which its own code sets to 1 for this.
        unsafe { (request as *mut u8).write_volatile(1) };
    }
}

// The engine's functions this takes the place of.
static PICK: AtomicUsize = AtomicUsize::new(0);
static SIZE: AtomicUsize = AtomicUsize::new(0);
static RESET: AtomicUsize = AtomicUsize::new(0);
/// What the device can do, as an address of the engine's.
static ABLE: AtomicUsize = AtomicUsize::new(0);

/// Which upscaler the engine is told: 7, whose calls come to us, or its own (6). Its program for 7 is only the console's.
fn told(picked: u32, able: u8, ours: bool) -> u32 {
    match picked {
        6 if ours && able & 0x40 != 0 => 7,
        7 if !ours => 6,
        other => other,
    }
}

extern "system" fn pick() -> u32 {
    // SAFETY: the function whose place this took.
    let engine: extern "system" fn() -> u32 = unsafe { std::mem::transmute(PICK.load(Acquire)) };
    let picked = engine();
    // SAFETY: a byte of the engine's, which its function has just filled.
    let able = unsafe { (ABLE.load(Relaxed) as *const u8).read_volatile() };
    told(picked, able, who() != Who::Own)
}

/// The engine lights its picture in squares of so many pixels, and only full ones: 3440x1440 at 0.58 was 1995x835 once, and wrong at its edges.
const GRID: i32 = 16;
/// It counts so many of them in a row. Beyond pixel 4096 nothing is lit: at 5120 the right side had no lamps.
const SQUARES: i32 = 256;
pub(super) const LIT_LIMIT: i32 = SQUARES * GRID;

/// With the settings of the smaller console (`LARP_CONSOLE=series-s`) the engine draws as much as is shown, or nearly, for DLAA, FSR Native AA and ANR at full
/// scale, and only for these outputs; else two thirds.
const WHOLE: [[i32; 2]; 7] = [[1280, 720], [1280, 800], [1664, 936], [1680, 1050], [1920, 1080], [1920, 1200], [2560, 1440]];

fn small() -> bool {
    static SMALL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SMALL.get_or_init(|| std::env::var("LARP_CONSOLE").is_ok_and(|which| which.trim().eq_ignore_ascii_case("series-s")))
}

/// Those that smooth the edges of a picture drawn as large as it is shown, whatever that is.
fn at_full_size(who: Who) -> bool {
    matches!(who, Who::Dlss | Who::Anr | Who::Fsr)
}

fn for_console(small: bool, who: Who, output: [i32; 2], part: f32) -> f32 {
    let whole = part == 1.0 && at_full_size(who) && WHOLE.contains(&output);
    if small && part >= 0.98 && !whole { PART } else { part }
}

/// How large the engine draws for an output so large. (All of it from Tequila's `dlss.rs`, the most that is lit after larp-more-better v0.6.3.)
fn drawn(who: Who, output: [i32; 2], part: f32) -> [i32; 2] {
    drawn_for_console(small(), who, output, part)
}

fn drawn_for_console(series_s: bool, who: Who, output: [i32; 2], part: f32) -> [i32; 2] {
    let part = for_console(series_s, who, output, part);
    // One part for both sides, so that the picture keeps its shape.
    let part = part.min(LIT_LIMIT as f32 / output[0].max(output[1]).max(1) as f32);
    // Native AA takes the output as it is, including 1080 lines.
    let unit = if at_full_size(who) && part == 1.0 { 1 } else { GRID };
    output.map(|n| ((f64::from(n) * f64::from(part) / f64::from(unit)).round() as i32).min(n / unit).max(1) * unit)
}

extern "system" fn size(fsr: usize, width: *mut i32, height: *mut i32, of_width: i32, of_height: i32) -> i32 {
    // SAFETY: the function whose place this took, called as it was.
    let engine: extern "system" fn(usize, *mut i32, *mut i32, i32, i32) -> i32 = unsafe { std::mem::transmute(SIZE.load(Acquire)) };
    let said = engine(fsr, width, height, of_width, of_height);
    let Choice { who, part, .. } = taken();
    if who == Who::Own {
        return said;
    }
    let part = f32::from_bits(part);
    let [w, h] = drawn(who, [of_width, of_height], part);
    if of_width > 0 && w > 0 {
        DRAWN.store((w as f32 / of_width as f32).to_bits(), Relaxed);
    }
    // SAFETY: the two answers the engine's function has just written.
    unsafe {
        width.write(w);
        height.write(h);
    }
    h
}

/// The engine's reset is about to set its sizes: what is wished counts from here on.
extern "system" fn resetting() {
    super::flush::resets();
    let wish = asked();
    let was = held(&TAKEN).replace(wish);
    told_engine(wish.who);
    super::rr::sync_glass_rays();
    if was != Some(wish) {
        DRAWN.store(0, Relaxed);
        tracing::info!("upscaler: from now on {wish}");
        if wish.who == Who::Anr || was.is_some_and(|was| was.who == Who::Anr) || super::generate::wants_anr() {
            super::limit::remakes();
        }
        if wish.who != Who::Anr {
            super::anr::rests();
        }
    }
    if super::pt::watching() {
        super::pt::on_frame_reset(wish.who == Who::Dlss && super::rr::on());
    }
    // SAFETY: the function whose place this took; it takes nothing and answers nothing.
    let engine: extern "system" fn() = unsafe { std::mem::transmute(RESET.load(Acquire)) };
    engine();
}

/// Gets those of ours ready that are to be had, and has the engine ask us. `kept`: its own stays whatever is chosen, and nothing of others' is loaded.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub unsafe fn install(base: usize, hooks: &'static Hooks, kept: bool) -> Result<(), String> {
    let mode = hooks.upscaler_mode.as_ref().ok_or("the engine: the choice of the upscaler is not in the table for this build")?;
    if !kept && let Some(card) = super::card::get() {
        // (It sets NGX up, which goes by the first who does: it has to be before anybody else.)
        super::streamline::init(&card.device);
        super::dlss::install(&card.device);
        super::fsr::install(&card.device);
        // (On a thread of its own, behind the others. It is chosen by now, or by [`ask`] later.)
        if wants_anr() || super::generate::wants_anr() {
            super::anr::begin();
        }
    }
    super::generate::camera_is(base, hooks);
    ABLE.store(base + mode.caps, Relaxed);
    for (f, ours, original, what) in [
        (&mode.render_size, size as *const () as usize, &SIZE, "the size drawn for an upscaler"),
        (&mode.pick, pick as *const () as usize, &PICK, "the choice of the upscaler"),
    ] {
        // SAFETY: by contract; the bytes are compared.
        unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, ours, original) }.map_err(|e| format!("the engine: {what} at +{:#x}: {e}", f.rva))?;
    }
    // SAFETY: scale::install has run, and no title thread has started.
    unsafe { super::true_native::install(base) };
    tracing::info!("upscaler: {}", asked());
    // SAFETY: by contract.
    unsafe { super::rr::filters_off(base) };
    // (Without this a choice counts at the next start.)
    // SAFETY: by contract; the bytes are compared.
    match unsafe { larp_loader::detour(base + mode.reset_sizes.rva, mode.reset_sizes.entry, mode.reset_sizes.rip_relative, resetting as *const () as usize, &RESET) } {
        Ok(_) => REQUEST.store(base + mode.reset_request, Relaxed),
        Err(e) => tracing::warn!("upscaler: a change counts at the next start only: the engine's reset at +{:#x}: {e}", mode.reset_sizes.rva),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dlss_is_left_out_only_while_another_makes_the_picture() {
        let left = LeftOut::new();
        assert!(left.may_be_dlss(), "nothing was told yet");
        for who in [Who::Own, Who::Fsr, Who::Xess, Who::Anr] {
            left.told(who);
            assert!(!left.may_be_dlss(), "{who:?}");
            assert_eq!(left.by_anr(), who == Who::Anr);
            left.told(Who::Dlss);
            assert!(left.may_be_dlss() && !left.by_anr(), "back from {who:?}");
        }
        // FSR's context could not be made: DLSS does it until the next reset tells otherwise.
        left.told(Who::Fsr);
        left.dlss_stands_in();
        assert!(left.may_be_dlss());
        left.told(Who::Fsr);
        assert!(!left.may_be_dlss());
    }

    #[test]
    fn sizes_are_in_full_squares_and_never_more_than_the_output_or_what_can_be_lit() {
        let two_thirds = 2.0 / 3.0;
        assert_eq!([Who::Dlss, Who::Anr, Who::Fsr].map(|who| drawn(who, [1920, 1080], 1.0)), [[1920, 1080]; 3]);
        assert_eq!(drawn(Who::Dlss, [3840, 2160], two_thirds), [2560, 1440]);
        assert_eq!(drawn(Who::Dlss, [3840, 2160], 0.77), [2960, 1664]);
        assert_eq!(drawn(Who::Dlss, [3440, 1440], 0.58), [2000, 832]);
        assert_eq!(drawn(Who::Dlss, [5120, 1440], 1.0), [4096, 1152]);
        assert_eq!(drawn(Who::Dlss, [4, 4], 0.5), [16, 16]);
    }

    #[test]
    fn the_smaller_console_draws_the_whole_picture_only_for_some() {
        let dlss = |small, output, part| for_console(small, Who::Dlss, output, part);
        assert_eq!([dlss(true, [2560, 1440], 1.0), dlss(true, [3840, 2160], 1.0), dlss(true, [2560, 1440], 0.99), dlss(true, [2560, 1440], 0.77)], [1.0, PART, PART, 0.77]);
        assert_eq!([for_console(true, Who::Fsr, [2560, 1440], 1.0), dlss(false, [3840, 2160], 1.0)], [1.0, 1.0]);
    }

    #[test]
    fn fsr_native_is_full_size_and_quality_is_unchanged() {
        for small in [true, false] {
            for size in WHOLE {
                assert_eq!(drawn_for_console(small, Who::Fsr, size, 1.0), size);
            }
            assert_eq!(drawn_for_console(small, Who::Fsr, [2560, 1440], PART), [1712, 960]);
            assert_eq!(drawn_for_console(small, Who::Fsr, [2560, 1440], 0.77), [1968, 1104]);
        }
        assert_eq!(for_console(true, Who::Fsr, [3840, 2160], 1.0), PART);
        assert_eq!(for_console(true, Who::Xess, [2560, 1440], 1.0), PART);
    }

    #[test]
    fn a_program_of_the_consoles_is_never_chosen() {
        assert_eq!([7, 6, 2].map(|picked| told(picked, 0x40, false)), [6, 6, 2]);
        assert_eq!([7, 6, 2].map(|picked| told(picked, 0x40, true)), [7, 7, 2]);
        assert_eq!(told(6, 0, true), 6);
    }

    #[test]
    fn one_that_is_not_to_be_had_leaves_the_engine_s_own() {
        let all = [NOTHING, 0, 1, 2, 3];
        assert_eq!(all.map(|n| meant(n, |_| true)), [Who::Dlss, Who::Own, Who::Dlss, Who::Fsr, Who::Xess]);
        assert_eq!(meant(NOTHING, |w| w == Who::Xess), Who::Own);
        assert_eq!(all.map(|n| meant(n, |w| w == Who::Fsr)), [Who::Fsr, Who::Own, Who::Own, Who::Fsr, Who::Own]);
        assert_eq!(all.map(|n| meant(n, |_| false)), [Who::Own; 5]);
    }

    #[test]
    fn the_version_of_fsr_is_a_wish_of_its_own() {
        let fsr = |three| Choice { who: Who::Fsr, part: PART.to_bits(), three };
        // (Another choice than the one taken is what a reset is asked for.)
        assert_ne!(fsr(true), fsr(false));
        assert!(fsr(true).to_string().starts_with("FSR 3.1, the engine draws 0.667"));
        assert!(fsr(false).to_string().starts_with("FSR, the engine draws 0.667"));
        assert_eq!(said_of_fsr("3.1.5", true), "Runs now: FSR 3.1.5.");
        assert_eq!(said_of_fsr("4.1.0", false), "Runs now: FSR 4.1.0.");
        assert_eq!(said_of_fsr("4.1.0", true), "Runs now: FSR 4.1.0. FSR 3.1 is not to be had here.");
    }

    #[test]
    fn until_anr_is_ready_the_best_of_the_others_does_it() {
        assert_eq!(meant(ANR, |_| true), Who::Anr);
        assert_eq!(meant(ANR, |w| w != Who::Anr), Who::Dlss);
        assert_eq!(meant(ANR, |w| matches!(w, Who::Fsr | Who::Xess)), Who::Fsr);
        assert_eq!(meant(ANR, |w| w == Who::Xess), Who::Own);
        // The one at work goes on until it is ready, and no longer; nor if it does not come.
        assert_eq!([0, 2, 3].map(|stays| until_ready(ANR, Who::Dlss, stays, true)), [Who::Dlss, Who::Fsr, Who::Xess]);
        assert_eq!([0, 2, 3].map(|stays| until_ready(ANR, Who::Anr, stays, true)), [Who::Anr; 3]);
        assert_eq!([until_ready(ANR, Who::Dlss, 3, false), until_ready(1, Who::Dlss, 3, true)], [Who::Dlss; 2]);
        // (Nobody gets it who did not choose it.)
        assert_eq!([NOTHING, 0, 1, 2, 3].map(|n| meant(n, |w| w == Who::Anr)), [Who::Own; 5]);
    }

    #[test]
    fn a_wish_has_to_stand_for_a_while() {
        let [one, other] = [1.0f32, 0.5].map(|part| Choice { who: Who::Dlss, part: part.to_bits(), three: false });
        let (mut since, start) = (None, Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        let steps = [(one, 0), (one, 1199), (other, 1200), (other, 2300), (other, 2400), (one, 2500)];
        assert_eq!(steps.map(|(wish, ms)| settled(&mut since, wish, at(ms))), [false, false, false, false, true, false]);
    }
}
