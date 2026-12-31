//! What stood behind a call that hands lists over, when it takes long (`docs/PC_RENDER.md`, "Calls that take long").
//!
//! `ExecuteCommandLists` takes some 40 microseconds, and now and then 5 to 55 milliseconds. [`super::super::slow`] says that much and no more. The first guess
//! was memory: that a heap is brought to the card in the first call behind its making, so that one could do that beforehand, on another thread. Whether it
//! is so only the game can say, so every call notes what was made since the one before it and while it lasted, and one that takes [`LONG`] has a line:
//! that, how much of the time went before the driver had the lists, and for how much of it the thread was running.
//!
//! Nothing is warmed here. On an RTX 4080 a call right behind fresh heaps or textures takes no longer than any other: `CreateHeap` and
//! `CreateCommittedResource` come back when the memory is there. The document has the figures, and what does cost: pipelines no list had before.
//!
//! That waits, calls and what came between two of them are told apart is after EngineHook (GPL-3.0-or-later): `enginehook-d3d12`'s
//! `console/queue/ledger.rs` keeps for each signal of a queue what was handed over before it, and `enginehook-telemetry`'s `perf.rs` has a time for each
//! of the two. The code is our own.
//!
//! `LARP_PC_SUBMIT_WARM=0`: none of this is looked at, and copies that go ahead of a frame's end are in no sum, as before.
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::GetCurrentThread;
use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;

use super::super::slow::{self, On};

/// A call that takes this long has a line. (The usual one takes a hundredth of it.)
const LONG: Duration = Duration::from_millis(5);
/// So many have one, then they are only counted.
const TOLD: u64 = 64;
/// To ask Windows how long a thread has been running takes ten times as long as all else here. For calls that follow each other within this, once is enough.
const NEAR: Duration = Duration::from_millis(2);

/// What was made since the start: heaps for buffers, how long the files' textures and the engine's own took to make (nanoseconds, their memory with
/// them), and heaps for buffers that went back. (A sum grows when a thing is there, not when somebody begins with it.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Made([u64; 4]);

impl Made {
    fn now() -> Made {
        let [made, gone] = super::super::hooks::pt_renderer().map_or([0; 2], |r| {
            let c = &r.space.counts;
            [c.ahead.load(Relaxed) + c.at_once.load(Relaxed), c.heaps_gone.load(Relaxed)]
        });
        let sums = slow::sums();
        Made([made, sums[On::Making as usize], sums[On::Targets as usize], gone])
    }

    fn since(self, before: Made) -> Made {
        Made(std::array::from_fn(|i| self.0[i].saturating_sub(before.0[i])))
    }

    /// Whether there is memory the card did not have before.
    fn is_any(self) -> bool {
        self.0[..3] != [0; 3]
    }
}

impl std::fmt::Display for Made {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [heaps, files, own, gone] = self.0;
        let ms = |ns: u64| ns as f64 / 1e6;
        write!(f, "{heaps} heaps for buffers made and {gone} gone, {:.1} ms of making the files' textures, {:.1} ms of the engine's", ms(files), ms(own))
    }
}

/// How long the calling thread has been running, and the time, both in the processor's ticks; and when that was.
#[derive(Clone, Copy)]
struct Ran([u64; 2], Instant);

impl Ran {
    fn at(when: Instant) -> Ran {
        let mut thread = 0;
        // SAFETY: this thread's own count, and a counter every x64 processor has.
        unsafe {
            QueryThreadCycleTime(GetCurrentThread(), &mut thread);
            Ran([thread, std::arch::x86_64::_rdtsc()], when)
        }
    }

    /// As it was a moment before `now` at the most ([`NEAR`]).
    fn lately(now: Instant) -> Ran {
        thread_local!(static LAST: Cell<Option<Ran>> = const { Cell::new(None) });
        LAST.get().filter(|last| now.saturating_duration_since(last.1) < NEAR).unwrap_or_else(|| {
            let ran = Ran::at(now);
            LAST.set(Some(ran));
            ran
        })
    }

    /// For how much of the time from then to `now` the thread was running, and how long that is.
    fn until(self, now: Instant) -> [Duration; 2] {
        let all = now.saturating_duration_since(self.1);
        let after = Ran::at(now);
        let [ran, ticks] = [0, 1].map(|i| after.0[i].saturating_sub(self.0[i]));
        [all.mul_f64((ran as f64 / ticks.max(1) as f64).min(1.0)), all]
    }
}

/// See the module. One for all queues: a heap that was just made is as new to each of them.
pub(super) struct Watch {
    on: bool,
    made: fn() -> Made,
    /// [`Made`] as the last call found it.
    last: [AtomicU64; 4],
    /// Calls since one had something new before it.
    quiet: AtomicU64,
    /// Calls that took [`LONG`], those of them with something new before them or meanwhile, and the microseconds of all of them.
    long: AtomicU64,
    behind: AtomicU64,
    microseconds: AtomicU64,
}

impl Watch {
    pub(super) fn new() -> Watch {
        Self::with(super::super::dlss_inputs::says("LARP_PC_SUBMIT_WARM"), Made::now)
    }

    fn with(on: bool, made: fn() -> Made) -> Watch {
        Watch {
            on,
            made,
            last: Default::default(),
            quiet: AtomicU64::new(0),
            long: AtomicU64::new(0),
            behind: AtomicU64::new(0),
            microseconds: AtomicU64::new(0),
        }
    }

    pub(super) fn on(&self) -> bool {
        self.on
    }

    /// Hands `lists` lists to the queue `which`: `first` has it wait for what they need, `call` is the driver's. How long both took together.
    pub(super) fn call(&self, which: usize, lists: usize, first: impl FnOnce(), call: impl FnOnce()) -> Duration {
        if !self.on {
            let began = Instant::now();
            first();
            call();
            return began.elapsed();
        }
        let before = (self.made)();
        let new = self.new_since(before);
        let quiet = if new.is_any() { self.quiet.swap(0, Relaxed) } else { self.quiet.fetch_add(1, Relaxed) + 1 };
        let ran = Ran::lately(Instant::now());
        let began = Instant::now();
        first();
        let waited = began.elapsed();
        call();
        let took = began.elapsed();
        if took >= LONG {
            let line = self.is_long(which, lists, [waited, took], ran.until(began + took), new, (self.made)().since(before), quiet);
            if let Some(line) = line {
                tracing::info!("PC renderer: {line}");
            }
        }
        took
    }

    /// What there is now that no call found before. (Two threads at once: each thing is new to one of them.)
    fn new_since(&self, now: Made) -> Made {
        Made(std::array::from_fn(|i| {
            // (Mostly nothing was made, and nobody else needs to hear that this looked.)
            let last = self.last[i].load(Relaxed);
            if last >= now.0[i] { 0 } else { now.0[i].saturating_sub(self.last[i].fetch_max(now.0[i], Relaxed)) }
        }))
    }

    /// Counts one that took long. What the log says of it, if it is one of the first [`TOLD`].
    #[cold]
    #[allow(clippy::too_many_arguments, reason = "each is a figure of the line")]
    fn is_long(&self, which: usize, lists: usize, [waited, took]: [Duration; 2], [ran, of]: [Duration; 2], new: Made, meanwhile: Made, quiet: u64) -> Option<String> {
        let ms = |t: Duration| t.as_secs_f64() * 1000.0;
        self.microseconds.fetch_add(took.as_micros() as u64, Relaxed);
        self.behind.fetch_add(u64::from(new.is_any() || meanwhile.is_any()), Relaxed);
        if self.long.fetch_add(1, Relaxed) >= TOLD {
            return None;
        }
        let since = if new.is_any() { "since the call before".into() } else { format!("in the {quiet} calls up to this one") };
        Some(format!(
            "a call that hands lists over took {:.1} ms ({lists} lists, queue {which}): {:.1} of it before the driver had them; of the {:.1} ms up to its end the thread was running for {:.1}; {since} {new}; while it lasted {meanwhile}",
            ms(took), ms(waited), ms(of), ms(ran),
        ))
    }

    /// For the line about the lists. Empty when nobody looks.
    pub(super) fn line(&self) -> String {
        if !self.on {
            return String::new();
        }
        let n = |v: &AtomicU64| v.load(Relaxed);
        format!(
            "; {} calls took {} ms or more, {:.1} ms together, {} of them with memory made since the call before or meanwhile",
            n(&self.long), LONG.as_millis(), n(&self.microseconds) as f64 / 1000.0, n(&self.behind)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local!(static MADE: Cell<Made> = const { Cell::new(Made([0; 4])) });

    fn watch(on: bool) -> Watch {
        Watch::with(on, || MADE.get())
    }

    fn make(what: [u64; 4]) {
        let have = MADE.get().0;
        MADE.set(Made(std::array::from_fn(|i| have[i] + what[i])));
    }

    #[test]
    fn what_was_made_is_new_to_one_call_alone() {
        let w = watch(true);
        make([3, 0, 0, 1]);
        assert_eq!(w.new_since(MADE.get()), Made([3, 0, 0, 1]));
        assert_eq!(w.new_since(MADE.get()), Made::default());
        make([0, 7, 0, 0]);
        make([1, 0, 0, 0]);
        // Another thread looked earlier and comes later: it takes nothing from the one that knows more, and nothing is new twice.
        let (early, late) = (Made([3, 0, 0, 1]), MADE.get());
        assert_eq!(w.new_since(late), Made([1, 7, 0, 0]));
        assert_eq!(w.new_since(early), Made::default());
        assert_eq!(w.new_since(late), Made::default());
        // Heaps that only went are no memory the card has to be given.
        assert!(!Made([0, 0, 0, 9]).is_any() && Made([1, 0, 0, 0]).is_any() && Made([0, 1, 0, 0]).is_any() && Made([0, 0, 1, 0]).is_any());
    }

    #[test]
    fn every_heap_is_new_to_exactly_one_of_many_threads() {
        static HEAPS: AtomicU64 = AtomicU64::new(0);
        let w = Watch::with(true, || Made([HEAPS.fetch_add(1, Relaxed) + 1, 0, 0, 0]));
        let all: u64 = std::thread::scope(|s| {
            let threads: Vec<_> = (0..4).map(|_| s.spawn(|| (0..5_000).map(|_| w.new_since((w.made)()).0[0]).sum::<u64>())).collect();
            threads.into_iter().map(|t| t.join().unwrap()).sum()
        });
        assert_eq!(all, HEAPS.load(Relaxed));
    }

    #[test]
    fn a_long_call_says_what_was_new_before_it_and_meanwhile() {
        let w = watch(true);
        let (order, slept) = (Cell::new(0), Duration::from_millis(3));
        let step = |n: u32| assert_eq!(order.replace(n), n - 1);
        // Short ones have no line, and are not counted.
        for n in 0..3 {
            make([0; 4]);
            assert!(w.call(0, 1, || step(2 * n + 1), || step(2 * n + 2)) < LONG);
        }
        assert_eq!((w.long.load(Relaxed), w.quiet.load(Relaxed)), (0, 3));
        make([2, 1_500_000, 0, 0]);
        let took = w.call(4, 3, || std::thread::sleep(slept), || {
            make([5, 0, 0, 0]);
            std::thread::sleep(LONG);
        });
        assert!(took >= LONG + slept);
        assert_eq!([&w.long, &w.behind, &w.quiet].map(|n| n.load(Relaxed)), [1, 1, 0]);
        // What came meanwhile is new to the next one too: it may be the first that has it in its lists.
        assert_eq!(w.new_since(MADE.get()), Made([5, 0, 0, 0]));

        let ms = Duration::from_millis;
        let line = w.is_long(4, 3, [ms(2), ms(30)], [ms(3), ms(31)], Made([2, 1_500_000, 0, 0]), Made([5, 0, 59_100_000, 1]), 0).unwrap();
        assert_eq!(
            line,
            "a call that hands lists over took 30.0 ms (3 lists, queue 4): 2.0 of it before the driver had them; of the 31.0 ms up to its end the thread was running for 3.0; \
             since the call before 2 heaps for buffers made and 0 gone, 1.5 ms of making the files' textures, 0.0 ms of the engine's; \
             while it lasted 5 heaps for buffers made and 1 gone, 0.0 ms of making the files' textures, 59.1 ms of the engine's"
        );
        let nothing = w.is_long(0, 1, [ms(0), ms(20)], [ms(0), ms(20)], Made::default(), Made::default(), 57).unwrap();
        assert!(nothing.contains("; in the 57 calls up to this one 0 heaps for buffers made"), "{nothing}");
        assert_eq!([&w.long, &w.behind].map(|n| n.load(Relaxed)), [3, 2]);
        assert!(w.line().starts_with("; 3 calls took 5 ms or more, ") && w.line().contains(", 2 of them with memory made"), "{}", w.line());
        // Only the first have a line, all are counted.
        let lines = (0..2 * TOLD).filter(|_| w.is_long(0, 1, [ms(0), ms(9)], [ms(0), ms(9)], Made::default(), Made::default(), 1).is_some()).count() as u64;
        assert_eq!((lines, w.long.load(Relaxed)), (TOLD - 3, 3 + 2 * TOLD));
    }

    #[test]
    fn switched_off_it_only_takes_the_time() {
        let w = Watch::with(false, || panic!("nobody is to look"));
        let order = Cell::new(0);
        let took = w.call(0, 1, || order.set(1), || {
            assert_eq!(order.replace(2), 1);
            std::thread::sleep(LONG);
        });
        assert!(took >= LONG && order.get() == 2 && !w.on());
        assert_eq!((w.long.load(Relaxed), w.line()), (0, String::new()));
    }

    #[test]
    fn a_thread_that_sleeps_is_not_running() {
        let began = Instant::now();
        let ran = Ran::lately(began);
        std::thread::sleep(Duration::from_millis(30));
        let [running, of] = ran.until(Instant::now());
        assert!(of >= Duration::from_millis(30) && running < of / 2, "{running:?} of {of:?}");
        // Asked again soon it is the same figure, and later a new one.
        assert_eq!(Ran::lately(began + NEAR / 2).0, ran.0);
        assert_ne!(Ran::lately(began + 2 * NEAR).0, ran.0);
    }

    /// On a card: whatever hands lists over goes through the watch, also copies that go ahead of a frame's end, which nobody timed before.
    #[test]
    fn each_call_to_the_card_is_seen_and_in_the_sum() {
        use super::super::*;
        let Some(gpu) = super::super::super::testgpu::Gpu::get() else { return };
        let buffers = [(); 2].map(|_| super::super::super::rays::own_buffer(&gpu.device, 256).unwrap());
        gpu.write_buffer(&buffers[0], 0, &7u32.to_le_bytes());
        for on in [true, false] {
            let mut s = Submission::new(&gpu.device, gpu.queue.clone(), Mapper::new(&gpu.device).unwrap()).unwrap();
            s.watch = Watch::with(on, Made::default);
            let done = Arc::new(Word::default());
            let sum = || slow::sums()[On::Lists as usize];
            for (n, ahead) in [(1, false), (2, true)] {
                let mut open = s.open(false).unwrap();
                let mut touch = Box::<overlap::Touch>::default();
                // SAFETY: separate buffers kept until the list has landed, and a fresh list.
                unsafe {
                    touch.bytes(buffers[0].GetGPUVirtualAddress(), 4, false);
                    touch.bytes(buffers[1].GetGPUVirtualAddress(), 4, true);
                    open.list.CopyBufferRegion(&buffers[1], 0, &buffers[0], 0, 4);
                    open.list.Close().unwrap();
                }
                open.touch = Some(touch);
                // (An end that touches neither buffer, as in the test of adjacent copies.)
                lock(&s.cards[0].going).end = ahead;
                let before = (sum(), s.counts.calls[0].load(Relaxed));
                s.go(0, vec![Order::Run(open)]);
                s.sent(0);
                assert_eq!(s.counts.calls[0].load(Relaxed) - before.1, 1);
                assert_eq!(sum() > before.0, on || !ahead, "on {on}, ahead {ahead}");
                assert_eq!(s.watch.quiet.load(Relaxed), if on { n } else { 0 });
                s.signal(0, &done, n);
                let start = Instant::now();
                while done.now() < n {
                    s.land();
                    assert!(start.elapsed() < Duration::from_secs(5));
                }
            }
            assert_eq!(s.line().contains(" calls took 5 ms or more, "), on);
        }
        assert_eq!(gpu.read_buffer(&buffers[1], 0, 4), 7u32.to_le_bytes());
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// `--release --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn what_a_look_costs() {
        const TIMES: u32 = 200_000;
        for on in [false, true] {
            let w = Watch::with(on, Made::now);
            let each: Vec<f64> = (0..9)
                .map(|_| {
                    let began = Instant::now();
                    (0..TIMES).for_each(|_| _ = std::hint::black_box(w.call(0, 1, || (), || ())));
                    began.elapsed().as_secs_f64() * 1e9 / f64::from(TIMES)
                })
                .collect();
            println!("on={on}: {:.0} ns a call at the least, {each:.0?}", each.iter().copied().fold(f64::MAX, f64::min));
        }
    }
}
