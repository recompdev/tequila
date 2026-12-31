//! How far things are drawn.
//!
//! The engine has the distance of its objects' detail in its settings and a second time as a scale of the world's. It copies the one to the other
//! whenever it makes settings current, and sets the scale to one when its levels of detail start, whatever the settings say. So the setting alone
//! may move the grass and nothing else: the scale is put back as soon as the engine has started it ([`START`]), and looked at again in every frame
//! of the world's. (With the frames alone the world was read in and first drawn at the engine's own distance, and jumped to the player's then.)
//!
//! From Tequila (`crates/larp-hle/src/settings.rs`, `hold_lod_scale`), as larp-more-better v0.8.1 holds it (GPL-3.0-or-later). The scale at the
//! start of the levels of detail is from VK v0.9.1 (`lod_initialized`, GPL-3.0-or-later), which has it from ToLIManl (VIctory-Hydra).
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};

use larp_game::hooks::{Function, Hooks};

/// Whether opt-in frame-rate adaptive draw distance is enabled (`LARP_AUTO_DRAW=1` or `PROSECCO_AUTO_DRAW=1`, off by default).
fn auto_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        ["LARP_AUTO_DRAW", "PROSECCO_AUTO_DRAW"]
            .into_iter()
            .any(|name| std::env::var(name).is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")))
    })
}

/// What starts the engine's levels of detail: it takes nothing, and puts one into four numbers, the first of which is the scale.
/// `sub rsp, 28h; vbroadcastss xmm0, [1.0]`.
const START: Function = Function { rva: 0x1DF_5040, entry: &[0x48, 0x83, 0xEC, 0x28, 0xC4, 0xE2, 0x79, 0x18, 0x05, 0x8B, 0x1E, 0x1D, 0x04], rip_relative: &[9] };
/// ... left alone with `0`: the scale is the player's from the first frame of the world's on.
const AT_START: &str = "LARP_DRAW_DISTANCE_AT_START";

/// The scale, and what is wanted of it.
struct Scale {
    /// Where the engine has it (nought: not known).
    at: AtomicUsize,
    /// The player's chosen scale (an `f32`'s bits; nought: the engine's own).
    player: AtomicU32,
    /// Dynamic percentage (`50..=100`, `u32::MAX` when inactive) from [`Auto`].
    auto_percent: AtomicU32,
    /// The effective one that is wanted (an `f32`'s bits; nought: the engine's own).
    wanted: AtomicU32,
    /// The one we put there last, and the engine's own it stands for. (The engine starts it on another thread than the one that shows frames.)
    held: Mutex<(u32, u32)>,
}

static SCALE: Scale = Scale::new();
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// The player's distance of the objects' detail; none: the engine's own.
pub(crate) fn set(scale: Option<f64>) {
    SCALE.set(scale);
}

/// Opt-in frame-rate adaptive draw distance (`LARP_AUTO_DRAW=1` or `PROSECCO_AUTO_DRAW=1`, off by default),
/// ported from Prosecco v6.5 `overlay::autodraw` (GPL-3.0-or-later).
struct Auto {
    percent: u32,
    recent: [f64; 3],
    seen: usize,
    calm: u32,
    wait: u32,
    since_up: u32,
    since_down: u32,
    settle: u32,
    away: u32,
}

impl Auto {
    const FLOOR: u32 = 50;
    const LOW: f64 = 26.0;
    const HIGH: f64 = 33.0;
    const DOWN_STEP: u32 = 10;
    const UP_STEP: u32 = 5;
    const WAIT: u32 = 2;
    const WAIT_MOST: u32 = 16;
    const REGRET: u32 = 4;
    const FORGIVEN: u32 = 24;
    const SETTLE: u32 = 4;

    const fn new() -> Self {
        Self { percent: 100, recent: [0.0; 3], seen: 0, calm: 0, wait: Self::WAIT, since_up: u32::MAX, since_down: 0, settle: Self::SETTLE, away: 0 }
    }

    fn elsewhere(&mut self) {
        self.away = self.away.saturating_add(1);
        if self.away >= 1 {
            (self.settle, self.seen, self.calm) = (Self::SETTLE, 0, 0);
        }
    }

    fn window(&mut self, fps: f64, cap: u32) -> Option<u32> {
        let at = self.percent.clamp(Self::FLOOR, 100);
        self.percent = at;
        self.since_up = self.since_up.saturating_add(1);
        self.since_down = self.since_down.saturating_add(1);
        self.away = 0;
        if self.settle > 0 {
            self.settle -= 1;
            return None;
        }
        if self.since_down >= Self::FORGIVEN {
            self.wait = Self::WAIT;
        }
        self.recent.rotate_left(1);
        self.recent[2] = fps;
        self.seen += 1;
        if self.seen < self.recent.len() {
            return None;
        }
        let mut sorted = self.recent;
        sorted.sort_by(f64::total_cmp);
        let median = sorted[1];
        let (mut low, mut high) = (Self::LOW, Self::HIGH);
        if cap > 0 && f64::from(cap) <= Self::HIGH {
            high = f64::from(cap) - 0.7;
            low = low.min(f64::from(cap) - 2.0);
        }
        if median < low && fps < low {
            self.calm = 0;
            if at == Self::FLOOR {
                return None;
            }
            if self.since_up <= Self::REGRET {
                self.wait = (self.wait * 2).min(Self::WAIT_MOST);
            }
            (self.since_down, self.seen) = (0, 0);
            self.percent = at.saturating_sub(Self::DOWN_STEP).max(Self::FLOOR);
            return Some(self.percent);
        }
        self.calm = if median >= high { self.calm + 1 } else { 0 };
        if self.calm < self.wait || at == 100 {
            return None;
        }
        (self.calm, self.since_up, self.seen) = (0, 0, 0);
        self.percent = (at + Self::UP_STEP).min(100);
        Some(self.percent)
    }
}

static AUTO: Mutex<Auto> = Mutex::new(Auto::new());

/// Called once per 5-second frame-rate report window from `render::frames::shown()`.
pub(crate) fn observe_rate(fps: f64, draws_per_frame: f64, cap: u32) {
    if !auto_on() || !fps.is_finite() {
        return;
    }
    let mut auto = AUTO.lock().unwrap_or_else(PoisonError::into_inner);
    if draws_per_frame < 1500.0 {
        auto.elsewhere();
        return;
    }
    if let Some(percent) = auto.window(fps, cap) {
        SCALE.auto_percent.store(if percent >= 100 { u32::MAX } else { percent }, Relaxed);
        SCALE.update_wanted();
        tracing::info!(percent, fps = format_args!("{fps:.1}"), draws = draws_per_frame as u64, "the engine: adaptive draw distance (AUTO_DRAW)");
    }
}

/// With `now` there, ours `put` last, `own` the engine's: what to write, if anything, and the engine's own from here on.
fn step(want: u32, now: u32, put: u32, own: u32) -> (Option<u32>, u32) {
    // (What is wanted may be there before we put it: the engine has it from its settings, where it is ours too.)
    let ours = now == put || (now == want && own != 0);
    let own = if now != 0 && !ours { now } else { own };
    if want != 0 {
        ((now != want).then_some(want), own)
    } else {
        ((put != 0 && now == put && own != 0 && own != now).then_some(own), own)
    }
}

impl Scale {
    const fn new() -> Self {
        Self {
            at: AtomicUsize::new(0),
            player: AtomicU32::new(0),
            auto_percent: AtomicU32::new(u32::MAX),
            wanted: AtomicU32::new(0),
            held: Mutex::new((0, 0)),
        }
    }

    fn update_wanted(&self) {
        let pick_bits = self.player.load(Relaxed);
        let auto_pct = self.auto_percent.load(Relaxed);
        if auto_pct >= 100 {
            self.wanted.store(pick_bits, Relaxed);
            return;
        }
        let base = if pick_bits == 0 { 1.0f32 } else { f32::from_bits(pick_bits) };
        let limited = base.min(base * (auto_pct as f32 / 100.0));
        self.wanted.store(limited.to_bits(), Relaxed);
    }

    fn set(&self, scale: Option<f64>) {
        let bits = scale.filter(|v| *v > 0.0).map_or(0, |v| (v as f32).to_bits());
        self.player.store(bits, Relaxed);
        self.update_wanted();
    }

    /// Puts the wanted one there if another stands there.
    fn hold(&self) {
        let at = self.at.load(Acquire);
        if at == 0 {
            return;
        }
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let (want, (put, own)) = (self.wanted.load(Relaxed), *held);
        if want == 0 && put == 0 {
            return;
        }
        // SAFETY: the engine's own aligned number, which it reads and writes whole.
        let scale = unsafe { AtomicU32::from_ptr(at as *mut u32) };
        let now = scale.load(Relaxed);
        let (write, own) = step(want, now, put, own);
        if let Some(back) = write {
            scale.store(back, Relaxed);
            static SAID: AtomicU32 = AtomicU32::new(0);
            if SAID.fetch_add(1, Relaxed) < 8 {
                tracing::info!("the engine: the scale of its distances is {} where {} stood", f32::from_bits(back), f32::from_bits(now));
            }
        }
        *held = (want, own);
    }
}

pub(super) fn frame() {
    SCALE.hold();
}

/// In place of [`START`].
extern "system" fn started() {
    // SAFETY: the engine's function, which takes nothing.
    let original: extern "system" fn() = unsafe { std::mem::transmute(ORIGINAL.load(Acquire)) };
    original();
    SCALE.hold();
    // START also rebuilt the model table. Share this hook and leave the draw scale independent.
    super::model_detail::started();
}

/// Returns whether the table can be updated immediately after the engine initializes it.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize, hooks: &Hooks) -> Result<bool, String> {
    SCALE.at.store(base + super::known(hooks.lod_scale, "the scale of its distances")?, Release);
    if !super::enabled(AT_START) {
        tracing::info!("the engine: the scale of its distances is the player's from the first frame on ({AT_START})");
        return Ok(false);
    }
    // SAFETY: by contract; the function takes nothing and nobody looks at what it returns.
    if let Err(why) = unsafe { super::before(base, &START, started as *const () as usize, &ORIGINAL, "the start of its distances") } {
        // (Every frame puts the scale back all the same.)
        tracing::warn!("{why}; the player's distance counts from the first frame on");
        return Ok(false);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: u32 = 1f32.to_bits();

    #[test]
    fn ours_stays_and_the_engines_comes_back() {
        let (one, two, half) = (ONE, 2f32.to_bits(), 0.5f32.to_bits());
        // The engine's stands there, ours goes over it, and again when it puts its own back.
        assert_eq!(step(two, one, 0, 0), (Some(two), one));
        assert_eq!(step(two, two, two, one), (None, one));
        assert_eq!(step(two, one, two, one), (Some(two), one));
        // Another one; then none: the engine's own.
        assert_eq!(step(half, two, two, one), (Some(half), one));
        assert_eq!(step(0, half, half, one), (Some(one), one));
        // Not made yet (nought): ours goes there, and nothing is taken for the engine's own.
        assert_eq!(step(two, 0, 0, 0), (Some(two), 0));
        assert_eq!(step(0, two, two, 0), (None, 0));
    }

    #[test]
    fn ours_out_of_the_engines_settings_is_not_taken_for_its_own() {
        let (one, two, half) = (ONE, 2f32.to_bits(), 0.5f32.to_bits());
        // Another one is chosen, and the engine has copied it from its settings before we come.
        assert_eq!(step(half, half, two, one), (None, one));
        assert_eq!(step(0, half, half, one), (Some(one), one));
        // The engine's own, chosen by its number, is still known as its own.
        assert_eq!(step(one, one, 0, 0), (None, one));
        assert_eq!(step(half, one, one, one), (Some(half), one));
    }

    fn scale_at(first: f32) -> (Scale, &'static AtomicU32) {
        let number: &'static AtomicU32 = Box::leak(Box::new(AtomicU32::new(first.to_bits())));
        let scale = Scale::new();
        scale.at.store(number.as_ptr() as usize, Release);
        (scale, number)
    }

    #[test]
    fn a_frame_puts_it_there() {
        let (scale, number) = scale_at(1.0);
        scale.set(Some(1.5));
        scale.hold();
        assert_eq!(f32::from_bits(number.load(Relaxed)), 1.5);
        scale.set(None);
        scale.hold();
        assert_eq!(f32::from_bits(number.load(Relaxed)), 1.0);
    }

    #[test]
    fn nothing_chosen_leaves_the_engines_alone() {
        let (scale, number) = scale_at(1.25);
        for none in [None, Some(0.0), Some(-1.0), Some(f64::NAN)] {
            scale.set(none);
            scale.hold();
            assert_eq!(f32::from_bits(number.load(Relaxed)), 1.25);
        }
        // Its place is not known: nothing is written anywhere.
        let nowhere = Scale::new();
        nowhere.set(Some(0.7));
        nowhere.hold();
    }

    static THERE: Scale = Scale::new();
    static WAS: AtomicUsize = AtomicUsize::new(0);

    extern "system" fn there_started() {
        // SAFETY: the stand-in below, which takes nothing.
        let original: extern "system" fn() = unsafe { std::mem::transmute(WAS.load(Acquire)) };
        original();
        THERE.hold();
    }

    /// The function's own first instructions, in a stand-in as large as the program, with what it does next: the saved distance is there as it
    /// returns, before any frame, and every time it starts anew.
    #[test]
    fn the_saved_distance_is_there_as_the_levels_of_detail_start() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
        if !std::arch::is_x86_feature_detected!("avx2") {
            return;
        }
        let at = super::super::places().unwrap().lod_scale.unwrap();
        // Where the instruction finds its one.
        let one = START.rva + START.entry.len() + 0x41D_1E8B;
        assert_eq!(one, 0x5FC_6ED8);
        // SAFETY: memory of the test's own, for good; only the stand-in runs there.
        unsafe {
            let base = VirtualAlloc(std::ptr::null(), at + 0x1000, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE) as usize;
            assert_ne!(base, 0);
            ((base + one) as *mut f32).write(1.0);
            let mut code = START.entry.to_vec();
            // vmovups [the scale], xmm0; add rsp, 28h; ret
            code.extend([0xC5, 0xF8, 0x11, 0x05]);
            let next = START.rva + code.len() + 4;
            code.extend(((at - next) as i32).to_le_bytes());
            code.extend([0x48, 0x83, 0xC4, 0x28, 0xC3]);
            std::ptr::copy_nonoverlapping(code.as_ptr(), (base + START.rva) as *mut u8, code.len());
            THERE.at.store(base + at, Release);
            super::super::before(base, &START, there_started as *const () as usize, &WAS, "the start of its distances").unwrap();
            let start: extern "system" fn() = std::mem::transmute(base + START.rva);
            let four = || std::array::from_fn::<f32, 4, _>(|i| ((base + at) as *const f32).add(i).read_volatile());
            // Nothing saved: as the engine has it.
            start();
            assert_eq!(four(), [1.0; 4]);
            THERE.set(Some(0.7));
            for _ in 0..2 {
                start();
                assert_eq!(four(), [0.7, 1.0, 1.0, 1.0]);
            }
            // Back to the engine's own.
            THERE.set(None);
            THERE.hold();
            assert_eq!(four(), [1.0; 4]);
        }
    }

    #[test]
    fn another_program_is_left_as_it_is() {
        let mut code = [0x90u8; 32];
        let before = code;
        let original = AtomicUsize::new(0);
        let f = Function { rva: 0, ..START };
        // SAFETY: bytes of the test's own, which nobody runs.
        assert!(unsafe { super::super::before(code.as_mut_ptr() as usize, &f, there_started as *const () as usize, &original, "") }.is_err());
        assert_eq!((code, original.load(Relaxed)), (before, 0));
    }

    #[test]
    fn adaptive_draw_distance_steps_down_below_26_and_recovers_gradually() {
        let mut auto = Auto { settle: 0, ..Auto::new() };
        for _ in 0..10 {
            assert_eq!(auto.window(28.0, 60), None);
        }
        assert_eq!(auto.window(24.0, 60), None);
        assert_eq!(auto.window(24.0, 60), Some(90));
        assert_eq!(auto.window(35.0, 60), None);
        assert_eq!(auto.window(35.0, 60), None);
        assert_eq!(auto.window(35.0, 60), None);
        assert_eq!(auto.window(35.0, 60), Some(95));
    }
}
