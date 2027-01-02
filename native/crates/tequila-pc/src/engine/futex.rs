//! The engine's workers sleep at a word in memory and not at an event of the system's (`LARP_JOB_FUTEX`, on; `0`: the engine's events).
//!
//! Waking a thread at an event is a call into the system each time, even for one that is not asleep yet, and it is often the thread a frame waits
//! for that has to make it. Here a worker claims its own word, and whoever wakes it changes the word and calls the system for that word alone. As many
//! are woken as there is work for (`LARP_SYSDEP_EXACT_WAKE`), and before one sleeps it looks into the pool beside its own (`LARP_SYSDEP_LINKED_RECHECK`):
//! a job there that nobody was woken for would wait for the next one.
//!
//! `LARP_PC_FUTEX_OPT` (on) leaves out what a wake need not do. The system is called only for a worker that is at the system's or about
//! to be ([`parked_at`]), and nobody looks at more workers than it takes to see that enough are awake. A worker glances at its word a moment before it
//! sleeps, and one that got up by itself after [`SYSDEP_WAIT_TIMEOUT_MS`] says that it is awake: else a waker
//! that counts would take it for a sleeper while it works.
//!
//! From Tequila (`apps/larp/src/hooks.rs`, `sysdep_futex`, and `thread_policy.rs`), after larp-more-better v0.6.3 (GPL-3.0-or-later). Its
//! `LARP_PHASE_AWARE_SPIN` and `LARP_SYSDEP_RENDER_PARK` say how long a worker spins before it sleeps; that is `LARP_PC_JOB_LOOK` here (`jobs.rs`).
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering, fence};

/// `SysDependency::WakeWorkers(pool, count)` (`Job_PoolWakeWorkers`).
const SYSDEP_WAKE: usize = 0x4DA_4240;
/// `push r14, rsi, rdi, rbp, rbx; sub rsp, 20h; mov esi, [rcx+14h]; test rsi, rsi`.
const SYSDEP_WAKE_ENTRY: [u8; 16] =
    [0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x8B, 0x71, 0x14, 0x48, 0x85, 0xF6];
/// The worker's sleep: `mov rcx, [rsi+18h]; call 0x1784d0` (the title's
/// `WaitForSingleObject(event, INFINITE)` thunk), with the worker slot in `rsi`.
const SYSDEP_WAIT: usize = 0x221_C3B9;
const SYSDEP_WAIT_OLD: [u8; 9] = [0x48, 0x8B, 0x4E, 0x18, 0xE8, 0x0E, 0xC1, 0xF5, 0xFD];
#[cfg(test)]
const SYSDEP_WAIT_THUNK: usize = 0x17_84D0;
/// A worker slot: 0x40 bytes, its awake word at +0x10, its event at +0x18.
const SYSDEP_SLOT_STRIDE: usize = 0x40;
const SYSDEP_SLOT_AWAKE: usize = 0x10;
/// A sleeper re-checks its queues at least this often, as a lost wake's
/// backstop (the title's own wait has none).
const SYSDEP_WAIT_TIMEOUT_MS: u32 = 50;

const MAX_EXACT_SLOTS: usize = 64;
const SLOT_POOL: usize = 0x08;
const POOL_QUEUES: usize = 0x08;
const POOL_TOP_PRIORITY: usize = 0x18;
const POOL_LINKED: usize = 0x30;
const QUEUE_STRIDE: usize = 0x6008;
const QUEUE_DEQUEUE: usize = 0x04;
const QUEUE_SEQS: usize = 0x08;
const QUEUE_MASK: u32 = 0x7FF;

fn parse_default_on(raw: Option<&str>) -> bool {
    !raw.is_some_and(|value| matches!(value.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

fn exact_wake_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| parse_default_on(std::env::var("LARP_SYSDEP_EXACT_WAKE").ok().as_deref()))
}

fn linked_recheck_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| parse_default_on(std::env::var("LARP_SYSDEP_LINKED_RECHECK").ok().as_deref()))
}

/// The position a consumer can take, as distinct from a producer's reservation.
/// SAFETY: `queue` is a live SysDependency ring.
pub(super) unsafe fn published_head(queue: usize) -> Option<u32> {
    let dequeue = unsafe { &*((queue + QUEUE_DEQUEUE) as *const AtomicU32) }.load(Ordering::Acquire);
    let seq = unsafe { &*((queue + QUEUE_SEQS + 4 * (dequeue & QUEUE_MASK) as usize) as *const AtomicU32) };
    (seq.load(Ordering::Acquire) == dequeue.wrapping_add(1)).then_some(dequeue)
}

unsafe fn pool_has_published_job(pool: usize) -> bool {
    if pool == 0 {
        return false;
    }
    let top = unsafe { ((pool + POOL_TOP_PRIORITY) as *const i32).read_volatile() };
    let queues = unsafe { ((pool + POOL_QUEUES) as *const usize).read_volatile() };
    if top < 0 || queues == 0 {
        return false;
    }
    (0..=top as usize)
        .rev()
        .any(|priority| unsafe { published_head(queues + priority * QUEUE_STRIDE) }.is_some())
}

unsafe fn linked_job_waiting(slot: usize) -> bool {
    fence(Ordering::SeqCst);
    let pool = unsafe { ((slot + SLOT_POOL) as *const usize).read_volatile() };
    if pool == 0 {
        return false;
    }
    let linked = unsafe { &*((pool + POOL_LINKED) as *const AtomicUsize) }.load(Ordering::Acquire);
    unsafe { pool_has_published_job(linked) }
}

/// `LARP_PC_FUTEX_OPT` (default on; `0`: always call the system to wake a claimed worker).
fn futex_opt_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| parse_default_on(std::env::var("LARP_PC_FUTEX_OPT").ok().as_deref()))
}

/// `LARP_PC_FUTEX_WARM` (default on; `0`: lowest-slot-index wake order):
/// wakes unparked user-space spinners (`parked == 0`) before kernel sleepers, and
/// orders sleepers LIFO by timestamp so the warmest L2/L3 worker wakes first.
fn futex_warm_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| parse_default_on(std::env::var("LARP_PC_FUTEX_WARM").ok().as_deref()))
}

/// On lines of its own (two: the processor fetches them in pairs).
#[repr(align(128))]
struct Alone<T>(T);

/// How often a worker looks at its word again before it goes to the system: half a microsecond to one. (It has looked for work already, `jobs.rs`.)
const GLANCES: u32 = 32;

fn futex_glances() -> u32 {
    static COUNT: OnceLock<u32> = OnceLock::new();
    *COUNT.get_or_init(|| {
        std::env::var("LARP_JOB_FUTEX_GLANCES")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .filter(|&v| v <= 4096)
            .unwrap_or(GLANCES)
    })
}

/// How many workers are at the system's, or about to be, by the address of their word. (Two at one place: a call too many, never one too few.)
static PARKED: [Alone<AtomicU32>; 128] = [const { Alone(AtomicU32::new(0)) }; 128];
/// Per-slot invariant-TSC stamp (`_rdtsc() >> 1`) written on each isolated cache-line pair when entering glances and before parking.
static PARK_SEQ: [Alone<AtomicU64>; 128] = [const { Alone(AtomicU64::new(0)) }; 128];

fn parked_at(awake: &AtomicU32) -> &'static AtomicU32 {
    &PARKED[(awake.as_ptr() as usize / SYSDEP_SLOT_STRIDE) % PARKED.len()].0
}

fn park_seq_at(awake: &AtomicU32) -> &'static AtomicU64 {
    &PARK_SEQ[(awake.as_ptr() as usize / SYSDEP_SLOT_STRIDE) % PARK_SEQ.len()].0
}

#[inline(always)]
fn stamp_seq() -> u64 {
    // SAFETY: every x86_64 processor running this title supports RDTSC.
    (unsafe { std::arch::x86_64::_rdtsc() }) >> 1
}

fn note_linked_recheck_hit() -> u64 {
    // (Workers write it: not beside what every wake reads.)
    static HITS: Alone<AtomicU64> = Alone(AtomicU64::new(0));
    let hits = HITS.0.fetch_add(1, Ordering::Relaxed) + 1;
    if hits.is_power_of_two() {
        tracing::info!(hits, "SysDependency linked-pool recheck kept a worker awake for a queued linked-pool job");
    }
    hits
}

/// Record the sleepers in one register for the whole request. There is no
/// queue mutex here (unlike subrender). Signal each claimed word immediately:
/// a deferred signal would leave a parked worker looking awake to other
/// producers and to stall recovery. Never combine different workers' words.
fn wake_mask<'a>(
    n: usize,
    ask: i32,
    slot: impl Fn(usize) -> &'a AtomicU32,
    mut wake: impl FnMut(usize),
) -> u32 {
    debug_assert!(n <= u64::BITS as usize);
    let mut need = ask.min(n as i32);
    if need <= 0 {
        return 0;
    }
    // Pair publication with the worker's last check after clearing awake.
    fence(Ordering::SeqCst);
    let mut sleepers = 0u64;
    for i in 0..n {
        if slot(i).load(Ordering::SeqCst) == 0 {
            sleepers |= 1 << i;
        } else {
            need -= 1;
            if need == 0 {
                return 0;
            }
        }
    }
    let mut woken = 0;
    while need > 0 && sleepers != 0 {
        let i = sleepers.trailing_zeros() as usize;
        sleepers &= sleepers - 1;
        if slot(i).compare_exchange(0, 1, Ordering::SeqCst, Ordering::Relaxed).is_ok() {
            wake(i);
            woken += 1;
        }
        // A concurrent claim also covers one worker of the request.
        need -= 1;
    }
    woken
}

/// Two-tier warm wake: claims unparked user-space spinners (`parked == 0`, zero syscall,
/// ~50 ns handoff) ahead of kernel-parked sleepers, and orders sleepers LIFO by `seq`
/// so the most recently parked worker wakes first. Every successful claim still flows
/// through `wake_one` to preserve the `SeqCst` Dekker guarantee if a spinner crosses
/// into `parked` concurrently.
fn wake_mask_warm<'a>(
    n: usize,
    ask: i32,
    slot: impl Fn(usize) -> &'a AtomicU32,
    unparked: impl Fn(usize) -> bool,
    seq: impl Fn(usize) -> u64,
    mut wake: impl FnMut(usize),
) -> u32 {
    debug_assert!(n <= u64::BITS as usize);
    let mut need = ask.min(n as i32);
    if need <= 0 {
        return 0;
    }
    fence(Ordering::SeqCst);
    let mut sleepers = 0u64;
    for i in 0..n {
        if slot(i).load(Ordering::SeqCst) == 0 {
            sleepers |= 1u64 << i;
        } else {
            need -= 1;
            if need == 0 {
                return 0;
            }
        }
    }
    let mut woken = 0;
    while need > 0 && sleepers != 0 {
        let mut scan = sleepers;
        let mut best_i = scan.trailing_zeros() as usize;
        let mut best_score = 0u64;
        let mut first = true;
        while scan != 0 {
            let i = scan.trailing_zeros() as usize;
            scan &= scan - 1;
            let score = (u64::from(unparked(i)) << 63) | (seq(i) & ((1u64 << 63) - 1));
            if first || score > best_score {
                best_i = i;
                best_score = score;
                first = false;
            }
        }
        sleepers &= !(1u64 << best_i);
        if slot(best_i).compare_exchange(0, 1, Ordering::SeqCst, Ordering::Relaxed).is_ok() {
            wake(best_i);
            woken += 1;
        }
        need -= 1;
    }
    woken
}

/// `opt`: stops looking once enough are awake.
fn wake_exact<'a>(
    n: usize,
    ask: i32,
    opt: bool,
    slot: impl Fn(usize) -> &'a AtomicU32,
    mut wake: impl FnMut(usize),
) -> Option<u32> {
    if n > MAX_EXACT_SLOTS {
        return None;
    }
    let mut need = i64::from(ask).min(n as i64);
    if opt && need <= 0 {
        return Some(0);
    }
    fence(Ordering::SeqCst);
    let mut asleep = [0u8; MAX_EXACT_SLOTS];
    let mut sleepers = 0;
    for i in 0..n {
        if slot(i).load(Ordering::SeqCst) != 0 {
            need -= 1;
            if opt && need <= 0 {
                return Some(0);
            }
        } else {
            asleep[sleepers] = i as u8;
            sleepers += 1;
        }
    }
    let mut woken = 0;
    for &i in &asleep[..sleepers] {
        if need <= 0 {
            break;
        }
        let i = usize::from(i);
        if slot(i).compare_exchange(0, 1, Ordering::SeqCst, Ordering::Relaxed).is_ok() {
            wake(i);
            woken += 1;
        }
        need -= 1;
    }
    Some(woken)
}

static ORIG_SYSDEP_WAKE: AtomicUsize = AtomicUsize::new(0);
static SYSDEP_FUTEX_READY: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug)]
pub(super) enum WaitKind {
    Address,
    Event,
}

impl WaitKind {
    pub(super) fn installed(base: usize) -> Option<Self> {
        if SYSDEP_FUTEX_READY.load(Ordering::Acquire) {
            Some(Self::Address)
        } else if super::image::matches(base, SYSDEP_WAIT, &SYSDEP_WAIT_OLD) && super::joinwake::unmodified_events(base) {
            Some(Self::Event)
        } else {
            None // A mod or another hook may own the wait.
        }
    }

    /// A target of one can be satisfied entirely by a worker blocked inside
    /// a job. Claim every sleeper in a stalled pool, without running guest
    /// code on the watcher thread or changing the normal wake policy.
    ///
    /// # Safety
    /// `slots` contains `n` live workers using this wait protocol.
    pub(super) unsafe fn wake_stalled(self, slots: usize, n: u32) -> u32 {
        let mut woken = 0;
        for i in 0..n as usize {
            // SAFETY: by contract.
            let awake = unsafe { sysdep_awake(slots, i) };
            if awake.compare_exchange(0, 1, Ordering::SeqCst, Ordering::Relaxed).is_err() {
                continue;
            }
            match self {
                // No telemetry or locks under the pool lifetime guard.
                Self::Address => unsafe { WakeByAddressSingle(awake.as_ptr().cast()) },
                Self::Event => {
                    // SAFETY: the verified wait loads the kernel event at
                    // slot+0x18 and passes it directly to WaitForSingleObject.
                    let event = unsafe { ((slots + i * SYSDEP_SLOT_STRIDE + 0x18) as *const usize).read() };
                    if unsafe { windows_sys::Win32::System::Threading::SetEvent(event as _) } == 0 {
                        // No signal was delivered. Don't suppress a retry.
                        let _ = awake.compare_exchange(1, 0, Ordering::SeqCst, Ordering::Relaxed);
                        continue;
                    }
                }
            }
            woken += 1;
        }
        woken
    }
}

#[link(name = "api-ms-win-core-synch-l1-2-0", kind = "raw-dylib")]
unsafe extern "system" {
    fn WaitOnAddress(
        address: *const std::ffi::c_void,
        compare_address: *const std::ffi::c_void,
        address_size: usize,
        dw_milliseconds: u32,
    ) -> i32;
    fn WakeByAddressSingle(address: *const std::ffi::c_void);
}

/// `LARP_JOB_FUTEX` (default on; `0`/`off`/`false`/`no` keeps the title's
/// kernel events).
fn job_futex_requested(raw: Option<&str>) -> bool {
    !raw.map(str::trim).is_some_and(|v| ["0", "off", "false", "no"].iter().any(|o| v.eq_ignore_ascii_case(o)))
}

fn job_futex_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| job_futex_requested(std::env::var("LARP_JOB_FUTEX").ok().as_deref()))
}

/// The awake word of worker `i` of the slots at `slots`.
///
/// # Safety
/// `slots` is a live SysDependency worker array with more than `i` slots.
unsafe fn sysdep_awake<'a>(slots: usize, i: usize) -> &'a AtomicU32 {
    unsafe { &*((slots + i * SYSDEP_SLOT_STRIDE + SYSDEP_SLOT_AWAKE) as *const AtomicU32) }
}

/// The sleeper at this word, which the caller has just claimed, gets up.
///
/// With `opt` the system is not called for one that is not there yet. The worker says that it goes ([`parked_at`]) and then looks at its word; the
/// caller has changed the word and then looks whether it went. In the one order of all four (`SeqCst`) at least one of them sees the other.
fn wake_one(awake: &AtomicU32, opt: bool) {
    if opt && parked_at(awake).load(Ordering::SeqCst) == 0 {
        return;
    }
    super::jobs::woke((awake as *const AtomicU32) as usize, || {
        // SAFETY: only an address, by which the system finds who waits.
        unsafe { WakeByAddressSingle((awake as *const AtomicU32).cast()) }
    });
}

/// In place of `Job_PoolWakeWorkers(pool, count)`: `WakeByAddressSingle` on
/// the awake word of each sleeper claimed (0 -> 1) instead of `SetEvent` on
/// its kernel event. With `LARP_SYSDEP_EXACT_WAKE` exactly `count` minus
/// those awake are claimed (`wake_exact`).
extern "system" fn sysdep_wake_workers(pool: usize, count: i32) {
    if !SYSDEP_FUTEX_READY.load(Ordering::Acquire) || pool == 0 {
        // SAFETY: the function as it was, stored by the detour.
        let original: extern "system" fn(usize, i32) =
            unsafe { std::mem::transmute(ORIG_SYSDEP_WAKE.load(Ordering::Acquire)) };
        original(pool, count);
        return;
    }
    // SAFETY: the title's own pool.
    unsafe { wake_workers(pool, count, futex_opt_enabled()) }
}

/// # Safety
/// `pool` is a SysDependency pool: its worker array at +0, its worker count at
/// +0x14 (what the original reads).
unsafe fn wake_workers(pool: usize, mut count: i32, opt: bool) {
    // SAFETY: by contract.
    unsafe {
        let n = ((pool + 0x14) as *const u32).read() as usize;
        if n == 0 {
            return;
        }
        let slots = (pool as *const usize).read();
        if slots == 0 {
            return;
        }
        if exact_wake_enabled() {
            let optimized = opt && n <= MAX_EXACT_SLOTS && super::jobs::job_opt_enabled();
            if optimized && futex_warm_enabled() {
                wake_mask_warm(
                    n,
                    count,
                    |i| sysdep_awake(slots, i),
                    |i| parked_at(sysdep_awake(slots, i)).load(Ordering::Acquire) == 0,
                    |i| park_seq_at(sysdep_awake(slots, i)).load(Ordering::Relaxed),
                    |i| wake_one(sysdep_awake(slots, i), opt),
                );
                return;
            }
            if (!opt || optimized) && count == 1 {
                // Same publication fence and first-sleeper order as wake_exact.
                // One awake worker satisfies the request. If none is awake,
                // a lost CAS on slot zero also means demand was covered.
                fence(Ordering::SeqCst);
                for i in 0..n {
                    if sysdep_awake(slots, i).load(Ordering::SeqCst) != 0 {
                        return;
                    }
                }
                let first = sysdep_awake(slots, 0);
                if first.compare_exchange(0, 1, Ordering::SeqCst, Ordering::Relaxed).is_ok() {
                    wake_one(first, opt);
                }
                return;
            }
            if optimized {
                wake_mask(n, count, |i| sysdep_awake(slots, i), |i| wake_one(sysdep_awake(slots, i), opt));
                return;
            }
            if wake_exact(
                n,
                count,
                opt,
                |i| sysdep_awake(slots, i),
                |i| wake_one(sysdep_awake(slots, i), opt),
            )
            .is_some()
            {
                return;
            }
        }
        if count > n as i32 {
            count = n as i32;
        }
        for i in 0..n {
            count -= sysdep_awake(slots, i).load(Ordering::Acquire) as i32;
            // Awake flags are 0/1. Once covered, no later slot can
            // increase demand. Avoid touching the remaining worker lines.
            if count <= 0 {
                return;
            }
        }
        for i in 0..n {
            let awake = sysdep_awake(slots, i);
            if awake.load(Ordering::Relaxed) == 0 && awake.compare_exchange(0, 1, Ordering::SeqCst, Ordering::Relaxed).is_ok() {
                wake_one(awake, opt);
                count -= 1;
                if count <= 0 {
                    break;
                }
            }
        }
    }
}

/// In place of the worker's `WaitForSingleObject(slot.event, INFINITE)` at
/// `0x221C3B9` (`rcx` = the slot, from the call stub): a last look at the
/// linked pool, then `WaitOnAddress` on the slot's awake word. (Tequila spins
/// a moment on that word first, for as long as the render phase says. Here
/// the worker has looked on already, `jobs.rs`.)
extern "system" fn sysdep_worker_wait(slot: usize) {
    // The wait stub is installed only when the immutable futex switch is on.
    // SAFETY: `slot` is the waiting worker's own slot.
    unsafe { worker_wait(slot, futex_opt_enabled(), linked_recheck_enabled(), SYSDEP_WAIT_TIMEOUT_MS) };
}

/// Why a worker goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Up {
    /// It was claimed before it slept.
    Claimed,
    /// There is a job in the linked pool.
    Linked,
    /// It was at the system's, and somebody claimed it.
    Woken,
    /// Nobody did: the time was over (or the system let it go for nothing).
    ByItself,
}

/// # Safety
/// `slot` is the calling worker's own slot.
unsafe fn worker_wait(slot: usize, opt: bool, recheck: bool, timeout_ms: u32) -> Up {
    // SAFETY: by contract.
    let awake = unsafe { &*((slot + SYSDEP_SLOT_AWAKE) as *const AtomicU32) };
    let sleep = || {
        let zero: u32 = 0;
        // SAFETY: both words outlive the call.
        let _ = unsafe { WaitOnAddress(awake.as_ptr().cast(), (&raw const zero).cast(), 4, timeout_ms) };
    };
    // A producer may already have claimed us before we reach the stub.
    if awake.load(Ordering::Acquire) != 0 {
        return Up::Claimed;
    }
    if recheck {
        // SAFETY: by contract.
        if unsafe { linked_job_waiting(slot) } {
            awake.store(1, Ordering::SeqCst);
            note_linked_recheck_hit();
            return Up::Linked;
        }
        // The fence and linked queue walk can overlap a wake. Avoid
        // entering WaitOnAddress if the waker has already claimed us.
        if awake.load(Ordering::Acquire) != 0 {
            return Up::Claimed;
        }
    }
    if opt {
        let warm = futex_warm_enabled();
        if warm {
            park_seq_at(awake).store(stamp_seq(), Ordering::Relaxed);
        }
        for _ in 0..futex_glances() {
            std::hint::spin_loop();
            if awake.load(Ordering::Acquire) != 0 {
                return Up::Claimed;
            }
        }
        if warm {
            park_seq_at(awake).store(stamp_seq(), Ordering::Relaxed);
        }
        let parked = parked_at(awake);
        parked.fetch_add(1, Ordering::SeqCst);
        // (See `wake_one`: from here on a claim comes with a call.)
        if awake.load(Ordering::SeqCst) == 0 {
            sleep();
        }
        parked.fetch_sub(1, Ordering::SeqCst);
    } else {
        sleep();
    }
    // Timeout and spurious return must restore the word in BOTH modes.
    // Otherwise a producer can spend its only claim on a running worker.
    if awake.compare_exchange(0, 1, Ordering::SeqCst, Ordering::Acquire).is_ok() {
        // (Not counted: nobody called, and when somebody last did says nothing.)
        return Up::ByItself;
    }
    super::jobs::slept(slot + SYSDEP_SLOT_AWAKE, || ());
    Up::Woken
}

/// `mov rcx, rsi; jmp [rip+0]` and the wait's address: what the call at
/// `0x221C3B9` runs in place of `mov rcx, [rsi+18h]; call 0x1784d0`.
fn sysdep_wait_stub(wait: usize) -> Vec<u8> {
    let mut stub = vec![0x48, 0x89, 0xF1, 0xFF, 0x25, 0, 0, 0, 0];
    stub.extend((wait as u64).to_le_bytes());
    stub
}

/// Replaces the title's SysDependency worker events with a user-space futex
/// (`LARP_JOB_FUTEX`, default on) in the retail image at `base`: the wake
/// at `0x4DA4240` and the wait at `0x221C3B9`, both or neither (the wake
/// falls back to the title's `SetEvent` while the wait is not placed).
/// Whether both are in. Call after `joinwake::install` (it checks the wake's
/// bytes) and before the title runs.
pub(super) fn install(blake3_hex: &str, base: usize) -> bool {
    if !blake3_hex.eq_ignore_ascii_case(crate::title::BUILD) {
        tracing::debug!("SysDependency futex: none for this build");
        return false;
    }
    if !job_futex_enabled() {
        tracing::info!("SysDependency futex: off (LARP_JOB_FUTEX=0)");
        return false;
    }
    let stub = sysdep_wait_stub(sysdep_worker_wait as *const () as usize);
    // SAFETY: the retail image (its hash) mapped at `base`, before any title
    // thread runs; both the detour and the stub compare their bytes first.
    unsafe {
        if let Err(e) = larp_loader::detour(
            base + SYSDEP_WAKE,
            &SYSDEP_WAKE_ENTRY,
            &[],
            sysdep_wake_workers as *const () as usize,
            &ORIG_SYSDEP_WAKE,
        ) {
            tracing::warn!("SysDependency futex: wake detour not placed: {e}");
            return false;
        }
        if let Err(e) = larp_loader::call_stub(base + SYSDEP_WAIT, &SYSDEP_WAIT_OLD, &stub) {
            tracing::warn!("SysDependency futex: wait stub not placed ({e}); wakes stay on the title's events");
            return false;
        }
    }
    SYSDEP_FUTEX_READY.store(true, Ordering::Release);
    tracing::info!(
        exact_wake = exact_wake_enabled(),
        linked_recheck = linked_recheck_enabled(),
        opt = futex_opt_enabled(),
        warm = futex_warm_enabled(),
        glances = futex_glances(),
        "SysDependency futex: installed (LARP_JOB_FUTEX=1)"
    );
    true
}

#[cfg(test)]
pub(crate) mod sysdep_fake {
    use std::cell::UnsafeCell;

    const SLOT_POOL: usize = 0x08;
    const SLOT_AWAKE: usize = 0x10;
    const POOL_QUEUES: usize = 0x08;
    const POOL_TOP_PRIORITY: usize = 0x18;
    const POOL_LINKED: usize = 0x30;
    const QUEUE_STRIDE: usize = 0x6008;
    const QUEUE_DEQUEUE: usize = 0x04;
    const QUEUE_SEQS: usize = 0x08;
    const QUEUE_ITEMS: usize = 0x2008;
    pub(crate) const QUEUE_SLOTS: u32 = 2048;

    struct Words(Box<[UnsafeCell<u64>]>);

    impl Words {
        fn new(count: usize) -> Self {
            Self((0..count).map(|_| UnsafeCell::new(0)).collect())
        }

        fn at(&self) -> usize {
            UnsafeCell::raw_get(self.0.as_ptr()) as usize
        }
    }

    fn read_u32(at: usize) -> u32 {
        unsafe { (at as *const u32).read_volatile() }
    }

    fn write_u32(at: usize, value: u32) {
        unsafe { (at as *mut u32).write_volatile(value) }
    }

    fn write_u64(at: usize, value: u64) {
        unsafe { (at as *mut u64).write_volatile(value) }
    }

    fn seq_at(queue: usize, pos: u32) -> usize {
        queue + QUEUE_SEQS + 4 * (pos % QUEUE_SLOTS) as usize
    }

    fn item_at(queue: usize, pos: u32) -> usize {
        queue + QUEUE_ITEMS + 8 * (pos % QUEUE_SLOTS) as usize
    }

    pub(crate) struct Pool {
        words: Words,
        queues: Words,
    }

    impl Pool {
        pub(crate) fn new(top: i32) -> Self {
            let count = usize::try_from(top + 1).unwrap_or(0).max(1);
            let pool = Self { words: Words::new(8), queues: Words::new(count * QUEUE_STRIDE / 8) };
            for queue in 0..count {
                for i in 0..QUEUE_SLOTS {
                    write_u32(seq_at(pool.queue(queue), i), i);
                }
            }
            write_u64(pool.at() + POOL_QUEUES, pool.queues.at() as u64);
            pool.set_top(top);
            pool
        }

        pub(crate) fn at(&self) -> usize {
            self.words.at()
        }

        fn queue(&self, priority: usize) -> usize {
            self.queues.at() + priority * QUEUE_STRIDE
        }

        pub(crate) fn set_top(&self, top: i32) {
            write_u32(self.at() + POOL_TOP_PRIORITY, top as u32);
        }

        pub(crate) fn clear_queues(&self) {
            write_u64(self.at() + POOL_QUEUES, 0);
        }

        pub(crate) fn link_to(&self, other: Option<&Pool>) {
            write_u64(self.at() + POOL_LINKED, other.map_or(0, |p| p.at() as u64));
        }

        pub(crate) fn reserve(&self, priority: usize) -> u32 {
            let queue = self.queue(priority);
            let pos = read_u32(queue);
            assert_eq!(read_u32(seq_at(queue, pos)), pos);
            write_u32(queue, pos.wrapping_add(1));
            pos
        }

        pub(crate) fn publish(&self, priority: usize, pos: u32, job: u64) {
            let queue = self.queue(priority);
            write_u64(item_at(queue, pos), job);
            write_u32(seq_at(queue, pos), pos.wrapping_add(1));
        }

        pub(crate) fn push(&self, priority: usize, job: u64) {
            let pos = self.reserve(priority);
            self.publish(priority, pos, job);
        }

        pub(crate) fn pop(&self, priority: usize) -> Option<u64> {
            let queue = self.queue(priority);
            let pos = read_u32(queue + QUEUE_DEQUEUE);
            if read_u32(seq_at(queue, pos)) != pos.wrapping_add(1) {
                return None;
            }
            write_u32(queue + QUEUE_DEQUEUE, pos.wrapping_add(1));
            let job = unsafe { (item_at(queue, pos) as *const u64).read_volatile() };
            write_u32(seq_at(queue, pos), pos.wrapping_add(QUEUE_SLOTS));
            Some(job)
        }
    }

    pub(crate) struct Worker {
        words: Words,
    }

    impl Worker {
        pub(crate) fn of(pool: Option<&Pool>) -> Self {
            let worker = Self { words: Words::new(8) };
            write_u64(worker.at() + SLOT_POOL, pool.map_or(0, |p| p.at() as u64));
            worker
        }

        pub(crate) fn at(&self) -> usize {
            self.words.at()
        }

        pub(crate) fn awake(&self) -> u32 {
            read_u32(self.at() + SLOT_AWAKE)
        }

        pub(crate) fn set_awake(&self, value: u32) {
            write_u32(self.at() + SLOT_AWAKE, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    fn linked_pair(top: i32) -> (sysdep_fake::Pool, sysdep_fake::Pool, sysdep_fake::Worker) {
        let local = sysdep_fake::Pool::new(top);
        let linked = sysdep_fake::Pool::new(top);
        local.link_to(Some(&linked));
        let worker = sysdep_fake::Worker::of(Some(&local));
        (local, linked, worker)
    }

    #[test]
    fn linked_recheck_sees_a_published_linked_job_at_every_priority() {
        for priority in 0..=3usize {
            let (_local, linked, worker) = linked_pair(3);
            assert!(!unsafe { linked_job_waiting(worker.at()) });
            linked.push(priority, 0x1000 + priority as u64);
            assert!(unsafe { linked_job_waiting(worker.at()) }, "priority {priority}");
            assert_eq!(linked.pop(priority), Some(0x1000 + priority as u64));
            assert!(!unsafe { linked_job_waiting(worker.at()) }, "priority {priority} after pop");
        }
    }

    #[test]
    fn linked_recheck_ignores_a_reserved_slot_the_guest_pop_cannot_take_yet() {
        let (_local, linked, worker) = linked_pair(2);
        let pos = linked.reserve(1);
        assert!(!unsafe { linked_job_waiting(worker.at()) });
        assert_eq!(linked.pop(1), None);
        linked.publish(1, pos, 7);
        assert!(unsafe { linked_job_waiting(worker.at()) });
        assert_eq!(linked.pop(1), Some(7));
    }

    #[test]
    fn linked_recheck_looks_only_at_the_linked_pool_while_linked() {
        let (local, linked, worker) = linked_pair(1);
        local.push(0, 1);
        assert!(!unsafe { linked_job_waiting(worker.at()) });
        linked.push(0, 2);
        local.link_to(None);
        assert!(!unsafe { linked_job_waiting(worker.at()) });
        local.link_to(Some(&linked));
        assert!(unsafe { linked_job_waiting(worker.at()) });
        let orphan = sysdep_fake::Worker::of(None);
        assert!(!unsafe { linked_job_waiting(orphan.at()) });
    }

    #[test]
    fn linked_recheck_follows_the_queue_across_its_ring_wrap() {
        let (_local, linked, worker) = linked_pair(0);
        for job in 0..(3 * u64::from(sysdep_fake::QUEUE_SLOTS) + 5) {
            linked.push(0, job);
            assert!(unsafe { linked_job_waiting(worker.at()) }, "job {job}");
            assert_eq!(linked.pop(0), Some(job));
            assert!(!unsafe { linked_job_waiting(worker.at()) }, "job {job} after pop");
        }
    }

    #[test]
    fn linked_recheck_scans_every_queue_up_to_the_pool_top_priority() {
        let (_local, linked, worker) = linked_pair(19);
        linked.push(19, 5);
        assert!(unsafe { linked_job_waiting(worker.at()) });
        assert_eq!(linked.pop(19), Some(5));
        assert!(!unsafe { linked_job_waiting(worker.at()) });
    }

    #[test]
    fn linked_recheck_declines_a_pool_without_queues() {
        let (_local, linked, worker) = linked_pair(1);
        linked.push(1, 9);
        linked.set_top(0);
        assert!(!unsafe { linked_job_waiting(worker.at()) });
        linked.set_top(-1);
        assert!(!unsafe { linked_job_waiting(worker.at()) });
        linked.set_top(1);
        assert!(unsafe { linked_job_waiting(worker.at()) });
        linked.clear_queues();
        assert!(!unsafe { linked_job_waiting(worker.at()) });
        assert!(!unsafe { pool_has_published_job(0) });
    }

    #[test]
    fn exact_wake_and_recheck_default_on_with_zero_fallback() {
        for value in [None, Some(""), Some("1"), Some("on"), Some("typo")] {
            assert!(parse_default_on(value), "{value:?}");
        }
        for value in [Some("0"), Some(" OFF "), Some("false"), Some("no")] {
            assert!(!parse_default_on(value), "{value:?}");
        }
    }

    fn slots(awake: &[u32]) -> Vec<AtomicU32> {
        awake.iter().map(|&a| AtomicU32::new(a)).collect()
    }

    fn woken_by(awake: &[u32], ask: i32) -> (Option<u32>, Vec<usize>, Vec<u32>) {
        let s = slots(awake);
        let mut hit = Vec::new();
        let r = wake_exact(s.len(), ask, false, |i| &s[i], |i| hit.push(i));
        (r, hit, s.iter().map(|a| a.load(Ordering::SeqCst)).collect())
    }

    #[test]
    fn exact_wake_claims_only_ask_minus_awake_sleepers() {
        assert_eq!(woken_by(&[1, 0, 0, 1, 0], 2), (Some(0), vec![], vec![1, 0, 0, 1, 0]));
        assert_eq!(woken_by(&[1, 0, 0, 1, 0], 4), (Some(2), vec![1, 2], vec![1, 1, 1, 1, 0]));
        assert_eq!(woken_by(&[1, 0, 0, 1, 0], 99), (Some(3), vec![1, 2, 4], vec![1; 5]));
        assert_eq!(woken_by(&[0, 0, 0], 0), (Some(0), vec![], vec![0, 0, 0]));
        assert_eq!(woken_by(&[0, 0, 0], -3), (Some(0), vec![], vec![0, 0, 0]));
        assert_eq!(woken_by(&[], 5), (Some(0), vec![], vec![]));
    }

    #[test]
    fn exact_wake_counts_a_slot_that_woke_after_the_scan_toward_the_ask() {
        let s = slots(&[0, 0, 0]);
        let calls = std::cell::Cell::new(0);
        let mut hit = Vec::new();
        let woken = wake_exact(
            s.len(),
            1,
            false,
            |i| {
                if calls.replace(calls.get() + 1) == s.len() {
                    s[i].store(1, Ordering::SeqCst);
                }
                &s[i]
            },
            |i| hit.push(i),
        );
        assert_eq!(woken, Some(0));
        assert!(hit.is_empty());
        assert_eq!([1u32, 0, 0], [0, 1, 2].map(|i| s[i].load(Ordering::SeqCst)));
    }

    #[test]
    fn exact_wake_declines_pools_larger_than_its_table() {
        let s = slots(&[0; MAX_EXACT_SLOTS + 1]);
        let mut calls = 0;
        assert_eq!(wake_exact(s.len(), 1, true, |i| &s[i], |_| calls += 1), None);
        assert_eq!(calls, 0);
        assert!(s.iter().all(|a| a.load(Ordering::SeqCst) == 0));
    }

    /// Nobody is judged by the clock. A worker that sleeps while there is work says nothing: those that are awake may not have had their turn yet.
    /// And `park` may return for nothing, on Windows also when somebody wakes another address that falls into the same of its 128 groups.
    /// A wake is lost when there is work and each worker sleeps after a last look that found none. Only the waker ends that, so it stays to be seen.
    #[test]
    fn exact_wake_with_dekker_fence_never_loses_a_wake_under_contention() {
        const WORKERS: usize = 12;
        #[derive(Default)]
        struct Worker {
            awake: AtomicU32,
            signaled: AtomicBool,
            /// Its last look, after it said that it sleeps, found nothing.
            asleep: AtomicBool,
        }
        #[derive(Default)]
        struct Shared {
            workers: [Worker; WORKERS],
            pushed: AtomicUsize,
            taken: AtomicUsize,
            unsignaled: AtomicUsize,
            done: AtomicBool,
        }
        impl Shared {
            fn take(&self) -> bool {
                let more = |t| (t < self.pushed.load(Ordering::SeqCst)).then_some(t + 1);
                self.taken.try_update(Ordering::SeqCst, Ordering::SeqCst, more).is_ok()
            }

            fn work(&self, worker: &Worker) {
                while !self.done.load(Ordering::SeqCst) {
                    if self.take() {
                        continue;
                    }
                    worker.signaled.store(false, Ordering::SeqCst);
                    worker.awake.swap(0, Ordering::SeqCst);
                    if self.take() {
                        worker.awake.store(1, Ordering::SeqCst);
                        continue;
                    }
                    worker.asleep.store(true, Ordering::SeqCst);
                    while worker.awake.load(Ordering::SeqCst) == 0 && !self.done.load(Ordering::SeqCst) {
                        std::thread::park();
                    }
                    // (`park` may have returned for nothing: whoever is claimed has to be signaled too.)
                    while worker.awake.load(Ordering::SeqCst) != 0 && !worker.signaled.load(Ordering::SeqCst) {
                        if self.done.load(Ordering::SeqCst) {
                            self.unsignaled.fetch_add(1, Ordering::SeqCst);
                            break;
                        }
                        std::thread::yield_now();
                    }
                    worker.asleep.store(false, Ordering::SeqCst);
                }
            }

            /// Waits until all work is taken, with `rest` also until all sleep again. An error if a wake was lost.
            fn settles(&self, rest: bool) -> Result<(), String> {
                let since = std::time::Instant::now();
                loop {
                    // The word first: a worker takes `asleep` back before it clears the word for its next sleep.
                    let asleep = |w: &Worker| w.awake.load(Ordering::SeqCst) == 0 && w.asleep.load(Ordering::SeqCst);
                    let all_asleep = self.workers.iter().all(asleep);
                    let left = self.pushed.load(Ordering::SeqCst) - self.taken.load(Ordering::SeqCst);
                    if left == 0 && (all_asleep || !rest) {
                        return Ok(());
                    }
                    if all_asleep {
                        return Err(format!("every worker sleeps, and {left} jobs are left"));
                    }
                    // Only for one that never comes, so that the test ends then too.
                    if since.elapsed() > Duration::from_secs(60) {
                        return Err(format!("a worker that was claimed did not come, {left} jobs are left"));
                    }
                    std::thread::yield_now();
                }
            }
        }

        let shared = Arc::new(Shared::default());
        shared.workers.iter().for_each(|w| w.awake.store(1, Ordering::SeqCst));
        let handles: Vec<_> = (0..WORKERS)
            .map(|i| {
                let shared = Arc::clone(&shared);
                std::thread::spawn(move || shared.work(&shared.workers[i]))
            })
            .collect();
        // First several jobs at a time, which overlap. Then one at a time, as the workers that took the last one go to sleep: there
        // the fence counts. (Without it an optimized build fails here in about half of the runs, a debug build seldom.)
        let stress = || {
            let mut woken_total = 0;
            for (batches, most, settle_every, pauses) in [(4_000, 5, 8, 400), (20_000, 1, 1, 32)] {
                let since = std::time::Instant::now();
                for batch in 0..batches {
                    // (A busy PC gets fewer of them, not another verdict.)
                    if batch % 64 == 0 && since.elapsed() > Duration::from_secs(2) {
                        break;
                    }
                    let from_rest = batch % 64 == 0;
                    if from_rest {
                        shared.settles(true)?;
                    }
                    let k = 1 + batch % most;
                    shared.pushed.store(shared.pushed.load(Ordering::Relaxed) + k, Ordering::Relaxed);
                    let woken = wake_exact(WORKERS, k as i32, true, |i| &shared.workers[i].awake, |i| {
                        shared.workers[i].signaled.store(true, Ordering::SeqCst);
                        handles[i].thread().unpark();
                    })
                    .unwrap() as usize;
                    if woken > k || from_rest && woken != k {
                        return Err(format!("{woken} woken for {k} jobs, all asleep before: {from_rest}"));
                    }
                    woken_total += woken;
                    for _ in 0..(batch * 37) % pauses {
                        std::hint::spin_loop();
                    }
                    if batch % settle_every == 0 {
                        shared.settles(false)?;
                    }
                }
            }
            shared.settles(true).map(|()| woken_total)
        };
        let result = stress();
        shared.done.store(true, Ordering::SeqCst);
        handles.iter().for_each(|h| h.thread().unpark());
        handles.into_iter().for_each(|h| h.join().unwrap());
        println!("exact wake stress: pushed={} woken={result:?}", shared.pushed.load(Ordering::SeqCst));
        assert!(result.is_ok(), "a wake was lost: {result:?}");
        assert_eq!(shared.unsignaled.load(Ordering::SeqCst), 0, "a claimed worker was not signaled");
    }

    #[test]
    fn sysdep_sites_are_the_ones_larp_more_better_verified() {
        // The wait's call is to the title's WaitForSingleObject thunk.
        assert_eq!(SYSDEP_WAIT_OLD[..4], [0x48, 0x8B, 0x4E, 0x18], "mov rcx, [rsi+18h]");
        assert_eq!(SYSDEP_WAIT_OLD[4], 0xE8);
        let rel = i32::from_le_bytes(SYSDEP_WAIT_OLD[5..].try_into().unwrap());
        assert_eq!((SYSDEP_WAIT as i64 + 9 + i64::from(rel)) as usize, SYSDEP_WAIT_THUNK);
        // The wake's prologue reads the worker count the replacement reads.
        assert_eq!(SYSDEP_WAKE_ENTRY[10..13], [0x8B, 0x71, 0x14], "mov esi, [rcx+14h]");
        // The stub: mov rcx, rsi; jmp [rip+0]; the wait's address.
        let stub = sysdep_wait_stub(0x1122_3344_5566_7788);
        assert_eq!(stub[..9], [0x48, 0x89, 0xF1, 0xFF, 0x25, 0, 0, 0, 0]);
        assert_eq!(u64::from_le_bytes(stub[9..].try_into().unwrap()), 0x1122_3344_5566_7788);
        assert_eq!(stub.len(), 17);
    }

    #[test]
    fn futex_wake_claims_sleepers_and_wakes_them_once() {
        if !job_futex_enabled() {
            return;
        }
        #[repr(C, align(64))]
        struct Slot {
            pad: [u32; 4],
            awake: AtomicU32,
            rest: [u32; 11],
        }
        let slots: Vec<Slot> = [1u32, 0, 0, 1, 0]
            .iter()
            .map(|&a| Slot { pad: [0; 4], awake: AtomicU32::new(a), rest: [0; 11] })
            .collect();
        assert_eq!(std::mem::size_of::<Slot>(), SYSDEP_SLOT_STRIDE);
        #[repr(C)]
        struct Pool {
            slots: usize,
            pad: [u32; 3],
            n: u32,
        }
        let pool = Pool { slots: slots.as_ptr() as usize, pad: [0; 3], n: slots.len() as u32 };
        assert_eq!(std::mem::offset_of!(Pool, n), 0x14);
        SYSDEP_FUTEX_READY.store(true, Ordering::Release);
        // Ask for 4: two are awake, so two sleepers are claimed.
        sysdep_wake_workers(&raw const pool as usize, 4);
        let awake: Vec<u32> = slots.iter().map(|s| s.awake.load(Ordering::SeqCst)).collect();
        assert_eq!(awake.iter().sum::<u32>(), 4, "{awake:?}");
        // Ask for 2 with four awake: nobody more.
        sysdep_wake_workers(&raw const pool as usize, 2);
        assert_eq!(slots.iter().map(|s| s.awake.load(Ordering::SeqCst)).sum::<u32>(), 4);
        // A single request must notice an awake worker even at the tail.
        for slot in &slots {
            slot.awake.store(0, Ordering::SeqCst);
        }
        slots[4].awake.store(1, Ordering::SeqCst);
        sysdep_wake_workers(&raw const pool as usize, 1);
        assert_eq!(slots.iter().map(|s| s.awake.load(Ordering::SeqCst)).sum::<u32>(), 1);
        slots[4].awake.store(0, Ordering::SeqCst);
        sysdep_wake_workers(&raw const pool as usize, 1);
        assert_eq!(slots[0].awake.load(Ordering::SeqCst), 1);
        assert_eq!(slots.iter().map(|s| s.awake.load(Ordering::SeqCst)).sum::<u32>(), 1);
        SYSDEP_FUTEX_READY.store(false, Ordering::Release);
    }

    mod linked_recheck {
        use super::super::sysdep_fake::{Pool, Worker};
        use super::super::{Up, worker_wait};

        fn sleeper(linked: &Pool) -> (Pool, Worker) {
            let local = Pool::new(1);
            local.link_to(Some(linked));
            let worker = Worker::of(Some(&local));
            worker.set_awake(0);
            (local, worker)
        }

        #[test]
        fn a_worker_about_to_sleep_stays_awake_for_a_published_linked_job() {
            for opt in [false, true] {
                let linked = Pool::new(1);
                let (_local, worker) = sleeper(&linked);
                linked.push(1, 0xABC);
                assert_eq!(unsafe { worker_wait(worker.at(), opt, true, 50) }, Up::Linked);
                assert_eq!(worker.awake(), 1);
                assert_eq!(linked.pop(1), Some(0xABC));
            }
        }

        #[test]
        fn a_worker_with_only_an_unpublished_linked_slot_goes_to_sleep() {
            for opt in [false, true] {
                let linked = Pool::new(1);
                let (_local, worker) = sleeper(&linked);
                let _pos = linked.reserve(0);
                // Sleeps until the backstop timeout: nobody wakes it.
                assert_eq!(unsafe { worker_wait(worker.at(), opt, true, 50) }, Up::ByItself);
                assert_eq!(worker.awake(), 1);
            }
        }

        #[test]
        fn a_worker_whose_pool_is_unlinked_goes_to_sleep() {
            for opt in [false, true] {
                let linked = Pool::new(1);
                let (local, worker) = sleeper(&linked);
                linked.push(0, 1);
                local.link_to(None);
                assert_eq!(unsafe { worker_wait(worker.at(), opt, true, 50) }, Up::ByItself);
            }
        }
    }

    #[test]
    fn enough_awake_ends_the_look() {
        let by = |awake: &[u32], ask| {
            let s = slots(awake);
            let (looked, mut hit) = (std::cell::Cell::new(0), Vec::new());
            let woken = wake_exact(s.len(), ask, true, |i| (&s[i], looked.set(looked.get() + 1)).0, |i| hit.push(i));
            (woken, hit, looked.get())
        };
        assert_eq!(by(&[1, 0, 0, 0], 1), (Some(0), vec![], 1));
        assert_eq!(by(&[0, 1, 1, 0], 2), (Some(0), vec![], 3));
        assert_eq!(by(&[0, 0], 0), (Some(0), vec![], 0));
        assert_eq!(by(&[0, 0, 0], 2).1, [0, 1]);
    }

    /// Whatever the workers' words are, the same ones are woken as before.
    #[test]
    fn the_same_are_woken_with_and_without_it() {
        for bits in 0u32..64 {
            let awake: Vec<u32> = (0..6).map(|i| bits >> i & 1).collect();
            for ask in -1..=8 {
                let s = slots(&awake);
                let mut hit = Vec::new();
                let woken = wake_exact(6, ask, true, |i| &s[i], |i| hit.push(i));
                let after = s.iter().map(|a| a.load(Ordering::SeqCst)).collect();
                assert_eq!((woken, hit, after), woken_by(&awake, ask), "{awake:?} {ask}");
            }
        }
    }

    #[test]
    fn mask_matches_exact_wake_including_the_last_slot_and_racing_claims() {
        for bits in 0u32..256 {
            let awake: Vec<u32> = (0..8).map(|i| bits >> i & 1).collect();
            for ask in -1..=9 {
                let s = slots(&awake);
                let mut hit = Vec::new();
                let woken = wake_mask(s.len(), ask, |i| &s[i], |i| hit.push(i));
                let after = s.iter().map(|a| a.load(Ordering::SeqCst)).collect();
                assert_eq!((Some(woken), hit, after), woken_by(&awake, ask));
            }
        }
        let s = slots(&[0; 64]);
        let mut hit = Vec::new();
        let woken = wake_mask(64, 64, |i| &s[i], |i| {
            hit.push(i);
            if i == 0 {
                s[1].store(1, Ordering::SeqCst);
            }
        });
        assert_eq!(woken, 63);
        assert_eq!(hit, (0..64).filter(|&i| i != 1).collect::<Vec<_>>());
    }

    #[test]
    fn the_counts_of_the_parked_have_lines_of_their_own() {
        assert_eq!((size_of_val(&PARKED[0]), align_of_val(&PARKED[0])), (128, 128));
        // Neighbours in the engine's array do not share one.
        let crew = Crew::new(13);
        let mut each: Vec<_> = (0..13).map(|i| parked_at(crew.awake(i)).as_ptr() as usize).collect();
        each.sort_unstable();
        assert!(each.windows(2).all(|w| w[1] - w[0] >= 128));
    }

    /// A pool with workers that do as the engine's: take, say that they sleep, look again, sleep.
    struct Crew {
        /// Slots of 0x40 bytes, on lines of their own.
        slots: Vec<[AtomicU64; 8]>,
        pool: Box<[AtomicU64; 8]>,
        pushed: AtomicUsize,
        taken: AtomicUsize,
        done: AtomicBool,
    }

    impl Crew {
        fn new(n: usize) -> Arc<Crew> {
            let crew = Crew {
                slots: (0..n).map(|_| Default::default()).collect(),
                pool: Default::default(),
                pushed: AtomicUsize::new(0),
                taken: AtomicUsize::new(0),
                done: AtomicBool::new(false),
            };
            crew.pool[0].store(crew.slots.as_ptr() as u64, Ordering::Relaxed);
            // The number of workers at +0x14.
            crew.pool[2].store((n as u64) << 32, Ordering::Relaxed);
            for i in 0..n {
                crew.slots[i][SLOT_POOL / 8].store(crew.pool.as_ptr() as u64, Ordering::Relaxed);
                crew.awake(i).store(1, Ordering::SeqCst);
            }
            Arc::new(crew)
        }

        fn awake(&self, i: usize) -> &AtomicU32 {
            unsafe { sysdep_awake(self.slots.as_ptr() as usize, i) }
        }

        fn wake(&self, count: i32, opt: bool) {
            unsafe { wake_workers(self.pool.as_ptr() as usize, count, opt) }
        }

        fn take(&self) -> bool {
            let more = |t| (t < self.pushed.load(Ordering::SeqCst)).then_some(t + 1);
            self.taken.try_update(Ordering::SeqCst, Ordering::SeqCst, more).is_ok()
        }

        fn works(self: &Arc<Self>, i: usize, opt: bool, timeout_ms: u32) -> std::thread::JoinHandle<()> {
            let crew = Arc::clone(self);
            std::thread::spawn(move || {
                while !crew.done.load(Ordering::SeqCst) {
                    if crew.take() {
                        continue;
                    }
                    crew.awake(i).swap(0, Ordering::SeqCst);
                    if crew.take() || crew.done.load(Ordering::SeqCst) {
                        crew.awake(i).store(1, Ordering::SeqCst);
                        continue;
                    }
                    unsafe { worker_wait(crew.slots[i].as_ptr() as usize, opt, true, timeout_ms) };
                }
            })
        }

        fn all_taken(&self) -> bool {
            let since = std::time::Instant::now();
            while self.taken.load(Ordering::SeqCst) < self.pushed.load(Ordering::SeqCst) {
                if since.elapsed() > Duration::from_secs(10) {
                    return false;
                }
                std::thread::yield_now();
            }
            true
        }

        /// Nobody is claimed and still asleep: each that was woken came, found nothing more, and sleeps again.
        fn all_came(&self) -> bool {
            let since = std::time::Instant::now();
            while (0..self.slots.len()).any(|i| self.awake(i).load(Ordering::SeqCst) != 0) {
                if since.elapsed() > Duration::from_secs(10) {
                    return false;
                }
                std::thread::yield_now();
            }
            true
        }

        fn ends(&self, handles: Vec<std::thread::JoinHandle<()>>) {
            self.done.store(true, Ordering::SeqCst);
            while handles.iter().any(|h| !h.is_finished()) {
                for i in 0..self.slots.len() {
                    self.awake(i).store(1, Ordering::SeqCst);
                    wake_one(self.awake(i), false);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            handles.into_iter().for_each(|h| h.join().unwrap());
        }
    }

    /// The backstop is a minute here, so one lost wake is seen: its job is never taken, or the
    /// worker it was for stays claimed. (That a wait ends early is no fault. The call of a waker that was held up may meet the worker's next sleep.)
    #[test]
    fn no_wake_is_lost_between_workers_and_wakers() {
        const MINUTE: u32 = 60_000;
        // (The last: workers with it and wakers that always call, as before it.)
        for (opt, calls, workers, wakers) in
            [(false, false, 6, 1), (true, true, 1, 1), (true, true, 6, 1), (true, true, 6, 3), (false, false, 6, 3), (true, false, 6, 1)]
        {
            let crew = Crew::new(workers);
            let handles: Vec<_> = (0..workers).map(|i| crew.works(i, opt, MINUTE)).collect();
            let all: Vec<_> = (0..wakers)
                .map(|w| {
                    let crew = Arc::clone(&crew);
                    std::thread::spawn(move || {
                        for batch in 0..6_000usize {
                            let k = 1 + (batch + w) % 4;
                            crew.pushed.fetch_add(k, Ordering::SeqCst);
                            crew.wake(k as i32, calls);
                            // Every length of pause, so that the wake meets a worker at each step on its way to sleep.
                            for _ in 0..(batch * 37) % 400 {
                                std::hint::spin_loop();
                            }
                            if batch % 8 == 0 && !crew.all_taken() {
                                return false;
                            }
                        }
                        crew.all_taken()
                    })
                })
                .collect();
            let fine = all.into_iter().all(|h| h.join().unwrap());
            let came = crew.all_came();
            crew.ends(handles);
            assert!(fine && came, "a wake was lost: opt {opt} {calls}, {workers} workers, {wakers} wakers, jobs taken {fine}, workers up {came}");
        }
    }

    #[test]
    fn blocked_worker_covers_the_normal_target_but_cannot_strand_a_dependency() {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
        use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

        // Slot zero remains awake inside a job waiting for the helper's
        // result. Exercise signals on both sides of the actual kernel wait.
        const ROUNDS: usize = 1_000;
        for (kind, opt) in [(WaitKind::Address, true), (WaitKind::Address, false), (WaitKind::Event, false)] {
            let crew = Crew::new(2);
            let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) } as usize;
            assert_ne!(event, 0);
            crew.slots[1][0x18 / 8].store(event as u64, Ordering::Relaxed);
            let (ready, announced) = std::sync::mpsc::sync_channel(0);
            let (done, completed) = std::sync::mpsc::sync_channel(0);
            let worker = Arc::clone(&crew);
            let helper = std::thread::spawn(move || {
                for _ in 0..ROUNDS {
                    worker.awake(1).swap(0, Ordering::SeqCst);
                    assert!(!worker.take());
                    ready.send(()).unwrap();
                    match kind {
                        WaitKind::Address => {
                            // Too long for a timeout to satisfy the test.
                            unsafe { worker_wait(worker.slots[1].as_ptr() as usize, opt, false, 10_000) };
                        }
                        WaitKind::Event => {
                            assert_eq!(unsafe { WaitForSingleObject(event as _, 10_000) }, WAIT_OBJECT_0);
                        }
                    }
                    assert_eq!(worker.awake(1).load(Ordering::Acquire), 1);
                    assert!(worker.take());
                    done.send(()).unwrap();
                }
            });
            for round in 0..ROUNDS {
                announced.recv_timeout(Duration::from_secs(3)).unwrap();
                crew.pushed.fetch_add(1, Ordering::SeqCst);
                crew.wake(1, opt);
                assert_eq!(crew.awake(1).load(Ordering::SeqCst), 0, "target already covered");
                if round % 2 == 0 {
                    std::thread::yield_now();
                }
                assert_eq!(unsafe { kind.wake_stalled(crew.slots.as_ptr() as usize, 2) }, 1);
                completed.recv_timeout(Duration::from_secs(3)).unwrap();
            }
            helper.join().unwrap();
            unsafe { CloseHandle(event as _) };
            assert_eq!(crew.taken.load(Ordering::SeqCst), ROUNDS);
        }
    }

    #[test]
    fn one_that_got_up_by_itself_is_not_taken_for_a_sleeper() {
        for opt in [false, true] {
            let crew = Crew::new(2);
            crew.awake(0).store(0, Ordering::SeqCst);
            crew.awake(1).store(0, Ordering::SeqCst);
            assert_eq!(unsafe { worker_wait(crew.slots[1].as_ptr() as usize, opt, true, 1) }, Up::ByItself);
            // The second works now, and one is enough in either mode.
            crew.wake(1, opt);
            let awake = [0, 1].map(|i| crew.awake(i).load(Ordering::SeqCst));
            assert_eq!(awake, [0, 1]);
        }
    }

    #[test]
    #[ignore = "measurement: run in an optimized test build with --nocapture"]
    fn job_wake_scan_cost() {
        let crew = Crew::new(8);
        for ask in [1, 4, 8] {
            let mut samples = [0; 9];
            for sample in &mut samples {
                let start = std::time::Instant::now();
                for _ in 0..100_000 {
                    // Two already awake. The others have not entered the OS.
                    for i in 2..8 {
                        crew.awake(i).store(0, Ordering::Relaxed);
                    }
                    crew.wake(std::hint::black_box(ask), true);
                }
                *sample = start.elapsed().as_nanos();
            }
            samples.sort_unstable();
            assert_eq!((0..8).map(|i| crew.awake(i).load(Ordering::Relaxed)).sum::<u32>(), ask.max(2) as u32);
            println!("wake ask={ask} including reset {:.2} ns", samples[4] as f64 / 100_000.0);
        }
    }

    #[test]
    fn a_claimed_worker_does_not_go_to_the_system() {
        for opt in [false, true] {
            let crew = Crew::new(1);
            crew.awake(0).store(0, Ordering::SeqCst);
            crew.wake(1, opt);
            assert_eq!(unsafe { worker_wait(crew.slots[0].as_ptr() as usize, opt, true, 60_000) }, Up::Claimed);
        }
    }

    /// `cargo test ... -- --ignored --nocapture how_long_a_wake_takes`
    #[test]
    #[ignore = "a measurement"]
    fn how_long_a_wake_takes() {
        for gap in [0u32, 200, 1_000, 4_000] {
            for round in 0..3 {
                for opt in [false, true] {
                    let crew = Crew::new(6);
                    let handles: Vec<_> = (0..6).map(|i| crew.works(i, opt, 50)).collect();
                    let (mut to_job, mut to_caller) = (Vec::new(), Vec::new());
                    for _ in 0..5_000 {
                        for _ in 0..gap {
                            std::hint::spin_loop();
                        }
                        let at = std::time::Instant::now();
                        crew.pushed.fetch_add(1, Ordering::SeqCst);
                        crew.wake(1, opt);
                        to_caller.push(at.elapsed().as_nanos());
                        while crew.taken.load(Ordering::SeqCst) < crew.pushed.load(Ordering::SeqCst) {
                            std::hint::spin_loop();
                        }
                        to_job.push(at.elapsed().as_nanos());
                    }
                    crew.ends(handles);
                    let of = |all: &mut Vec<u128>| {
                        all.sort_unstable();
                        (all.iter().sum::<u128>() / all.len() as u128, all[all.len() / 2], all[all.len() * 99 / 100])
                    };
                    println!("gap {gap} round {round} opt {opt}: caller {:?} ns, job taken {:?} ns (mean, half, 99 of 100)", of(&mut to_caller), of(&mut to_job));
                }
            }
        }
    }

    #[test]
    fn warm_wake_prefers_unparked_spinners_then_lifo_warmest_sleepers() {
        let s = slots(&[0, 0, 0, 0, 0]);
        let unparked = [false, true, false, true, false];
        let seqs = [50u64, 100, 400, 250, 300];
        let mut woken_order = Vec::new();
        let count = wake_mask_warm(
            s.len(),
            4,
            |i| &s[i],
            |i| unparked[i],
            |i| seqs[i],
            |i| woken_order.push(i),
        );
        assert_eq!(count, 4);
        assert_eq!(woken_order, vec![3, 1, 2, 4]);
        assert_eq!(s[0].load(Ordering::SeqCst), 0);

        let s2 = slots(&[0, 1, 0, 1, 0]);
        let mut hit2 = Vec::new();
        assert_eq!(wake_mask_warm(s2.len(), 2, |i| &s2[i], |_| true, |_| 1, |i| hit2.push(i)), 0);
        assert!(hit2.is_empty());
    }
}
