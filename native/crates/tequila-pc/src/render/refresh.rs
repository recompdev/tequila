//! How a present goes with the screen's refreshes: at once, at each refresh (`LARP_VSYNC=1`), or evenly (`pace`).
//!
//! Frames come out of the card at uneven times, and a screen without a variable rate shows each for as many refreshes as that happens to take. With a
//! pace each frame of the world stays for the same number of them: the present waits for the refresh its frame is due after. One that is late goes at
//! once, and it is counted from there. From Darner's `refreshpace.rs` (GPL-3.0-or-later).
//!
//! `auto` holds frames only where that costs little ([`Auto`]). (It began with 30 frames a second and came down one refresh at a time: at 144 Hz a card
//! that made 51 was held at 36 for minutes, and at 29 for the first of them.)
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Dxgi::{IDXGIOutput, IDXGISwapChain3};
use windows::core::Interface;

/// Nought: not at all; less: as few as go.
static PACE: AtomicI32 = AtomicI32::new(0);

pub(crate) fn set_pace(refreshes: i32) {
    PACE.store(refreshes.clamp(-1, 64), Relaxed);
}

/// As in larp-gpu's host::present_params. The title's sync_interval belongs to its frame cap.
pub(crate) fn interval() -> u32 {
    static ALWAYS: OnceLock<bool> = OnceLock::new();
    u32::from(*ALWAYS.get_or_init(|| super::screen::on("LARP_VSYNC")))
}

/// Presents are held to the screen's refreshes now, so that how long one takes says nothing of the card.
pub(super) fn holds() -> bool {
    let pace = PACE.load(Relaxed);
    pace > 0 || pace < 0 && HOLDS.load(Relaxed) || interval() != 0 && !super::tickhold::roomy()
}

/// Clears the cached `auto` hold state when pacing skips [`wait`] (for example while
/// frame generation owns presentation), so [`holds`] cannot stay stale in pauses or cutscenes.
pub(super) fn clear_holds() {
    HOLDS.store(false, Relaxed);
}

/// How long the refreshes are that a present of this window waits for (none: it waits for none, or nobody knows).
pub(super) fn waited(window: usize) -> Option<Duration> {
    static LAST: Mutex<Option<(Instant, usize, Option<Duration>)>> = Mutex::new(None);
    let refreshes = interval();
    if refreshes == 0 {
        return None;
    }
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let one = match *last {
        Some((when, of, one)) if of == window && when.elapsed() < Duration::from_secs(5) => one,
        _ => {
            let one = refresh_of(window);
            *last = Some((Instant::now(), window, one));
            one
        }
    };
    one.map(|one| one * refreshes)
}

/// The refresh of the screen a window is on.
pub(super) fn refresh_of(window: usize) -> Option<Duration> {
    let (_, hertz) = mode_of(window)?;
    Some(Duration::from_secs(1) / hertz)
}

/// The name of the screen a window is on, and how often a second it shows a picture, in whole numbers.
pub(super) fn mode_of(window: usize) -> Option<([u16; 32], u32)> {
    use windows_sys::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromWindow};
    // SAFETY: plain questions into structures that say how large they are.
    let mode = unsafe {
        let mut screen: MONITORINFOEXW = std::mem::zeroed();
        screen.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let mut mode: DEVMODEW = std::mem::zeroed();
        mode.dmSize = size_of::<DEVMODEW>() as u16;
        let monitor = MonitorFromWindow(window as *mut _, MONITOR_DEFAULTTONEAREST);
        (GetMonitorInfoW(monitor, (&raw mut screen).cast()) != 0 && EnumDisplaySettingsW(screen.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode) != 0).then_some((screen.szDevice, mode.dmDisplayFrequency))
    };
    // (0 and 1 stand for a rate nobody set.)
    mode.filter(|mode| mode.1 > 1)
}

/// `auto`: how fast frames come is seen while none is held. If they come nearly as fast as a whole number of refreshes, each is held for that number;
/// if that would cost more than [`Auto::COSTS`], none is.
#[derive(Debug, Default)]
struct Auto {
    /// A frame stays for so many refreshes. 0: none is held.
    refreshes: u32,
    frames: u32,
    /// Since the last look: how many refreshes each frame took to come, while none is held; and how many were late, while they are.
    took: Vec<f32>,
    late: u32,
    /// Looks until frames may be held again, and how many that were after the last hold that did not go well.
    rest: u32,
    again: u32,
    /// Looks they have been held for, and after how many it is seen anew what the card can do.
    held: u32,
    until: u32,
    /// While they are held: what the card worked on these frames, in refreshes, and how many of them that is known of.
    works: f32,
    worked: u32,
    /// Looks they are held for at least although the card has time to spare, and whether the last hold ended for that.
    least: u32,
    spared: bool,
    /// How many refreshes they were held for before.
    before: u32,
}

impl Auto {
    /// Frames to a look.
    const LOOK: u32 = 96;
    /// And while they are held.
    const HELD: u32 = 48;
    /// So many frames fewer a second at the most, as a part of them; and by the card's own work, while they are held.
    const COSTS: f32 = 0.12;
    const SPARES: f32 = 0.15;
    const LATEST: u32 = 16;
    const SOON: u32 = 32;
    const LONG: u32 = 256;
    const LEAST: u32 = 64;

    /// One more frame, `took` refreshes after the one before, on which the card `worked` so long (none: nobody knows). How many refreshes each stays from
    /// now on (0: as it comes), if that is another number.
    fn frame(&mut self, took: f32, late: bool, worked: Option<f32>) -> Option<u32> {
        self.frames += 1;
        if self.refreshes == 0 {
            self.took.push(took);
            if self.frames < Self::LOOK {
                return None;
            }
            self.frames = 0;
            let mut took = std::mem::take(&mut self.took);
            if self.rest > 0 {
                self.rest -= 1;
                return None;
            }
            took.sort_by(f32::total_cmp);
            let mean = took.iter().sum::<f32>() / took.len() as f32;
            // (Four of five come in time.)
            let hold = (took[took.len() * 4 / 5] - 0.1).ceil().max(1.0);
            if hold > mean * (1.0 + Self::COSTS) {
                return None;
            }
            self.refreshes = hold as u32;
            let again = self.refreshes == self.before;
            self.until = if again { (self.until * 2).clamp(Self::SOON, Self::LONG) } else { Self::SOON };
            // (The card had time to spare, and without the hold they came no faster: the processor is the limit.)
            self.least = if again && self.spared { (self.least * 2).clamp(2, Self::LEAST) } else { 1 };
            (self.before, self.late, self.held, self.works, self.worked) = (self.refreshes, 0, 0, 0.0, 0);
            return Some(self.refreshes);
        }
        self.late += u32::from(late);
        if let Some(worked) = worked {
            self.works += worked;
            self.worked += 1;
        }
        if self.frames >= Self::LOOK / 3 && self.late * 3 > self.frames {
            self.again = if self.held < 2 { (self.again * 2).clamp(1, Self::LATEST) } else { 1 };
            (self.rest, self.before) = (self.again, 0);
        } else if self.frames >= Self::HELD {
            self.held += 1;
            // (The scene became lighter, or somebody changed a setting: what the card could do meanwhile is not waited for.)
            let spares = self.worked * 2 > self.frames && self.refreshes as f32 > self.works / self.worked as f32 * (1.0 + Self::SPARES);
            (self.frames, self.late, self.works, self.worked) = (0, 0, 0.0, 0);
            self.spared = spares && self.held >= self.least;
            if !self.spared && self.held < self.until {
                return None;
            }
        } else {
            return None;
        }
        (self.refreshes, self.frames, self.late) = (0, 0, 0);
        Some(0)
    }
}

/// `auto` holds frames now.
static HOLDS: AtomicBool = AtomicBool::new(false);

/// The screen a window is on, and what was shown on it last.
struct Paced {
    chain: usize,
    wish: i32,
    /// None: its refreshes cannot be waited for.
    screen: Option<IDXGIOutput>,
    refresh: Duration,
    shown: Option<Instant>,
    /// When the last frame came, held or not.
    came: Option<Instant>,
    /// A frame stays for so many of them; 0: none is held.
    refreshes: u32,
    auto: Auto,
}

// SAFETY: an object of DXGI's, which any thread may use; one at a time does, behind the lock.
unsafe impl Send for Paced {}

/// How long a refresh takes: the shortest of a few that are waited for.
fn measured(screen: &IDXGIOutput) -> Option<Duration> {
    let mut last: Option<Instant> = None;
    let mut shortest: Option<Duration> = None;
    for _ in 0..7 {
        // SAFETY: a wait on a live object.
        unsafe { screen.WaitForVBlank() }.ok()?;
        let now = Instant::now();
        // (The first wait begins anywhere; one that ends at once was none.)
        let took = last.replace(now).map(|last| now - last).filter(|took| *took > Duration::from_micros(500));
        shortest = shortest.into_iter().chain(took).min();
    }
    shortest
}

impl Paced {
    fn new(chain: &IDXGISwapChain3, wish: i32) -> Paced {
        // SAFETY: a plain question.
        let screen = unsafe { chain.GetContainingOutput() }.ok();
        let refresh = screen.as_ref().and_then(measured);
        let refreshes = wish.max(0) as u32;
        HOLDS.store(false, Relaxed);
        match refresh {
            Some(refresh) if wish < 0 => tracing::info!("pace: frames are held to the refreshes of {refresh:?} where that costs little"),
            Some(refresh) => tracing::info!("pace: each frame stays for {refreshes} refreshes of {refresh:?}"),
            None => tracing::warn!("pace: the screen's refreshes cannot be waited for: frames are shown as they come"),
        }
        let (screen, refresh) = (screen.filter(|_| refresh.is_some()), refresh.unwrap_or_default());
        Paced { chain: chain.as_raw() as usize, wish, screen, refresh, shown: None, came: None, refreshes, auto: Auto::default() }
    }

    /// Waits until the frame is due. Whether it is paced at all.
    fn wait(&mut self, world: bool) -> bool {
        let Some(screen) = &self.screen else { return false };
        let (Some(shown), true) = (self.shown, world) else {
            // (Menus and the pictures while the game loads go at once.)
            self.shown = world.then(Instant::now);
            self.came = None;
            return self.wish > 0;
        };
        let (due, half, ready) = (shown + self.refresh * self.refreshes, self.refresh / 2, Instant::now());
        let most = if self.refreshes == 0 { 0 } else { self.refreshes + 2 };
        for _ in 0..most {
            if Instant::now() + half >= due {
                break;
            }
            // SAFETY: a wait on a live object.
            if unsafe { screen.WaitForVBlank() }.is_err() {
                self.screen = None;
                return false;
            }
        }
        self.shown = Some(Instant::now());
        super::pace::kept_back(ready.elapsed());
        // (What came after a menu or a load says nothing.)
        let took = self.came.replace(ready).map(|came| ready - came).filter(|took| *took < Duration::from_millis(100));
        let held = self.refreshes != 0;
        let refresh = self.refresh.as_secs_f32();
        let worked = if self.wish < 0 && held { super::tickhold::worked().map(|worked| worked.as_secs_f32() / refresh) } else { None };
        if self.wish < 0
            && let Some(took) = took
            && let Some(now) = self.auto.frame(took.as_secs_f32() / refresh, ready > due + half, worked)
        {
            self.refreshes = now;
            HOLDS.store(now != 0, Relaxed);
            static CHANGES: AtomicU64 = AtomicU64::new(0);
            let n = CHANGES.fetch_add(1, Relaxed) + 1;
            if n <= 40 || n.is_multiple_of(50) {
                match now {
                    0 => tracing::info!(n, "pace: frames are shown as they come"),
                    _ => tracing::info!(n, "pace: each frame stays for {now} refreshes: {:.1} a second", 1.0 / (self.refresh.as_secs_f64() * f64::from(now))),
                }
            }
        }
        held
    }
}

/// Before a present; `drawn`: all draws so far. Whether the present is to be one that cannot tear.
pub(super) fn wait(chain: &IDXGISwapChain3, drawn: u64) -> bool {
    static NOW: Mutex<Option<Paced>> = Mutex::new(None);
    static DRAWN: AtomicU64 = AtomicU64::new(0);
    /// (Menus and the pictures while the game loads have fewer draws.)
    const WORLD: u64 = 200;
    let world = drawn.saturating_sub(DRAWN.swap(drawn, Relaxed)) >= WORLD;
    let wish = PACE.load(Relaxed);
    let mut now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
    if wish == 0 {
        *now = None;
        HOLDS.store(false, Relaxed);
        return false;
    }
    if now.as_ref().is_none_or(|p| (p.chain, p.wish) != (chain.as_raw() as usize, wish)) {
        *now = Some(Paced::new(chain, wish));
    }
    now.as_mut().is_some_and(|p| p.wait(world))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// So many frames, each `took` refreshes after the one before, of which every `nth` is late (0: none): what came of it last.
    fn frames(a: &mut Auto, n: u32, took: f32, nth: u32) -> Option<u32> {
        works(a, n, took, nth, None)
    }

    fn works(a: &mut Auto, n: u32, took: f32, nth: u32, worked: Option<f32>) -> Option<u32> {
        (1..=n).filter_map(|i| a.frame(took, nth > 0 && i % nth == 0, worked)).last()
    }

    #[test]
    fn a_hold_ends_as_the_card_has_time_to_spare() {
        let mut a = Auto::default();
        assert_eq!(frames(&mut a, 96, 4.88, 0), Some(5));
        // 28.8 a second, and the card works on each for nearly as long: it stays.
        assert_eq!(works(&mut a, 48 * 8, 5.0, 0, Some(4.6)), None);
        // It could do 42 now.
        assert_eq!(works(&mut a, 48, 5.0, 0, Some(3.4)), Some(0));
        // Where they come no faster without the hold (the processor is the limit) it is tried ever less often.
        let mut a = Auto::default();
        assert_eq!(frames(&mut a, 96, 3.8, 0), Some(4));
        assert_eq!(works(&mut a, 48, 4.0, 0, Some(2.0)), Some(0));
        assert_eq!(frames(&mut a, 96, 3.8, 0), Some(4));
        assert_eq!(works(&mut a, 48, 4.0, 0, Some(2.0)), None);
        assert_eq!(works(&mut a, 48, 4.0, 0, Some(2.0)), Some(0));
    }

    #[test]
    fn frames_are_held_only_where_that_costs_little() {
        // 51 a second at 144 Hz: 48, evenly. 44 a second are not held at 36, and 29.5 are at 28.8.
        assert_eq!(frames(&mut Auto::default(), 96, 2.82, 0), Some(3));
        assert_eq!(frames(&mut Auto::default(), 960, 3.27, 0), None);
        assert_eq!(frames(&mut Auto::default(), 96, 4.88, 0), Some(5));
        // At 60 Hz: 58 a second are held at 60's refreshes if they come in time, 50 are not held at 30.
        assert_eq!(frames(&mut Auto::default(), 96, 1.0, 0), Some(1));
        assert_eq!(frames(&mut Auto::default(), 960, 1.2, 0), None);
    }

    #[test]
    fn a_hold_that_does_not_go_well_ends_soon_and_is_not_tried_at_once() {
        let mut a = Auto::default();
        assert_eq!(frames(&mut a, 96, 2.8, 0), Some(3));
        assert_eq!(frames(&mut a, 32, 3.0, 2), Some(0));
        // One look of rest, then it is held again; the next failure rests twice as long.
        assert_eq!(frames(&mut a, 96, 2.8, 0), None);
        assert_eq!(frames(&mut a, 96, 2.8, 0), Some(3));
        assert_eq!(frames(&mut a, 32, 3.0, 2), Some(0));
        assert_eq!(frames(&mut a, 192, 2.8, 0), None);
        assert_eq!(frames(&mut a, 96, 2.8, 0), Some(3));
        // A few late frames do no harm. Now and then it is seen what the card can do by now.
        assert_eq!(frames(&mut a, 96 * 15, 3.0, 19), None);
        assert_eq!(frames(&mut a, 96, 3.0, 19), Some(0));
        assert_eq!(frames(&mut a, 96, 1.9, 0), Some(2));
    }

    #[test]
    fn a_present_waits_only_for_the_launchers_vsync() {
        assert_eq!(interval(), u32::from(super::super::screen::on("LARP_VSYNC")));
    }

    #[test]
    fn clearing_holds_resets_auto_hold_flag() {
        let prev_pace = PACE.swap(-1, Relaxed);
        HOLDS.store(true, Relaxed);
        assert!(holds());
        clear_holds();
        assert!(!HOLDS.load(Relaxed));
        PACE.store(prev_pace, Relaxed);
    }
}
