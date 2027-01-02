//! The game's threads and the process they run in (docs/PC_SYSTEM.md, "Threads").
//!
//! The engine lays its threads out for the console: each on one of fourteen processors, some of them far above the rest. Windows knows better
//! where they run on a PC, so its wishes for places are not passed on; `engine::placement` says which kind of processor they have. What its arithmetic counts on is kept: numbers next to nothing are nothing.
use std::ffi::c_void;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Media::timeBeginPeriod;
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::SystemInformation::GROUP_AFFINITY;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};

use super::imports::Ours;
use super::tasks::lock;
use crate::engine::placement;

pub(super) fn imports() -> Vec<Ours> {
    const THREADS: &str = "api-ms-win-core-processthreads-l1-1-0.dll";
    vec![
        (THREADS, "CreateThread", create as *const () as usize),
        (THREADS, "SetThreadPriority", priority as *const () as usize),
        ("api-ms-win-core-processthreads-l1-1-2.dll", "SetProcessPriorityBoost", boost as *const () as usize),
        ("api-ms-win-core-processtopology-l1-1-0.dll", "SetThreadGroupAffinity", place as *const () as usize),
    ]
}

const CONSOLE_LOGICAL_CPUS: usize = 14;

fn want_above_normal_process(raw: Option<&str>, logical_cpus: usize) -> bool {
    let Some(v) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return logical_cpus >= CONSOLE_LOGICAL_CPUS;
    };
    if v.eq_ignore_ascii_case("auto") {
        return logical_cpus >= CONSOLE_LOGICAL_CPUS;
    }
    if matches!(v.to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no" | "normal") {
        return false;
    }
    if matches!(v.to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes" | "above" | "above_normal") {
        return true;
    }
    logical_cpus >= CONSOLE_LOGICAL_CPUS
}

/// What the process asks of Windows for as long as the game runs. On its first thread, before there is a window.
pub(super) fn process() {
    let logical_cpus = std::thread::available_parallelism().map_or(0, std::num::NonZero::get);
    // SAFETY: plain settings of this process and this thread.
    unsafe {
        if want_above_normal_process(std::env::var("LARP_PC_PROCESS_PRIORITY").ok().as_deref(), logical_cpus) {
            SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
        }
        // It counts in the screen's own pixels.
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // The engine paces itself with waits of a few milliseconds, which take up to sixteen unless one asks. And it is not slowed down when its
        // window is behind another. (Each by itself: older versions of Windows know only the first.)
        for what in [PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION] {
            let never = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: what, StateMask: 0 };
            let bytes = size_of_val(&never) as u32;
            SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, (&raw const never).cast(), bytes);
        }
        timeBeginPeriod(1);
    }
    near_nothing_is_nothing();
}

/// On this thread numbers too small to be written in the usual way count as zero, as in every thread of the game's on the console.
/// (`LARP_DENORMALS=keep`: they stay what they are.)
fn near_nothing_is_nothing() {
    static KEPT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *KEPT.get_or_init(|| std::env::var("LARP_DENORMALS").is_ok_and(|v| v.trim().eq_ignore_ascii_case("keep"))) {
        return;
    }
    const RESULTS: u32 = 0x8000;
    const OPERANDS: u32 = 0x0040;
    let mut control = 0u32;
    // SAFETY: the thread's own control word for such arithmetic.
    unsafe {
        std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut control, options(nostack));
        control |= RESULTS | OPERANDS;
        std::arch::asm!("ldmxcsr [{}]", in(reg) &raw const control, options(nostack));
    }
}

struct Begins {
    routine: LPTHREAD_START_ROUTINE,
    own: *mut c_void,
}

unsafe extern "system" fn begins(at: *mut c_void) -> u32 {
    // SAFETY: made by `create` for this thread alone.
    let Begins { routine, own } = *unsafe { Box::from_raw(at.cast::<Begins>()) };
    near_nothing_is_nothing();
    // SAFETY: the engine's routine, with what it wants to have there.
    routine.map_or(0, |routine| unsafe { routine(own) })
}

unsafe extern "system" fn create(
    security: *const SECURITY_ATTRIBUTES,
    stack: usize,
    routine: LPTHREAD_START_ROUTINE,
    own: *mut c_void,
    flags: u32,
    number: *mut u32,
) -> HANDLE {
    // SAFETY: the program's base, and what its thread is given, which does not run yet.
    let what = unsafe { placement::what(super::base(), routine.map_or(0, |r| r as usize), own) };
    let at = Box::into_raw(Box::new(Begins { routine, own }));
    // SAFETY: as the engine asked, with ours in front. It waits until it is known and has its place.
    unsafe {
        let mut which = 0;
        let thread = CreateThread(security, stack, Some(begins), at.cast(), flags | CREATE_SUSPENDED, &mut which);
        if thread.is_null() {
            drop(Box::from_raw(at));
            return thread;
        }
        if !number.is_null() {
            number.write_unaligned(which);
        }
        {
            // (A number that was another thread's before is no longer that one's.)
            let mut kinds = lock(&KINDS);
            let kinds = kinds.get_or_insert_default();
            match what.filter(|&w| placement::has_a_rank(w)) {
                Some(what) => kinds.insert(which, what),
                None => kinds.remove(&which),
            };
        }
        crate::journal::thread_begins(which, what.map_or(routine.map_or(0, |r| r as usize), |at| super::base() + at));
        placement::begins(thread, what);
        if flags & CREATE_SUSPENDED == 0 {
            ResumeThread(thread);
        }
        thread
    }
}

/// The engine's threads that draw and record go before its workers, which spin while they wait ([`placement::rank`]).
static HOLDS: AtomicBool = AtomicBool::new(true);
/// What those of its threads are for whose rank changes, by their numbers.
static KINDS: Mutex<Option<HashMap<u32, usize>>> = Mutex::new(None);

/// Before the engine makes its threads.
pub(crate) fn hold_render_threads(on: bool) {
    HOLDS.store(on, Relaxed);
}

extern "system" fn priority(thread: HANDLE, wish: i32) -> i32 {
    // SAFETY: the engine's thread.
    unsafe {
        let what = lock(&KINDS).as_ref().and_then(|kinds| kinds.get(&GetThreadId(thread)).copied());
        placement::widen(thread, what, wish);
        SetThreadPriority(thread, placement::at_most(if HOLDS.load(Relaxed) { placement::rank(what, wish) } else { wish }))
    }
}

/// (Windows lifts a thread that was just woken a little. The console's games do without. `LARP_PRIORITY_BOOST=0` or `allow`: as the engine wishes.)
extern "system" fn boost(process: HANDLE, off: i32) -> i32 {
    static WISHED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let allowed = |v: String| v.trim() == "0" || v.trim().eq_ignore_ascii_case("allow");
    if !*WISHED.get_or_init(|| std::env::var("LARP_PRIORITY_BOOST").is_ok_and(allowed)) {
        return 1;
    }
    // SAFETY: the engine's own process.
    unsafe { SetProcessPriorityBoost(process, off) }
}

/// The thread stays where Windows puts it, unless the player wants the console's places ([`placement::of_the_console`]).
extern "system" fn place(thread: HANDLE, wish: *const GROUP_AFFINITY, before: *mut GROUP_AFFINITY) -> i32 {
    // SAFETY: what the engine wishes for.
    let wish = (!wish.is_null()).then(|| unsafe { wish.read_unaligned() });
    if let Some(mask) = wish.and_then(|w| placement::of_the_console(w.Mask)) {
        // SAFETY: the engine's thread, its room for the answer, and processors there are.
        return unsafe { SetThreadGroupAffinity(thread, &GROUP_AFFINITY { Mask: mask, Group: 0, Reserved: [0; 3] }, before) };
    }
    // SAFETY: the engine's thread, and its room for the answer.
    if before.is_null() { 1 } else { unsafe { GetThreadGroupAffinity(thread, before) } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_priority_gates_auto_to_14_plus_threads_and_honors_overrides() {
        for small in [4, 8, 12, 13] {
            assert!(!want_above_normal_process(None, small));
            assert!(!want_above_normal_process(Some("auto"), small));
            assert!(want_above_normal_process(Some("above"), small));
            assert!(want_above_normal_process(Some("1"), small));
        }
        for roomy in [14, 16, 24, 32] {
            assert!(want_above_normal_process(None, roomy));
            assert!(want_above_normal_process(Some(" AUTO "), roomy));
            for normal in ["0", "off", "FALSE", "no", "normal", " NORMAL "] {
                assert!(!want_above_normal_process(Some(normal), roomy));
            }
        }
    }

    fn control() -> u32 {
        let mut control = 0u32;
        // SAFETY: as above.
        unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut control, options(nostack)) };
        control & 0x8040
    }

    #[test]
    fn a_thread_of_the_games_begins_with_its_arithmetic() {
        unsafe extern "system" fn routine(own: *mut c_void) -> u32 {
            // SAFETY: the test's own number.
            unsafe { own.cast::<u32>().write(control()) };
            41
        }
        let mut seen = 0u32;
        // SAFETY: a thread that is waited for.
        unsafe {
            let thread = create(std::ptr::null(), 0, Some(routine), (&raw mut seen).cast(), 0, std::ptr::null_mut());
            assert!(!thread.is_null());
            WaitForSingleObject(thread, INFINITE);
            let mut code = 0;
            assert!(GetExitCodeThread(thread, &mut code) != 0 && code == 41);
        }
        assert_eq!((seen, control()), (0x8040, 0));
    }

    #[test]
    fn the_engines_threads_are_known_by_what_they_are_for() {
        const BASE: usize = 0x1_4000_0000;
        let of = |begins: usize, what: usize| {
            let own = [BASE + what, 0];
            // SAFETY: a block of the test's.
            unsafe { placement::what(BASE, BASE + begins, own.as_ptr().cast()) }
        };
        assert_eq!([0x23C_EFB0, 0x43C_4140, 0x221_C1F0].map(|what| of(0x221_5EA0, what)), [Some(0x23C_EFB0), Some(0x43C_4140), Some(0x221_C1F0)]);
        assert_eq!(of(0x1234, 0x23C_EFB0), None);
    }

    #[test]
    fn places_are_asked_for_and_not_taken() {
        // SAFETY: this thread, and room for the answer.
        unsafe {
            let (mut now, mut before): (GROUP_AFFINITY, GROUP_AFFINITY) = (std::mem::zeroed(), std::mem::zeroed());
            let wish = GROUP_AFFINITY { Mask: 1, Group: 0, Reserved: [0; 3] };
            assert_eq!(place(GetCurrentThread(), &wish, &mut before), 1);
            assert!(GetThreadGroupAffinity(GetCurrentThread(), &mut now) != 0);
            assert!(before.Mask == now.Mask && now.Mask.count_ones() > 1);
        }
    }
}
