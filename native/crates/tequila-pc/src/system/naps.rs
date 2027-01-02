//! The engine's short sleeps and waits last as long as it asks (docs/PC_SYSTEM.md, "Threads").
//!
//! A `Sleep` of one or two milliseconds takes up to twice that, for it ends with the next tick of Windows' clock. A timer of its own for each thread
//! ends in time. Three kinds of places in the engine's code are known by where they are:
//!
//! - the mixer's two, whose waits of up to 10 ms go by the timer too (`LARP_AUDIO_PACER_HIRES=0`: not);
//! - the loops in which the main thread looks and sleeps while it loads. Set to 1000 microseconds the timer takes 1.57 ms there, for it ends at the
//!   clock's half milliseconds, and to 800 it takes 1.02 (`LARP_LOAD_POLL_US`; 0: as the others);
//! - the two sides of the hand-over that every tick of a loading screen goes through: the main thread posts it to the render thread and looks each
//!   millisecond whether that has answered, and the render thread looks for a post only after each sleep of two towards the next picture. So the main
//!   thread slept 0.8 to 1.6 s of a load. Each of the two sleeps now also ends when the other side comes to its own; a wake too many only makes it look
//!   again (`LARP_LOAD_HAND_OVER=0`: they run their time).
//!
//! `LARP_SHORT_SLEEP_HIRES=0` leaves all other sleeps and waits of one or two milliseconds to Windows. Longer ones are never touched.
//!
//! From Tequila's `crates/larp-hle/src/modules/waits.rs` (GPL-3.0-or-later), there in part after larp-more-better v0.7.0.
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{GetLastError, HANDLE, SetLastError, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CancelWaitableTimer, CreateEventW, CreateWaitableTimerExW, INFINITE, SetEvent, SetWaitableTimer, Sleep,
    WaitForMultipleObjects, WaitForSingleObject, WaitForSingleObjectEx,
};

use super::imports::Ours;

pub(super) fn imports() -> Vec<Ours> {
    const WAITS: &str = "api-ms-win-core-synch-l1-1-0.dll";
    let mut ours: Vec<Ours> = vec![("api-ms-win-core-synch-l1-2-0.dll", "Sleep", sleep as *const () as usize)];
    if settings().short {
        ours.extend([(WAITS, "WaitForSingleObject", wait as *const () as usize), (WAITS, "WaitForSingleObjectEx", wait_ex as *const () as usize)]);
    }
    ours
}

struct Settings {
    /// Those of one or two milliseconds, wherever they are.
    short: bool,
    mixer: bool,
    /// What the timer is set to in the loops of a load.
    load_us: u32,
    fast_poll: bool,
    hand_over: Option<[OwnedHandle; 2]>,
}

/// (Read before the engine has threads: they would wait for each other at their first sleep.)
fn settings() -> &'static Settings {
    static ALL: OnceLock<Settings> = OnceLock::new();
    ALL.get_or_init(|| {
        let said = |name: &str| std::env::var(name).ok();
        let not_off = |name: &str| said(name).is_none_or(|v| v.trim() != "0");
        Settings {
            short: short(said("LARP_SHORT_SLEEP_HIRES").as_deref()),
            mixer: not_off("LARP_AUDIO_PACER_HIRES"),
            load_us: load_us(said("LARP_LOAD_POLL_US").as_deref()),
            fast_poll: said("LARP_LOAD_POLL_US").is_none(),
            hand_over: not_off("LARP_LOAD_HAND_OVER").then(two_events).flatten(),
        }
    })
}

fn short(said: Option<&str>) -> bool {
    said.is_none_or(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes"))
}

fn load_us(said: Option<&str>) -> u32 {
    match said.and_then(|v| v.trim().parse().ok()) {
        None => 800,
        Some(0) => 1000,
        Some(us) => us.min(1000),
    }
}

fn is_short(ms: u32) -> bool {
    matches!(ms, 1 | 2)
}

/// The mixer's two sleeps.
fn is_the_mixers(place: usize, ms: u32) -> bool {
    matches!(place, 0x1E9_51BB | 0x43A_E2AD) && (1..=10).contains(&ms)
}

/// Where the main thread looks, sleeps and looks again while it loads: until all it asked its streaming for is there (three of these sleeps come even
/// when nothing is left to wait for), and until its render thread is through with a tick of a loading screen.
fn is_a_loads(place: usize, ms: u32) -> bool {
    ms == 1 && matches!(place, 0x1E1_011F | 0x1E1_018F | 0x1E1_01D7 | 0x1E1_0287 | 0x1C8_2BA3 | 0x1C8_2C00 | MAIN_LOOKS)
}

const MAIN_LOOKS: usize = 0x23C_F729;
const RENDER_LOOKS: usize = 0x12_073E;

/// Which side of the hand-over sleeps here.
fn side(place: usize, ms: u32) -> Option<usize> {
    match (place, ms) {
        (MAIN_LOOKS, 1) => Some(0),
        (RENDER_LOOKS, 2) => Some(1),
        _ => None,
    }
}

// ---- The timer ---------------------------------------------------------------------------------------------------------------------------

struct Timer(OwnedHandle);

impl Timer {
    /// One that ends in time; Windows has them since version 10 of 2018.
    fn new() -> Option<Timer> {
        const USE_AND_SET: u32 = 0x0010_0002;
        // SAFETY: plain creation, without a name; the handle is ours alone.
        unsafe {
            let timer = CreateWaitableTimerExW(null(), null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, USE_AND_SET);
            (!timer.is_null()).then(|| Timer(OwnedHandle::from_raw_handle(timer)))
        }
    }

    fn set(&self, us: u32) -> bool {
        // (Below nought: from now on, in tenths of a microsecond.)
        let end = -i64::from(us) * 10;
        // SAFETY: a timer of this thread's.
        unsafe { SetWaitableTimer(self.0.as_raw_handle(), &end, 0, None, null(), 0) != 0 }
    }
}

thread_local! {
    /// (It goes with its thread.)
    static TIMER: Option<Timer> = Timer::new();
}

/// Sleeps so long. False if there is no such timer: nobody has slept then.
fn nap(us: u32) -> bool {
    // SAFETY: the thread's own last error, which a sleep leaves as it was; and a wait for its own timer.
    unsafe {
        let error = GetLastError();
        let slept = TIMER.try_with(|t| t.as_ref().is_some_and(|t| t.set(us) && WaitForSingleObject(t.0.as_raw_handle(), INFINITE) == WAIT_OBJECT_0));
        SetLastError(error);
        slept.unwrap_or(false)
    }
}

/// Waits for `what`, so long at the most: what Windows says of that. Nothing without a timer: nobody has waited then. (It is asked once: an event that
/// resets itself says only once that it is set. If both are, `what` counts.)
fn wait_for(what: HANDLE, us: u32) -> Option<u32> {
    // SAFETY: as in `nap`; `what` is the caller's to wait for.
    unsafe {
        let mut error = GetLastError();
        let answer = TIMER.try_with(|t| {
            let t = t.as_ref().filter(|t| t.set(us))?;
            let both = [what, t.0.as_raw_handle()];
            let answer = WaitForMultipleObjects(2, both.as_ptr(), 0, INFINITE);
            if answer == WAIT_OBJECT_0 + 1 {
                return Some(WAIT_TIMEOUT);
            }
            if answer == WAIT_FAILED {
                error = GetLastError();
            }
            CancelWaitableTimer(both[1]);
            Some(answer)
        });
        SetLastError(error);
        answer.ok().flatten()
    }
}

fn two_events() -> Option<[OwnedHandle; 2]> {
    let event = || {
        // SAFETY: plain creation: it resets itself, is not set, and has no name; the handle is ours alone.
        unsafe {
            let event = CreateEventW(null(), 0, 0, null());
            (!event.is_null()).then(|| OwnedHandle::from_raw_handle(event))
        }
    };
    Some([event()?, event()?])
}

/// Sleeps so long, or until the other side comes to its own sleep.
fn until_the_other(events: &[OwnedHandle; 2], side: usize, us: u32) -> bool {
    // SAFETY: events of ours.
    unsafe { SetEvent(events[1 - side].as_raw_handle()) };
    wait_for(events[side].as_raw_handle(), us).is_some_and(|answer| answer != WAIT_FAILED)
}

/// The render thread's sleep between two looks where it does not come to the title's own ([`RENDER_LOOKS`]), because `engine/loads.rs` answers in the place
/// of the function that has it: the main thread's sleep ends with it here too. False if nobody has slept.
pub(crate) fn between_pictures(us: u32) -> bool {
    let all = settings();
    all.short && all.hand_over.as_ref().map_or_else(|| nap(us), |events| until_the_other(events, 1, us))
}

// ---- In the place of Windows' --------------------------------------------------------------------------------------------------------------

/// `Sleep`. Where it was called from stands on the stack, and only here.
#[unsafe(naked)]
extern "system" fn sleep(_ms: u32) {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {from}", from = sym sleep_from)
}

extern "system" fn sleep_from(ms: u32, caller: usize) {
    let (all, place) = (settings(), caller.wrapping_sub(super::base()));
    if all.short && all.fast_poll && crate::engine::fast_startup::active() && crate::engine::fast_startup::polling(place, ms) {
        let began = std::time::Instant::now();
        while began.elapsed().as_micros() < 25 {
            std::hint::spin_loop();
        }
        std::thread::yield_now();
        return;
    }
    let ours = if is_the_mixers(place, ms) { all.mixer } else { all.short && is_short(ms) };
    let us = if is_a_loads(place, ms) { all.load_us } else { ms.saturating_mul(1000) };
    let slept = ours
        && match side(place, ms).zip(all.hand_over.as_ref()) {
            Some((side, events)) => until_the_other(events, side, us),
            None => nap(us),
        };
    if !slept {
        // SAFETY: as the engine asked.
        unsafe { Sleep(ms) };
    }
}

/// One of the short waits that Windows would round up. What is ready already needs no timer: a wait of no time takes it (once, as any other wait
/// would), and only one that found nothing goes on to [`wait_for`]. `None`: a Windows without such timers.
fn short_wait(what: HANDLE, ms: u32) -> Option<u32> {
    // SAFETY: the handle the engine gave for a wait of its own.
    unsafe {
        let error = GetLastError();
        let answer = WaitForSingleObject(what, 0);
        if answer == WAIT_FAILED {
            return Some(answer);
        }
        SetLastError(error);
        if answer != WAIT_TIMEOUT {
            return Some(answer);
        }
    }
    wait_for(what, ms * 1000)
}

extern "system" fn wait(what: HANDLE, ms: u32) -> u32 {
    // SAFETY: as the engine asked.
    is_short(ms).then(|| short_wait(what, ms)).flatten().unwrap_or_else(|| unsafe { WaitForSingleObject(what, ms) })
}

extern "system" fn wait_ex(what: HANDLE, ms: u32, alertable: i32) -> u32 {
    let ours = alertable == 0 && is_short(ms);
    // SAFETY: as the engine asked.
    ours.then(|| short_wait(what, ms)).flatten().unwrap_or_else(|| unsafe { WaitForSingleObjectEx(what, ms, alertable) })
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn places_and_times_are_told_apart() {
        for place in [0x1E1_011F, 0x1E1_018F, 0x1E1_01D7, 0x1E1_0287, 0x1C8_2BA3, 0x1C8_2C00, MAIN_LOOKS] {
            assert!(is_a_loads(place, 1) && !is_a_loads(place + 1, 1) && !is_a_loads(place, 2) && !is_the_mixers(place, 1), "{place:#x}");
        }
        for place in [0x1E9_51BB, 0x43A_E2AD] {
            assert!(is_the_mixers(place, 1) && is_the_mixers(place, 10) && !is_the_mixers(place, 0) && !is_the_mixers(place, 11) && !is_the_mixers(place + 1, 1));
        }
        assert_eq!((side(MAIN_LOOKS, 1), side(RENDER_LOOKS, 2), side(MAIN_LOOKS, 2), side(RENDER_LOOKS, 1), side(0, 1)), (Some(0), Some(1), None, None, None));
        assert!(is_short(1) && is_short(2) && !is_short(0) && !is_short(3) && !is_short(INFINITE));
        assert_eq!((load_us(None), load_us(Some("?")), load_us(Some("0")), load_us(Some(" 400 ")), load_us(Some("5000"))), (800, 800, 1000, 400, 1000));
        assert!(short(None) && short(Some(" ON ")) && !short(Some("0")) && !short(Some("")));
    }

    #[test]
    fn a_wait_for_what_is_ready_takes_exactly_one_signal() {
        let [event, _other] = two_events().unwrap();
        let handle = event.as_raw_handle();
        for (ms, ex) in [(1, None), (2, Some(0)), (1, Some(1)), (1000, None), (1000, Some(0))] {
            // SAFETY: an event of the test's that resets itself, set before every wait.
            unsafe {
                assert_ne!(SetEvent(handle), 0);
                SetLastError(4567);
                let result = ex.map_or_else(|| wait(handle, ms), |alertable| wait_ex(handle, ms, alertable));
                assert_eq!((result, GetLastError()), (WAIT_OBJECT_0, 4567));
                assert_eq!(WaitForSingleObject(handle, 0), WAIT_TIMEOUT);
            }
        }
    }

    #[test]
    fn a_wait_ends_with_what_it_is_for_or_in_time() {
        let [event, other] = two_events().unwrap();
        let handle = event.as_raw_handle();
        // SAFETY: an event of the test's.
        unsafe { SetEvent(handle) };
        // It is taken once, and the last error stays.
        // SAFETY: the thread's own.
        unsafe { SetLastError(1234) };
        assert_eq!(wait(handle, 1), WAIT_OBJECT_0);
        assert_eq!(wait_ex(handle, 2, 0), WAIT_TIMEOUT);
        assert_eq!(wait(handle, 0), WAIT_TIMEOUT);
        // SAFETY: as above.
        assert_eq!(unsafe { GetLastError() }, 1234);
        // One that is none.
        assert_eq!(wait(0x7fff_fff0 as HANDLE, 1), WAIT_FAILED);
        // SAFETY: as above.
        assert_eq!(unsafe { GetLastError() }, 6);
        drop(other);
    }

    #[test]
    fn each_side_of_a_hand_over_ends_the_others_sleep() {
        let events = two_events().unwrap();
        // Nobody is there: it runs its time.
        let begun = Instant::now();
        if !until_the_other(&events, 0, 20_000) {
            return; // (A Windows without such timers.)
        }
        assert!(begun.elapsed() >= Duration::from_millis(15));
        for _ in 0..20 {
            let begun = Instant::now();
            std::thread::scope(|s| {
                for side in [0, 1] {
                    let events = &events;
                    s.spawn(move || assert!(until_the_other(events, side, 10_000_000)));
                }
            });
            assert!(begun.elapsed() < Duration::from_secs(5));
        }
    }

    /// (By the events the game's threads use: no other test has them.)
    #[test]
    fn the_loading_screens_own_look_ends_the_main_threads_sleep() {
        let Some(events) = settings().hand_over.as_ref() else { return };
        if !between_pictures(100) {
            return; // (A Windows without such timers, or the variables say no.)
        }
        // It has said so: the main thread's next sleep ends at once.
        let begun = Instant::now();
        assert!(until_the_other(events, 0, 5_000_000));
        assert!(begun.elapsed() < Duration::from_secs(2), "{:?}", begun.elapsed());
        // And that one ends the next look.
        let begun = Instant::now();
        assert!(between_pictures(5_000_000));
        assert!(begun.elapsed() < Duration::from_secs(2), "{:?}", begun.elapsed());
    }

    #[test]
    fn a_sleep_that_is_called_like_the_engines_comes_back() {
        let begun = Instant::now();
        let ours: extern "system" fn(u32) = sleep;
        (0..20).for_each(|_| ours(1));
        assert!(begun.elapsed() >= Duration::from_millis(15), "{:?}", begun.elapsed());
        ours(0);
        ours(5);
    }

    /// For people: what one of a millisecond takes, by Windows' and by ours. `cargo test -p tequila-pc naps::tests::what -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement"]
    fn what_a_millisecond_takes() {
        // SAFETY: as the game does.
        unsafe { windows_sys::Win32::Media::timeBeginPeriod(1) };
        // SAFETY: a plain sleep.
        for (name, one) in [("Windows'", (|| unsafe { Sleep(1) }) as fn()), ("ours", || sleep_from(1, 0)), ("ours, 800 us", || assert!(nap(800)))] {
            let begun = Instant::now();
            (0..500).for_each(|_| one());
            println!("{name}: {:.2} ms", begun.elapsed().as_secs_f64() * 2.0);
        }
    }
}
