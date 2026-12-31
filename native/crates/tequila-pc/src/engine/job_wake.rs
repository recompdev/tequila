//! Catch short queue-0 handoffs after the worker has cleared its awake word.
//! EngineHook (GPL-3.0-or-later), policy/job-worker-wake, adapted to Native.
//!
//! The futex already claims low slots first and skips WakeByAddressSingle
//! when the word's parked count is zero. A claim here needs no signal. Always
//! return to the existing wait, which sees the claim or does its normal
//! linked recheck, 32 pauses, fenced registration and bounded address wait.
//! Neither the awake word nor the parked count is written here.

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::{futex, image, jobs, joinwake, placement};

// The retail worker clears [rsi+10h], retries Job_PoolPop(rdi) and goes
// to sleep only on a miss. Check the whole branch before either hook.
const RETRY: usize = 0x0221_C398;
const BEFORE: [u8; 8] = [0x31, 0xc0, 0x87, 0x46, 0x10, 0x48, 0x89, 0xf9];
const CALL: [u8; 5] = [0xe8, 0x4b, 0x16, 0xb8, 0x02];
const AFTER: [u8; 20] = [
    0x48, 0x85, 0xc0, 0x74, 0x0f, 0x48, 0x89, 0xc3, 0xc7, 0x46, 0x10, 0x01, 0, 0, 0, 0xe9, 0x9b,
    0xfe, 0xff, 0xff,
];
const SLEEP: usize = 0x0221_C3B9;
const WAIT: [u8; 9] = [0x48, 0x8b, 0x4e, 0x18, 0xe8, 0x0e, 0xc1, 0xf5, 0xfd];
const POP: usize = 0x04D9_D9F0;

// Microseconds by slot index. Native already polls both queues while
// awake. Share each worker's extra allowance across a whole frame.
const LOOKS: [u64; 8] = [200, 200, 100, 100, 50, 30, 20, 10];

fn allowance(pool: u32, index: u32) -> Duration {
    if pool != 0 {
        return Duration::ZERO;
    }
    LOOKS
        .get(index as usize)
        .copied()
        .map_or(Duration::ZERO, Duration::from_micros)
}

#[derive(Clone, Copy, Default)]
struct Budget {
    frame: u64,
    left: Duration,
    last: Option<Instant>,
}

impl Budget {
    fn available(&mut self, frame: u64, limit: Duration, now: Instant) -> Duration {
        if frame != self.frame {
            *self = Self {
                frame,
                left: limit,
                last: Some(now),
            };
            return Duration::ZERO;
        }
        // Only repeat visitors in a burst. Don't spend more on one miss
        // than the previous turn took, or spin again after an idle timeout.
        let Some(previous) = self.last.replace(now) else {
            return Duration::ZERO;
        };
        let interval = now.saturating_duration_since(previous);
        if interval > Duration::from_micros(LOOKS[0]) {
            Duration::ZERO
        } else {
            self.left.min(interval)
        }
    }
}

thread_local! {
    static BUDGET: Cell<Budget> = const { Cell::new(Budget { frame: 0, left: Duration::ZERO, last: None }) };
}

/// Like EngineHook's seen_within, check the flag on every pause and the
/// wall clock every 16. Also check shutdown at each clock sample.
fn look(awake: &AtomicU32, running: &AtomicU32, start: Instant, budget: Duration) -> Duration {
    loop {
        for _ in 0..16 {
            std::hint::spin_loop();
            if awake.load(Ordering::Acquire) != 0 {
                return start.elapsed();
            }
        }
        let elapsed = start.elapsed();
        if elapsed >= budget || running.load(Ordering::Acquire) == 0 {
            return elapsed;
        }
    }
}

/// Do not delay a steal that would already pass the futex recheck.
/// # Safety
/// The pool and its linked queues are live for this worker.
unsafe fn linked_ready(pool: usize) -> bool {
    // SAFETY: same pool layout and queue lifetime as futex::worker_wait.
    unsafe {
        let link = (&*((pool + 0x30) as *const AtomicUsize)).load(Ordering::Acquire);
        if link == 0 {
            return false;
        }
        let top = ((link + 0x18) as *const i32).read_volatile();
        let queues = ((link + 8) as *const usize).read_volatile();
        !(0..16).contains(&top)
            || queues == 0
            || (0..=top as usize)
                .rev()
                .any(|i| futex::published_head(queues + i * 0x6008).is_some())
    }
}

/// # Safety
/// The verified final retry supplies the live pool and its own worker slot.
unsafe fn before_wait(pool: usize, slot: usize, frame: u64) {
    // SAFETY: the title keeps both records until the worker exits.
    let (number, index, awake, running) = unsafe {
        (
            ((pool + 0x10) as *const u32).read(),
            ((slot + 0x20) as *const u32).read(),
            &*((slot + 0x10) as *const AtomicU32),
            &*((pool + 0x20) as *const AtomicU32),
        )
    };
    let limit = allowance(number, index);
    if limit.is_zero()
        || frame == 0
        || awake.load(Ordering::Acquire) != 0
        || running.load(Ordering::Acquire) == 0
    {
        return;
    }
    let _ = BUDGET.try_with(|cell| {
        let mut budget = cell.get();
        if budget.frame == frame && budget.left.is_zero() {
            return;
        }
        let start = Instant::now();
        let slice = budget.available(frame, limit, start);
        // SAFETY: as above. The original post-clear recheck still follows.
        if !slice.is_zero() && !unsafe { linked_ready(pool) } {
            budget.left = budget
                .left
                .saturating_sub(look(awake, running, start, slice));
        }
        cell.set(budget);
    });
}

type Pop = unsafe extern "system" fn(usize) -> usize;

unsafe extern "system" fn retry(pool: usize, slot: usize, pop: Pop) -> usize {
    // SAFETY: the stub forwards the original argument and call target.
    let job = unsafe { pop(pool) };
    if job == 0 {
        // SAFETY: rsi is this worker's slot throughout the retry and wait.
        unsafe { before_wait(pool, slot, jobs::frames()) };
    }
    job
}

fn room(frame: usize, logical: usize) -> bool {
    frame.min(logical) >= 16
}

fn worker_sites_match(base: usize) -> bool {
    // Worker index and pool pointer from rsi, then pool ID and running
    // flag from rdi. Check the loads as well as the two event sites.
    image::matches(
        base,
        0x0221_C219,
        &[0x8b, 0x46, 0x20, 0x48, 0x8b, 0x7e, 0x08],
    ) && image::matches(base, 0x0221_C229, &[0x8b, 0x47, 0x10])
        && image::matches(base, SLEEP + WAIT.len(), &[0x8b, 0x47, 0x20])
        && image::matches(base, RETRY, &BEFORE)
        && image::matches(base, RETRY + BEFORE.len(), &CALL)
        && image::matches(base, RETRY + BEFORE.len() + CALL.len(), &AFTER)
        && image::matches(base, SLEEP, &WAIT)
        && joinwake::retail_worker_calls(base)
}

/// Check both original event sites before jobs::install changes them.
pub(super) fn requested(base: usize) -> bool {
    if !super::enabled("LARP_JOB_WAKE")
        || !super::enabled("LARP_PC_FUTEX_OPT")
        || !super::enabled("LARP_SYSDEP_LINKED_RECHECK")
        || !jobs::job_opt_enabled()
        || std::env::var_os("LARP_PC_JOB_LOOK").is_some()
        || std::env::var_os("LARP_PC_JOB_ADAPTIVE").is_some()
        || placement::shared_behind()
        || !room(
            placement::frame_threads(),
            std::thread::available_parallelism().map_or(1, |n| n.get()),
        )
    {
        return false;
    }
    if !worker_sites_match(base) {
        tracing::warn!(
            "job wake: worker retry, sleep or wake bytes differ, skipping extra polling"
        );
        return false;
    }
    true
}

/// # Safety
/// The pre-checked retail program is mapped, after jobs::install and before
/// any worker can run. Leave events and failed futex installs alone.
pub(super) unsafe fn install(base: usize) {
    if !matches!(
        futex::WaitKind::installed(base),
        Some(futex::WaitKind::Address)
    ) {
        return;
    }
    // rcx still holds the pool. mov rdx,rsi; mov r8,Job_PoolPop; jmp [rip+0].
    let mut stub = vec![0x48, 0x89, 0xf2, 0x49, 0xb8];
    stub.extend((base + POP).to_le_bytes());
    stub.extend([0xff, 0x25, 0, 0, 0, 0]);
    stub.extend((retry as *const () as usize).to_le_bytes());
    // SAFETY: replace just the original call with the same calling convention.
    match unsafe { larp_loader::call_stub(base + RETRY + BEFORE.len(), &CALL, &stub) } {
        Ok(()) => {
            tracing::info!(us_per_frame = ?LOOKS, "job wake: queue-0 handoffs (LARP_JOB_WAKE=1)")
        }
        Err(error) => tracing::warn!(%error, "job wake: final retry left alone"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{futex::sysdep_fake, program_tests};

    #[test]
    fn only_the_frame_pool_and_large_frame_masks_qualify() {
        assert!(room(16, 24) && room(32, 16));
        assert!(!room(12, 24) && !room(24, 15));
        assert_eq!(
            LOOKS.map(Duration::from_micros),
            std::array::from_fn(|i| allowance(0, i as u32))
        );
        assert!(allowance(0, 8).is_zero());
        for id in [1, 2, 3, u32::MAX] {
            assert!(allowance(id, 0).is_zero());
        }
    }

    #[test]
    fn isolated_sleeps_spend_nothing_and_a_burst_shares_one_budget() {
        let mut b = Budget::default();
        let limit = allowance(0, 7);
        let start = Instant::now();
        let at = |us| start + Duration::from_micros(us);
        assert!(b.available(1, limit, start).is_zero());
        assert!(b.available(2, limit, at(10)).is_zero());
        assert!(b.available(2, limit, at(50_010)).is_zero());
        assert_eq!(b.available(2, limit, at(50_014)), Duration::from_micros(4));
        b.left -= Duration::from_micros(4);
        assert_eq!(b.available(2, limit, at(50_024)), Duration::from_micros(6));
        let awake = AtomicU32::new(0);
        b.left = b
            .left
            .saturating_sub(look(&awake, &AtomicU32::new(1), Instant::now(), b.left));
        assert!(b.available(2, limit, at(50_034)).is_zero());
        assert!(b.available(3, limit, at(50_044)).is_zero());
        assert_eq!(b.left, limit);
        assert_eq!(awake.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn retry_preserves_jobs_and_bypasses_linked_work_claims_and_shutdown() {
        unsafe extern "system" fn ready(_: usize) -> usize {
            0x1234
        }
        // A successful retry never needs the worker or queue.
        assert_eq!(unsafe { retry(0, 0, ready) }, 0x1234);
        let pool = sysdep_fake::Pool::new(1);
        let other = sysdep_fake::Pool::new(2);
        let worker = sysdep_fake::Worker::of(Some(&pool));
        pool.link_to(Some(&other));
        let pos = other.reserve(2);
        let visit = || unsafe { before_wait(pool.at(), worker.at(), 7) };
        let running = unsafe { &*((pool.at() + 0x20) as *const AtomicU32) };
        running.store(1, Ordering::Release);
        BUDGET.set(Budget::default());
        visit();
        assert!(!unsafe { linked_ready(pool.at()) });
        other.publish(2, pos, 17);
        assert!(unsafe { linked_ready(pool.at()) });
        visit();
        assert_eq!(worker.awake(), 0);
        assert_eq!(other.pop(2), Some(17));
        worker.set_awake(1);
        visit();
        assert_eq!(worker.awake(), 1);
        worker.set_awake(0);
        running.store(0, Ordering::Release);
        visit();
        assert_eq!(BUDGET.get().left, allowance(0, 0));
        assert_eq!(worker.awake(), 0);
    }

    #[test]
    fn final_retry_and_sleep_are_adjacent_and_reach_the_right_targets() {
        let call = RETRY + BEFORE.len();
        assert_eq!(call + CALL.len() + AFTER.len(), SLEEP);
        let target = |at: usize, bytes: &[u8]| {
            let offset = i32::from_le_bytes(bytes[1..].try_into().unwrap());
            (at + 5).wrapping_add_signed(offset as isize)
        };
        assert_eq!(target(call, &CALL), POP);
        assert_eq!(target(SLEEP + 4, &WAIT[4..]), 0x1784d0);
    }

    #[test]
    #[ignore = "TEQUILA_TEST_PROGRAM, run separately with LARP_JOB_WAKE on and off"]
    fn retail_sites_and_rollback() {
        let base = program_tests::lay_out().base;
        assert!(worker_sites_match(base));
        for offset in [
            0x221c219,
            0x221c229,
            RETRY,
            RETRY + BEFORE.len(),
            SLEEP,
            SLEEP + WAIT.len(),
            0x4da42a7,
            0x4da42b1,
        ] {
            // SAFETY: this is the test's own copy. No title code runs.
            let byte = unsafe { &mut *((base + offset) as *mut u8) };
            *byte ^= 1;
            assert!(!worker_sites_match(base));
            *byte ^= 1;
        }
        let enabled = requested(base);
        if !super::super::enabled("LARP_JOB_WAKE")
            || !super::super::enabled("LARP_SYSDEP_LINKED_RECHECK")
            || std::env::var_os("LARP_PC_JOB_LOOK").is_some()
            || std::env::var_os("LARP_PC_JOB_ADAPTIVE").is_some()
        {
            assert!(!enabled);
        }
        let site = RETRY + BEFORE.len();
        assert!(image::matches(base, site, &CALL));
        unsafe {
            jobs::install(base).unwrap();
            if enabled {
                install(base);
            }
        }
        let address = matches!(
            futex::WaitKind::installed(base),
            Some(futex::WaitKind::Address)
        );
        assert_eq!(!image::matches(base, site, &CALL), enabled && address);
        if enabled && address {
            // The only new edit must pass the worker in rdx and the original
            // pop in r8. Verify the installed code without executing it.
            let mut call = [0; 5];
            assert!(image::read(base + site, &mut call));
            assert_eq!(call[0], 0xe8);
            let rel = i32::from_le_bytes(call[1..].try_into().unwrap());
            let at = (base + site + 5).wrapping_add_signed(rel as isize);
            let mut stub = [0; 27];
            assert!(image::read(at, &mut stub));
            assert_eq!(&stub[..5], &[0x48, 0x89, 0xf2, 0x49, 0xb8]);
            assert_eq!(stub[5..13], (base + POP).to_le_bytes());
            assert_eq!(&stub[13..19], &[0xff, 0x25, 0, 0, 0, 0]);
            assert_eq!(stub[19..], (retry as *const () as usize).to_le_bytes());
        }
        println!(
            "eligible={enabled} futex={address} new retry={}",
            !image::matches(base, site, &CALL)
        );
    }

    // Measure the actual Native address handlers, never a title instruction.
    // A mapped, hash-checked copy is only needed to let futex::install emit
    // its two stubs. Use a fresh test process for this measurement.
    #[test]
    #[ignore = "TEQUILA_TEST_PROGRAM, optimized test build, --nocapture"]
    fn wake_latency() {
        use std::sync::atomic::Ordering::{Acquire, Release, SeqCst};
        let base = program_tests::lay_out().base;
        assert!(worker_sites_match(base));
        assert!(futex::install(crate::title::BUILD, base));
        let handler = |site: usize, op: u8, prefix: &[u8]| {
            let mut code = [0u8; 5];
            assert!(image::read(base + site, &mut code));
            assert_eq!(code[0], op);
            let rel = i32::from_le_bytes(code[1..].try_into().unwrap());
            let stub = (base + site + 5).wrapping_add_signed(rel as isize);
            assert!(image::matches(stub, 0, prefix));
            let mut ptr = [0; 8];
            assert!(image::read(stub + prefix.len(), &mut ptr));
            usize::from_le_bytes(ptr)
        };
        // SAFETY: freshly installed futex::sysdep_worker_wait and
        // futex::sysdep_wake_workers, after verifying both relay shapes.
        let wait: extern "system" fn(usize) = unsafe {
            std::mem::transmute(handler(
                SLEEP,
                0xe8,
                &[0x48, 0x89, 0xf1, 0xff, 0x25, 0, 0, 0, 0],
            ))
        };
        let wake: extern "system" fn(usize, i32) =
            unsafe { std::mem::transmute(handler(0x4da4240, 0xe9, &[0xff, 0x25, 0, 0, 0, 0])) };
        let pool = sysdep_fake::Pool::new(6);
        let linked = sysdep_fake::Pool::new(6);
        pool.link_to(Some(&linked));
        let worker = sysdep_fake::Worker::of(Some(&pool));
        let (p, slot) = (pool.at(), worker.at());
        // SAFETY: the fake pool and worker have these fields, and outlive
        // the scoped threads. Only the atomic awake word will change.
        let (awake, running) = unsafe {
            (p as *mut usize).write(slot);
            ((p + 0x14) as *mut u32).write(1);
            ((p + 0x20) as *mut u32).write(1);
            (
                &*((slot + 0x10) as *const AtomicU32),
                &*((p + 0x20) as *const AtomicU32),
            )
        };
        // The interval under test starts after the usual queue poll, when
        // the flag goes to zero. Leave at least its short 15 us of work
        // between consecutive turns so the burst detector sees that cost.
        let pause = |us| {
            let delay = Duration::from_micros(us);
            let start = Instant::now();
            while start.elapsed() < delay {
                std::hint::spin_loop();
            }
        };
        const N: usize = 2048;
        for (name, gaps, per_frame) in [
            ("burst", &[5][..], 32),
            ("mixed", &[250, 4, 5, 12, 4, 5, 8, 12], 32),
            ("quiet", &[250], 32),
            ("isolated", &[250], 1),
        ] {
            for mode in ["stock", "budget", "full", "full", "budget", "stock"] {
                let ready = AtomicUsize::new(0);
                let mut sent = Vec::with_capacity(N);
                let mut calls = Vec::with_capacity(N);
                let (got, hits, spent) = std::thread::scope(|s| {
                    let helper = s.spawn(|| {
                        let mut got = Vec::with_capacity(N);
                        let mut spent = Duration::ZERO;
                        let mut hits = 0;
                        for i in 0..N {
                            pause(15);
                            awake.swap(0, SeqCst);
                            ready.store(i + 1, Release);
                            let start = Instant::now();
                            match mode {
                                "budget" => unsafe {
                                    before_wait(p, slot, 1 + (i / per_frame) as u64)
                                },
                                "full" => {
                                    look(awake, running, start, allowance(0, 0));
                                }
                                _ => {}
                            }
                            spent += start.elapsed();
                            hits += usize::from(awake.load(Acquire) != 0);
                            wait(slot);
                            got.push(Instant::now());
                        }
                        (got, hits, spent)
                    });
                    for i in 0..N {
                        while ready.load(Acquire) <= i {
                            std::hint::spin_loop();
                        }
                        pause(gaps[i % gaps.len()]);
                        let start = Instant::now();
                        wake(p, 1);
                        calls.push(start.elapsed().as_nanos());
                        sent.push(start);
                    }
                    helper.join().unwrap()
                });
                let mut ns: Vec<_> = got
                    .into_iter()
                    .zip(sent)
                    .map(|(end, start)| end.checked_duration_since(start).unwrap().as_nanos())
                    .collect();
                ns.sort_unstable();
                calls.sort_unstable();
                println!(
                    "{name} {mode}: {hits}/{N} claimed before futex, mean pre-wait {} ns, caller p50 {} ns, wake to return p50/p99 {}/{} ns",
                    spent.as_nanos() / N as u128,
                    calls[N / 2],
                    ns[N / 2],
                    ns[N * 99 / 100]
                );
            }
        }
    }
}
