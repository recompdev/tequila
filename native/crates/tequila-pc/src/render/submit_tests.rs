use super::super::rays::own_buffer;
use super::super::testgpu::Gpu;
use super::*;

#[test]
fn copied_warns_for_a_dropped_submission_and_a_returned_pair() {
    use crate::render::recorder::assert_warns;

    let Some(b) = twins::bench() else { return };
    let (tex, known, _out) = twins::movie(&b);
    let twin = known.twin(tex.id, overlap::RAYS).unwrap();
    let owners = || (Arc::strong_count(&tex), Arc::strong_count(twin));
    let before = owners();
    let open = b.s.open(false).unwrap();
    let pairs = Arc::new(Mutex::new(Vec::new()));
    let dropped = TwinLists(Arc::downgrade(&pairs));
    drop(pairs);
    assert_warns("outlived its recording submission", || dropped.copied(&open.list, &tex, twin));
    assert_eq!(owners(), before);

    // The exact interface is still in the pool, but no longer recording.
    let list = open.list.clone();
    // SAFETY: return this fresh, empty list without ever submitting it.
    unsafe { list.Close() }.unwrap();
    b.s.waste(open);
    let lists = TwinLists(Arc::downgrade(&b.s.pairs));
    assert_warns("no recording pair", || lists.copied(&list, &tex, twin));
    assert_eq!(owners(), before);
    assert_eq!(b.gpu.complaints(), Vec::<String>::new());
}

#[test]
fn deferred_end_dependencies_cover_both_words_and_compute_batches() {
    let Some(mut b) = Bench::new() else { return };
    let s = Arc::get_mut(&mut b.s).unwrap();
    s.options.fences = true;
    s.defer_fences = true;
    let gate: ID3D12Fence = unsafe { b.gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
    let last = {
        let mut end = lock(&s.end);
        unsafe { s.cards[LAST].queue.Wait(&gate, 1) }.unwrap();
        end.n = s.signals_last(&mut end);
        end.n
    };
    let memory = AtomicU64::new(0);
    let address = memory.as_ptr() as u64;
    let done = Arc::<Word>::default();
    s.go(1, vec![Order::Write { address, value: 7 }]);
    s.signal(1, &done, 1);
    unsafe { s.cards[1].done.SetEventOnCompletion(1, HANDLE::default()) }.unwrap();
    s.land();
    let before = (memory.load(Acquire), done.now());
    unsafe { gate.Signal(1) }.unwrap();
    assert_eq!(before, (0, 0));
    b.until("the end", || done.now() == 1);
    assert_eq!(memory.load(Acquire), 7);
    // Even an already completed end can travel with a write. No further signal is needed.
    let s = Arc::get_mut(&mut b.s).unwrap();
    assert_eq!(s.dependency(&lock(&s.end)), last);
    s.defer_fences = false;
    assert_eq!(s.dependency(&lock(&s.end)), 0);
    s.defer_fences = true;
    s.go(1, vec![Order::Write { address, value: 8 }]);
    s.signal(1, &done, 2);
    b.until("the next batch", || done.now() == 2);
    assert_eq!(memory.load(Acquire), 8);
    b.quiet();
}

#[test]
fn repeated_word_wakes_keep_one_fence_wait_until_any_queue_advances() {
    let mut wait = FenceWait::default();
    let mut done = [0; CARDS];
    let mut calls = 0;
    for i in 0..100_000 {
        if i % 100 == 0 {
            done[i / 100 % CARDS] += 1;
        }
        wait.arm(done, true, |next| {
            calls += 1;
            assert_eq!(*next, done.map(|d| d + 1));
            Ok::<_, ()>(())
        }).unwrap();
    }
    assert_eq!(calls, 1000);
    // Failure leaves the next poll responsible for registering the very same targets.
    done[LAST] += 1;
    assert!(wait.arm(done, true, |_| Err(())).is_err());
    assert!(wait.arm(done, true, |_| Err(())).is_err());
    wait.arm(done, true, |_| Ok::<_, ()>(())).unwrap();
    assert!(wait.arm(done, true, |_| Err(())).is_ok());
    assert!(wait.arm(done, false, |_| Err(())).is_err());
}

#[test]
fn an_auto_reset_cpu_wake_and_timeout_leave_the_gpu_wait_armed() {
    use windows::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
    let Some(b) = Bench::new() else { return };
    let fences = std::array::from_fn(|i| Some(b.s.cards[i].done.clone()));
    let event = b.s.signals.wake.0;
    let mut wait = FenceWait::default();
    for which in (0..CARDS).cycle().take(2 * CARDS) {
        let done = b.s.land();
        wait.arm(done, true, |next| b.s.register_wait(&fences, next)).unwrap();
        // SAFETY: a private auto-reset event and queues, all kept alive by the bench.
        unsafe {
            SetEvent(event).unwrap();
            assert_eq!(WaitForSingleObject(event, 1000), WAIT_OBJECT_0);
            assert_eq!(WaitForSingleObject(event, 0), WAIT_TIMEOUT);
            wait.arm(b.s.land(), true, |_| Err(())).expect("the existing registration must suffice");
            b.s.cards[which].signal(done[which] + 1);
            assert_eq!(WaitForSingleObject(event, 5000), WAIT_OBJECT_0, "queue {which} did not wake the follower");
        }
        assert_eq!(b.s.land()[which], done[which] + 1);
    }
    assert!(b.gpu.complaints().is_empty());
}

/// Each queue in turn waits for a word nobody says, as one whose work never ends: it is named, and asking does not wait for it.
#[test]
fn a_queue_that_never_ends_is_named_while_the_game_stands_still() {
    let Some(b) = Bench::new() else { return };
    let through = b.s.land();
    for which in 0..CARDS {
        let never: ID3D12Fence = unsafe { b.gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
        // SAFETY: a queue and a fence of the bench's, which outlive the wait.
        unsafe { b.s.cards[which].queue.Wait(&never, 1) }.unwrap();
        b.s.cards[which].signal(through[which] + 1);
        let held = (lock(&b.s.cards[which].going), lock(&b.s.end));
        let told = b.s.standing();
        drop(held);
        // SAFETY: as above.
        unsafe { never.Signal(1) }.unwrap();
        assert!(told.starts_with("the card is not through") && told.ends_with(&format!(" {} of {}", through[which], through[which] + 1)) && !told.contains(','), "{told}");
        let since = Instant::now();
        while b.s.standing() != "the card is through with all its queues were given" {
            assert!(since.elapsed() < Duration::from_secs(5), "{}", b.s.standing());
            std::thread::yield_now();
        }
    }
    assert!(b.gpu.complaints().is_empty());
}

#[test]
fn the_cpu_profile_can_turn_async_dispatches_off() {
    for text in ["0", " off ", "FALSE", "no", "OFF", "false", "NO"] {
        assert_eq!(dispatch_type(Some(text)), D3D12_COMMAND_LIST_TYPE_DIRECT);
    }
    for text in [None, Some("1"), Some(""), Some("auto"), Some("Off")] {
        assert_eq!(dispatch_type(text), D3D12_COMMAND_LIST_TYPE_COMPUTE);
    }
}

/// Numbers in a buffer that lists copy from place to place: what is in the last says in which order they ran.
struct Bench {
    gpu: Gpu,
    s: Arc<Submission>,
    // Independent words really are independent resources. D3D12 tracks
    // simultaneous queue access at buffer granularity, even for disjoint bytes.
    places: [ID3D12Resource; 8],
}

impl Bench {
    fn new() -> Option<Bench> {
        let gpu = Gpu::get()?;
        let s = Arc::new(Submission::new(&gpu.device, gpu.queue.clone(), Mapper::new(&gpu.device).unwrap()).unwrap());
        let places = std::array::from_fn(|_| own_buffer(&gpu.device, 256).unwrap());
        Some(Bench { gpu, s, places })
    }

    fn put(&self, numbers: &[u32]) {
        for (place, number) in self.places[..numbers.len()].iter().zip(numbers) {
            self.gpu.write_buffer(place, 0, &number.to_le_bytes());
        }
    }

    fn has(&self, n: usize) -> Vec<u32> {
        self.places[..n].iter().map(|place| u32::from_le_bytes(self.gpu.read_buffer(place, 0, 4).try_into().unwrap())).collect()
    }

    /// A closed list that copies the number at `from` to `to`.
    fn copy(&self, compute: bool, from: u64, to: u64) -> Order {
        let o = self.s.open(compute).unwrap();
        let all = [D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC_ALL,
            SyncAfter: D3D12_BARRIER_SYNC_ALL,
            AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
            AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
        }];
        let group = [D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_GLOBAL,
            NumBarriers: 1,
            Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: all.as_ptr() },
        }];
        assert_ne!(from, to);
        // SAFETY: a fresh list and distinct buffers that live through the test.
        unsafe {
            o.list.Barrier(&group);
            o.list.CopyBufferRegion(&self.places[to as usize], 0, &self.places[from as usize], 0, 4);
            o.list.Barrier(&group);
            o.list.Close().unwrap();
        }
        Order::Run(o)
    }

    /// Until `f` says so, with what the thread that follows the queues does.
    fn until(&self, what: &str, f: impl Fn() -> bool) {
        let began = Instant::now();
        while !f() {
            assert!(began.elapsed() < Duration::from_secs(5), "{what}");
            self.s.land();
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    fn quiet(&self) {
        let said = self.gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }
}

#[test]
fn lists_the_card_is_through_with_are_begun_anew_ahead() {
    let Some(b) = Bench::new() else { return };
    b.put(&[5, 0, 0]);
    let done = Arc::new(Word::default());
    let pairs = |what: &[Mutex<Vec<usize>>; 2]| what.each_ref().map(|p| lock(p).len());
    // Two for graphics and one for dispatches, one after the other.
    let round = |value: u64| {
        b.s.go(0, vec![b.copy(false, 0, 1), b.copy(false, 1, 2)]);
        b.s.signal(0, &done, value);
        b.until("the batch", || done.now() == value);
        b.s.go(1, vec![b.copy(true, 2, 0)]);
        b.s.signal(1, &done, value + 1);
        b.until("the dispatches' batch", || done.now() == value + 1);
    };
    round(1);
    assert_eq!((pairs(&b.s.free), pairs(&b.s.ready)), ([2, 1], [0, 0]));
    // Nobody made them ready: whoever wants one begins it.
    round(3);
    assert_eq!((lock(&b.s.pairs).len(), b.s.counts.unready.load(Relaxed)), (3, 3));
    // The thread that does it, from now on (it ends with the process).
    let s = b.s.clone();
    std::thread::spawn(move || s.make_ready());
    b.until("they are ready", || pairs(&b.s.ready) == [2, 1]);
    round(5);
    b.until("they are ready again", || pairs(&b.s.ready) == [2, 1] && pairs(&b.s.free) == [0, 0]);
    round(7);
    assert_eq!((lock(&b.s.pairs).len(), b.s.counts.unready.load(Relaxed)), (3, 3), "none was made, none begun by who wanted it");
    assert_eq!(b.has(3), [5; 3]);
    b.quiet();
}

#[test]
fn queues_wait_for_each_others_words_whichever_comes_first() {
    let Some(b) = Bench::new() else { return };
    let words = [AtomicU64::new(0), AtomicU64::new(0)];
    let at = [words[0].as_ptr() as u64, words[1].as_ptr() as u64];
    b.put(&[7, 0, 0, 0]);
    // The one that waits is given to its queue first; and the third for a word of the second's.
    b.s.go(2, vec![Order::Wait { address: at[1], value: 3 }, b.copy(true, 2, 3)]);
    b.s.sent(2);
    b.s.go(1, vec![Order::Wait { address: at[0], value: 3 }, b.copy(true, 1, 2), Order::Write { address: at[1], value: 3 }]);
    b.s.sent(1);
    // (Their batches end before what they wait for is given to anybody.)
    let done: [Arc<Word>; 3] = Default::default();
    b.s.signal(1, &done[1], 12);
    b.s.signal(2, &done[2], 13);
    std::thread::sleep(Duration::from_millis(20));
    b.s.land();
    assert_eq!(words[1].load(Relaxed), 0, "it ran before what it waits for");
    assert!(done.iter().all(|d| d.now() == 0), "a batch is through that has not begun");
    b.s.go(0, vec![b.copy(false, 0, 1), Order::Write { address: at[0], value: 3 }, Order::Note { address: at[0] + 4, value: 9 }]);
    b.s.signal(0, &done[0], 11);
    b.until("the queues are not through", || done.iter().map(|d| d.now()).eq([11, 12, 13]));
    assert_eq!(b.has(4), [7; 4]);
    assert_eq!(words.each_ref().map(|w| w.load(Relaxed)), [3 | 9 << 32, 3], "what the processor finds in memory");
    // (Two were waited for before anybody was seen to write them; nothing is left of that.)
    let s = &b.s.signals;
    assert_eq!([&s.waits, &s.writes, &s.strange, &s.fell, &s.gone].map(|c| c.load(Relaxed)), [2, 2, 2, 0, 0]);
    b.until("words are late for ever", || !s.any_late());
    // Everything of a batch goes out in as few calls as its waits and writes allow.
    let before = b.s.counts.calls[0].load(Relaxed);
    b.s.go(0, vec![b.copy(false, 0, 1), b.copy(false, 1, 2)]);
    b.s.go(0, vec![b.copy(false, 2, 3), Order::Write { address: at[0], value: 4 }, b.copy(false, 0, 1)]);
    b.s.sent(0);
    assert_eq!(b.s.counts.calls[0].load(Relaxed), before + 2);
    b.s.signal(0, &done[0], 12);
    b.until("the second batch", || done[0].now() == 12);
    assert_eq!(words[0].load(Relaxed), 4 , "the whole word is written");
    b.quiet();
}

#[test]
fn a_queue_waits_for_what_the_processor_writes() {
    for which in [0, 3] {
        for_the_processor(which);
    }
}

fn for_the_processor(which: usize) {
    let Some(b) = Bench::new() else { return };
    let words = [AtomicU64::new(0), AtomicU64::new(0)];
    let at = words.each_ref().map(|w| w.as_ptr() as u64);
    b.put(&[5, 0]);
    let done: Arc<Word> = Arc::default();
    let waits = |address: u64, value| {
        b.s.go(which, vec![Order::Wait { address, value }, b.copy(which != 0, 0, 1)]);
        b.s.signal(which, &done, value);
        std::thread::sleep(Duration::from_millis(20));
        b.s.land();
        assert_ne!(done.now(), value, "it did not wait");
    };
    // We are told of the first word.
    waits(at[0], 1);
    words[0].store(1, Release);
    b.s.told(at[0], 1);
    b.until("the word was told", || done.now() == 1);
    waits(at[0], 2);
    b.s.told(at[0], 2);
    b.until("the word was told again", || done.now() == 2);
    // Of the second nobody says anything: it is looked at.
    waits(at[1], 3);
    assert!(b.s.signals.any_late());
    words[1].store(4, Release);
    b.until("the word was looked at", || done.now() == 3);
    assert_eq!(b.has(2), [5, 5]);
    // One that was reached long ago holds nobody up.
    b.s.go(which, vec![Order::Wait { address: at[1], value: 4 }, b.copy(which != 0, 0, 1)]);
    b.s.signal(which, &done, 4);
    b.until("a word that was there", || done.now() == 4);
    b.quiet();
}

/// The engine's words lie in a heap of more than a gigabyte. (Asked what is at such an address, Windows walks to the heap's end: a frame took
/// 110 ms instead of 20, two for every word.)
#[test]
fn a_word_in_a_large_heap_is_looked_at_in_no_time() {
    use windows::Win32::System::Memory::*;
    const BYTES: usize = 256 << 20;
    let Some(b) = Bench::new() else { return };
    // SAFETY: memory of our own, given back below; a word in it.
    let word = unsafe {
        let heap = VirtualAlloc(None, BYTES, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
        assert!(!heap.is_null());
        for page in (0..BYTES).step_by(4096) {
            heap.cast::<u8>().add(page).write(1);
        }
        heap.cast::<u64>().write(0);
        AtomicU64::from_ptr(heap.cast())
    };
    let done: Arc<Word> = Arc::default();
    b.put(&[4, 0]);
    // For one that waits, and for one that the card wrote.
    b.s.go(0, vec![Order::Wait { address: word.as_ptr() as u64, value: 1 }, b.copy(false, 0, 1)]);
    b.s.signal(0, &done, 1);
    let best = |f: &dyn Fn()| {
        let took = |_| {
            let began = Instant::now();
            f();
            began.elapsed()
        };
        (0..20).map(took).min().unwrap()
    };
    let looks = best(&|| _ = b.s.land());
    assert!(looks < Duration::from_micros(150), "{looks:?} for a look at a word");
    word.store(1, Release);
    b.until("the word was looked at", || done.now() == 1);
    b.s.go(0, vec![Order::Write { address: word.as_ptr() as u64, value: 2 }]);
    b.s.signal(0, &done, 2);
    b.until("a batch that writes", || done.now() == 2);
    assert_eq!(word.load(Relaxed), 2);
    b.quiet();
    // SAFETY: nobody looks there any more.
    unsafe { VirtualFree(word.as_ptr().cast(), 0, MEM_RELEASE).unwrap() };
}

#[test]
fn a_missing_tail_needs_a_wait_before_an_independent_list() {
    use crate::render::layouts::{Range, Tracker};
    use crate::render::textures::{DEPTH, Shape, Textures, UNORDERED};
    let Some(b) = Bench::new() else { return };
    let textures = Textures::new(&b.gpu.device).unwrap();
    let shape = Shape { dimension: 3, width: 64, height: 64, depth: 1, mips: 1, format: 53, samples: 1, flags: DEPTH | UNORDERED };
    let tex = Arc::new(textures.make(shape).unwrap());
    textures.give_twins(&tex);
    let mut first = b.s.open(false).unwrap();
    let mut t = Tracker::default();
    t.state(&tex, Range::whole(&tex), true, true);
    t.emit(&first.list);
    t.state(&tex, Range::whole(&tex), false, true);
    // SAFETY: the handover back from the twin is still pending when this list closes.
    unsafe { first.list.Close().unwrap() };
    let Order::Run(mut last) = b.copy(false, 1, 2) else { unreachable!() };
    first.name = 17;
    first.leads = Some(t.split());
    last.behind = first.name;
    b.s.go(0, vec![Order::Run(first)]);
    b.s.forgotten(vec![Order::Run(last)]);
    let next = b.s.open(false).unwrap();
    let mut other = Tracker::default();
    other.state(&tex, Range::whole(&tex), true, true);
    other.emit(&next.list);
    other.leave();
    other.emit(&next.list);
    // SAFETY: the next list takes the texture from home again.
    unsafe { next.list.Close().unwrap() };
    b.s.go(0, vec![Order::Run(next)]);
    assert_eq!(lock(&b.s.cards[0].going).group.len(), 3, "the missing end must run between the two");
    let done = Arc::new(Word::default());
    b.s.signal(0, &done, 1);
    b.until("the batch", || done.now() == 1);
    assert_eq!(lock(&b.s.free[0]).len(), 3);
    b.quiet();
}

#[test]
fn paths_wait_at_readers_on_each_queue_and_at_retirement() {
    let Some(b) = Bench::new() else { return };
    b.put(&[7, 0, 0, 0, 9, 0]);
    let Order::Run(mut paths) = b.copy(true, 0, 1) else { unreachable!() };
    paths.vipt_paths = true;
    let Order::Run(mut trace) = b.copy(false, 4, 5) else { unreachable!() };
    trace.traces = true;
    let word = AtomicU64::new(0);
    let graphics = Arc::<Word>::default();
    let compute = Arc::<Word>::default();
    // SAFETY: the fence, word and buffers live through completion on all queues.
    let gate: ID3D12Fence = unsafe { b.gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
    unsafe { b.s.cards[BESIDE].queue.Wait(&gate, 1) }.unwrap();
    b.s.go(0, vec![
        Order::Beside(paths),
        Order::Run(trace),
        Order::Write { address: word.as_ptr() as u64, value: 5 },
    ]);
    b.s.signal(0, &graphics, 1);
    let completed = |q: usize| unsafe { b.s.cards[q].done.GetCompletedValue() };
    b.until("unrelated trace and engine signal", || completed(0) == 1 && word.load(Acquire) == 5);
    for (q, done, n) in [(0, &graphics, 2), (1, &compute, 1)] {
        let Order::Run(mut reader) = b.copy(q != 0, 1, 2 + q as u64) else { unreachable!() };
        reader.reads_vipt_paths = true;
        b.s.go(q, vec![Order::Run(reader)]);
        b.s.signal(q, done, n);
    }
    std::thread::sleep(Duration::from_millis(50));
    b.s.land();
    let pending = (completed(0), completed(1), graphics.now(), compute.now());
    unsafe { gate.Signal(1) }.unwrap();
    b.until("both consumers", || graphics.now() == 2 && compute.now() == 1);
    assert_eq!(pending, (1, 0, 0, 0));
    assert_eq!(b.has(6), [7, 7, 7, 7, 9, 9]);
    b.quiet();
}

/// Builds beside the graphics queue: they run behind what was sent before them, lists that do not trace go on meanwhile, the first that does waits,
/// and so does what the engine is told of the batch whose memory they read.
#[test]
fn who_traces_waits_for_builds_beside_the_graphics_queue() {
    let Some(b) = Bench::new() else { return };
    let beside = |from, to| match b.copy(true, from, to) {
        Order::Run(o) => Order::Beside(o),
        _ => unreachable!(),
    };
    let traces = |from, to| match b.copy(false, from, to) {
        Order::Run(mut o) => {
            o.traces = true;
            Order::Run(o)
        }
        _ => unreachable!(),
    };
    let done: Arc<Word> = Arc::default();
    let completed = |card: usize| unsafe { b.s.cards[card].done.GetCompletedValue() };
    b.put(&[7, 0, 0, 9, 0, 0, 0]);
    // The queue for builds stands still until this test lets it go.
    // SAFETY: plain calls; the fence lives as long as the test.
    let hold: ID3D12Fence = unsafe { b.gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
    unsafe { b.s.cards[BESIDE].queue.Wait(&hold, 1) }.unwrap();
    b.s.go(0, vec![b.copy(false, 0, 1), beside(1, 2), b.copy(false, 3, 4)]);
    b.s.signal(0, &done, 1);
    b.until("the lists that do not trace", || completed(0) == 1);
    b.s.land();
    assert_eq!((b.has(5), done.now(), lock(&b.s.free[0]).len()), (vec![7, 7, 0, 9, 9], 0, 0), "the builds still read memory of the batch");
    b.s.go(0, vec![traces(2, 5)]);
    b.s.signal(0, &done, 2);
    std::thread::sleep(Duration::from_millis(50));
    b.s.land();
    assert_eq!((completed(0), done.now()), (1, 0), "nothing is traced before it is built");
    // SAFETY: as above.
    unsafe { hold.Signal(1) }.unwrap();
    b.until("all of it", || done.now() == 2);
    assert_eq!(b.has(6), [7, 7, 7, 9, 9, 7]);
    let count = |c: &AtomicU64| c.load(Relaxed);
    assert_eq!([&b.s.counts.joined, &b.s.counts.over].map(count), [1, 0]);

    // Builds that are through by then are not waited for; and a word that others wait for is not written before they are.
    b.s.go(0, vec![beside(0, 6)]);
    b.until("builds alone", || completed(BESIDE) == 2);
    b.s.go(0, vec![traces(6, 5)]);
    assert_eq!([&b.s.counts.joined, &b.s.counts.over].map(count), [1, 1]);
    unsafe { b.s.cards[BESIDE].queue.Wait(&hold, 2) }.unwrap();
    let word = Box::new(AtomicU64::new(0));
    b.s.go(0, vec![beside(3, 6), Order::Write { address: word.as_ptr() as u64, value: 5 }]);
    b.s.signal(0, &done, 3);
    std::thread::sleep(Duration::from_millis(50));
    b.s.land();
    assert_eq!((word.load(Relaxed), done.now(), count(&b.s.counts.joined)), (0, 2, 2));
    unsafe { hold.Signal(2) }.unwrap();
    b.until("the word", || done.now() == 3 && word.load(Relaxed) == 5);
    assert_eq!(b.has(7)[5..], [7, 9]);
    // Only the graphics queue has one beside it.
    b.s.go(1, vec![beside(0, 1)]);
    assert_eq!(count(&b.s.counts.wrong), 1);
    b.quiet();
}

#[test]
fn a_list_cannot_resume_a_split_that_was_thrown_away() {
    let Some(b) = Bench::new() else { return };
    let Order::Run(mut first) = b.copy(false, 0, 1) else { unreachable!() };
    let Order::Run(mut next) = b.copy(false, 1, 2) else { unreachable!() };
    first.name = 17;
    first.leads = Some(Box::default());
    next.behind = first.name;
    b.s.forgotten(vec![Order::Run(first)]);
    // Builds that read what it was to write do not run either.
    let Order::Run(mut builds) = b.copy(true, 1, 2) else { unreachable!() };
    next.name = 18;
    builds.behind = next.name;
    b.s.go(0, vec![Order::Run(next), Order::Beside(builds)]);
    assert_eq!([0, BESIDE].map(|q| b.s.counts.ran[q].load(Relaxed)), [0; 2], "the expected layouts were never established");
    assert_eq!(b.s.counts.torn.load(Relaxed), 2);
    assert_eq!(b.s.free.each_ref().map(|f| lock(f).len()), [2, 1]);
}

#[test]
fn lists_are_used_again_when_their_batch_is_through() {
    let Some(b) = Bench::new() else { return };
    let done: Arc<Word> = Arc::default();
    b.put(&[1, 2, 3]);
    for round in 1..=4 {
        b.s.go(0, (0..3).map(|_| b.copy(false, 0, 1)).collect());
        b.s.signal(0, &done, round);
        b.until("a round", || done.now() == round);
    }
    assert_eq!(lock(&b.s.pairs).len(), 3, "the lists of the first round do for all");
    // A list for dispatches does not go to the queue for graphics; one that is not to run is free again at once.
    b.s.go(0, vec![b.copy(true, 0, 1)]);
    b.s.forgotten(vec![b.copy(false, 0, 1), Order::Write { address: 0, value: 1 }]);
    b.s.waste(match b.copy(false, 0, 1) {
        Order::Run(o) => o,
        _ => unreachable!(),
    });
    // And one for a list of the engine's that is none of ours.
    let nobody = 5usize;
    match b.copy(false, 0, 1) {
        Order::Run(o) => b.s.send(o, std::ptr::from_ref(&nobody) as usize),
        _ => unreachable!(),
    }
    let c = &b.s.counts;
    assert_eq!([&c.wrong, &c.stale, &c.nowhere].map(|c| c.load(Relaxed)), [1, 1, 1]);
    assert_eq!(b.s.free.each_ref().map(|f| lock(f).len()), [3, 1]);
    assert!(b.s.line().contains("12+0+0+0+0+0+0+0 run in 4+0+0+0+0+0+0+0 calls"), "{}", b.s.line());
    b.quiet();
}

#[test]
fn who_sleeps_on_a_word_is_woken() {
    let waits = || super::WAITS.iter().map(|n| n.load(Relaxed)).collect::<Vec<_>>();
    // Whether the thread slept. (On a busy PC it may not get so far before the word is there: then there was nothing to wait for.)
    let slept = || {
        let word: Arc<Word> = Arc::default();
        // (It counts in 56 bits: this is one before the count begins anew.)
        word.reached((1 << 56) - 1);
        let before = waits();
        word.wait((1 << 56) - 3);
        let (goes, begins) = std::sync::mpsc::channel();
        let sleeper = {
            let word = word.clone();
            std::thread::spawn(move || {
                let began = Instant::now();
                goes.send(()).unwrap();
                word.wait(1);
                began.elapsed()
            })
        };
        begins.recv().unwrap();
        // (Not so long that it looks by itself.)
        std::thread::sleep(Duration::from_millis(10));
        word.reached(1 << 56);
        std::thread::sleep(Duration::from_millis(5));
        word.reached(1 << 56 | 1);
        let slept = sleeper.join().unwrap();
        assert!((Duration::from_millis(10)..Duration::from_millis(1000)).contains(&slept), "{slept:?}");
        let new: Vec<_> = waits().iter().zip(before).map(|(a, b)| a - b).collect();
        assert_eq!((new[0] + new[1], new[2] + new[3]), if new[2] + new[3] == 1 { (1, 1) } else { (2, 0) }, "{new:?}");
        new[2] + new[3] == 1
    };
    assert!((0..50).any(|_| slept()));
}

/// What lists use may go when none is begun that the card is not through with, and none is begun meanwhile.
#[test]
fn nothing_is_recorded_or_runs_while_something_goes() {
    let Some(b) = Bench::new() else { return };
    let still = |f: &mut dyn FnMut()| {
        let (began, mut ran) = (Instant::now(), 0);
        let how = b.s.still(&mut || {
            ran += 1;
            f();
        });
        assert_eq!(ran, usize::from(how.is_ok()));
        (how, began.elapsed())
    };
    b.put(&[7, 0]);
    assert_eq!(still(&mut || {}).0, Ok(()));
    // Not sent yet: another thread may be about to, but nobody waits for that for long.
    let list = b.copy(false, 0, 1);
    let (how, took) = still(&mut || {});
    assert!(how == Err([1, 0]) && (UNSENT..THROUGH / 2).contains(&took), "{how:?} {took:?}");
    // Sent, and behind a word that somebody writes in a while.
    let word = Box::leak(Box::new(AtomicU64::new(0)));
    let done: Arc<Word> = Arc::default();
    b.s.go(0, vec![Order::Wait { address: word.as_ptr() as u64, value: 1 }, list]);
    b.s.signal(0, &done, 1);
    let s = b.s.clone();
    let writer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        word.store(1, Relaxed);
        s.told(word.as_ptr() as u64, 1);
        // (What the thread that follows the queues does.)
        while done.now() == 0 {
            s.land();
        }
    });
    // Who wants to begin one meanwhile has to wait.
    let (s, asks, has) = (b.s.clone(), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    let theirs = (asks.clone(), has.clone());
    let mut other = None;
    let (how, took) = still(&mut || {
        let (s, (asks, has)) = (s.clone(), theirs.clone());
        other = Some(std::thread::spawn(move || {
            asks.store(1, Release);
            let open = s.open(false).unwrap();
            has.store(1, Release);
            open
        }));
        while theirs.0.load(Acquire) == 0 {
            std::thread::yield_now();
        }
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(theirs.1.load(Acquire), 0, "a list was begun");
    });
    assert!(how == Ok(()) && took >= Duration::from_millis(40), "it was not through: {how:?} {took:?}");
    writer.join().unwrap();
    assert_eq!(b.has(2), [7, 7]);
    let open = other.expect("it ran").join().unwrap();
    assert_eq!((asks.load(Acquire), has.load(Acquire)), (1, 1));
    // That one counts from now on, until it is clear that it will not run.
    assert_eq!(still(&mut || {}).0, Err([1, 0]));
    b.s.waste(open);
    assert_eq!(still(&mut || {}).0, Ok(()));
    b.quiet();
}

/// Something a list may have in it goes when the card is through with all that were begun before that was taken away.
#[test]
fn it_is_known_when_all_lists_of_a_time_are_through() {
    let Some(b) = Bench::new() else { return };
    b.put(&[7, 0]);
    let early = Instant::now();
    let list = b.copy(false, 0, 1);
    let then = Instant::now();
    assert!(b.s.through(early) && !b.s.through(then));
    let done: Arc<Word> = Arc::default();
    b.s.go(0, vec![list]);
    b.s.signal(0, &done, 1);
    while done.now() == 0 {
        b.s.land();
    }
    assert!(b.s.through(then) && b.has(2) == [7, 7]);
    // Another in the same memory is another.
    let open = b.s.open(false).unwrap();
    assert!(open.number == 0 && b.s.through(then) && !b.s.through(Instant::now()));
    b.s.waste(open);
    assert!(b.s.through(Instant::now()));
    b.quiet();
}

/// With the thread that follows them.
#[test]
fn a_thread_follows_the_queues() {
    let Some(b) = Bench::new() else { return };
    let s = b.s.clone();
    // (It goes on until the test's process ends.)
    std::thread::spawn(move || s.work());
    let word = Box::leak(Box::new(AtomicU64::new(0)));
    let done: Arc<Word> = Arc::default();
    b.put(&[8, 0]);
    let began = Instant::now();
    for n in 1..=200u64 {
        // (For each of them: where every processor is busy, the thread may have to wait its turn for each.)
        let sent = Instant::now();
        b.s.go(1, vec![b.copy(true, 0, 1), Order::Write { address: word.as_ptr() as u64, value: n }]);
        b.s.signal(1, &done, n);
        while done.now() < n {
            assert!(sent.elapsed() < Duration::from_secs(10), "batch {n}");
            std::thread::yield_now();
        }
        assert_eq!(word.load(Relaxed), n, "a batch is through before a word it wrote is in memory");
    }
    println!("{:.0} us for a batch there and back", began.elapsed().as_micros() as f64 / 200.0);
    b.quiet();
}

/// A frame's end that does not get on: Ray Reconstruction copies a number, and a list behind it copies that.
#[test]
fn the_next_frame_waits_for_the_end_of_the_last_only_where_they_meet() {
    let Some(b) = Bench::new() else { return };
    overlap::is_ready(true);
    b.put(&[1, 2, 3, 4, 0, 0, 0, 0]);
    // SAFETY: a plain question.
    let va = |i: u64| unsafe { b.places[i as usize].GetGPUVirtualAddress() };
    let copy = |compute: bool, from: u64, to: u64| {
        let Order::Run(mut open) = b.copy(compute, from, to) else { unreachable!() };
        let mut touch = Box::new(overlap::Touch { program: 7, ..Default::default() });
        touch.bytes(va(from), 4, false);
        touch.bytes(va(to), 4, true);
        open.touch = Some(touch);
        open
    };
    let done = Arc::new(Word::default());
    let word = AtomicU64::new(0);
    let at = word.as_ptr() as u64;
    // SAFETY: a plain creation, and a fence that lives as long as the test.
    let hold: ID3D12Fence = unsafe { b.gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
    // SAFETY: as above.
    unsafe { b.s.cards[LAST].queue.Wait(&hold, 1) }.unwrap();
    b.s.go(0, vec![b.copy(false, 0, 4), Order::Alone(copy(true, 4, 5)), Order::Run(copy(false, 5, 6)), Order::Write { address: at, value: 1 }]);
    b.s.signal(0, &done, 1);
    assert!(b.s.at_the_end());
    b.s.is_over(&[]);
    assert!(!b.s.at_the_end());
    // The next frame has begun, and is not told of before the last.
    // (It says the last's word again, which is no reason to wait.)
    b.s.go(0, vec![Order::Write { address: at, value: 2 }, Order::Run(copy(false, 1, 7))]);
    b.s.signal(0, &done, 2);
    b.until("the next frame waited", || b.has(8)[7] == 2);
    b.s.land();
    assert_eq!((b.has(8), done.now(), word.load(Relaxed)), (vec![1, 2, 3, 4, 1, 1, 0, 2], 0, 0));
    assert_eq!(b.s.overlaps.waited.load(Relaxed), 0);
    // One that reads what the end writes does wait, and one queue's wait is not another's.
    b.s.go(1, vec![Order::Run(copy(true, 6, 2))]);
    b.s.signal(1, &Arc::default(), 1);
    b.s.go(0, vec![Order::Run(copy(false, 6, 3)), Order::Run(copy(false, 3, 0)), Order::Write { address: at, value: 3 }]);
    b.s.signal(0, &done, 3);
    assert_eq!(b.s.overlaps.waited.load(Relaxed), 2);
    std::thread::sleep(Duration::from_millis(20));
    b.s.land();
    assert_eq!((done.now(), word.load(Relaxed)), (0, 0));
    // SAFETY: as above.
    unsafe { hold.Signal(1) }.unwrap();
    b.until("the frames", || done.now() == 3 && word.load(Relaxed) == 3);
    b.until("the other queue", || b.has(8)[2] == 1);
    assert_eq!(b.has(8), [1, 2, 1, 1, 1, 1, 1, 2]);
    // One that does not say what it touches waits; and an end without a present goes on as one queue would.
    b.s.go(0, vec![Order::Alone(copy(true, 1, 4)), Order::Run(copy(false, 4, 5))]);
    b.s.goes_on();
    assert!(!b.s.at_the_end());
    b.s.go(0, vec![Order::Run(copy(false, 5, 6))]);
    b.s.signal(0, &done, 4);
    b.until("the frame without a present", || done.now() == 4);
    assert_eq!(b.has(8), [1, 2, 1, 1, 2, 2, 2, 2]);
    b.s.goes_on();
    // Where the window is on another queue it all stays on one.
    overlap::is_ready(false);
    b.s.go(0, vec![Order::Alone(copy(true, 0, 4)), Order::Run(copy(false, 4, 5))]);
    assert!(!b.s.at_the_end());
    b.s.signal(0, &done, 5);
    b.until("the frame on one queue", || done.now() == 5);
    assert_eq!(b.has(6), [1, 2, 1, 1, 1, 1]);
    b.quiet();
}

/// What an end left in our own memory waits there for the next end, and goes to its place in a frame that has none.
#[test]
fn the_lights_measure_is_brought_when_a_frame_has_no_end() {
    let Some(b) = Bench::new() else { return };
    overlap::is_ready(true);
    b.put(&[1]);
    // The two sixteen-byte measurements share one buffer, separate from the list markers.
    let measures_buffer = own_buffer(&b.gpu.device, 32).unwrap();
    let mut values = [0; 32];
    (values[0], values[16]) = (1, 2);
    b.gpu.write_buffer(&measures_buffer, 0, &values);
    // SAFETY: a plain question.
    let va = unsafe { measures_buffer.GetGPUVirtualAddress() };
    let heap = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 1, ..Default::default() };
    // SAFETY: a plain creation, and a plain question; the heap lives as long as the test.
    let heap: ID3D12DescriptorHeap = unsafe { b.gpu.device.CreateDescriptorHeap(&heap) }.unwrap();
    let at = unsafe { heap.GetCPUDescriptorHandleForHeapStart() };
    // (A list that says it writes the sixteen bytes at `to`, and copies a number elsewhere.)
    let measures = |to: u64| {
        let Order::Run(mut open) = b.copy(false, 0, 7) else { unreachable!() };
        let mut touch = Box::new(overlap::Touch { program: overlap::MEASURES, ..Default::default() });
        touch.bytes(va + to, 16, true);
        touch.later = Some(overlap::Later { buffer: measures_buffer.clone(), from: to, va: va + to, place: 0, at, address: to, buffers: std::sync::Weak::new() });
        open.touch = Some(touch);
        Order::Run(open)
    };
    let begins = || {
        let Order::Run(mut open) = b.copy(true, 0, 6) else { unreachable!() };
        open.touch = Some(Box::default());
        Order::Alone(open)
    };
    let pending = || lock(&b.s.end).light.is_pending();
    let present = || {
        b.s.is_over(&[]);
        b.s.goes_on();
    };
    let done = Arc::new(Word::default());
    b.s.go(0, vec![measures(0), measures(16)]);
    present();
    b.s.go(0, vec![begins(), measures(0)]);
    present();
    assert!(pending());
    // The next frame has no end: its present brings the measure there, behind the last end.
    let waited = b.s.overlaps.waited.load(Relaxed);
    b.s.goes_on();
    assert!(!pending());
    b.s.signal(0, &done, 1);
    b.until("the frames", || done.now() == 1);
    assert!(b.s.overlaps.waited.load(Relaxed) - waited <= 1);
    overlap::is_ready(false);
    assert!(lock(&b.s.pairs).iter().all(|p| !p.begun), "a list was forgotten");
    b.quiet();
}

/// Textures that the end of a frame has nothing to do with go to the title's processor in front of it, and the frame's word is behind both.
#[test]
fn what_the_end_leaves_alone_goes_ahead_of_it() {
    let Some(b) = Bench::new() else { return };
    overlap::is_ready(true);
    b.put(&[1, 2, 3, 4, 0, 0, 0, 0]);
    let copy = |compute: bool, from: u64, to: u64, reads: u32| {
        let Order::Run(mut open) = b.copy(compute, from, to) else { unreachable!() };
        let mut touch = Box::<overlap::Touch>::default();
        touch.reads(reads, overlap::By::Copy);
        open.touch = Some(touch);
        open
    };
    let done = Arc::new(Word::default());
    let word = AtomicU64::new(0);
    let at = word.as_ptr() as u64;
    // SAFETY: a plain creation, and fences that live as long as the test.
    let hold: ID3D12Fence = unsafe { b.gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
    // SAFETY: as above.
    unsafe { b.s.cards[LAST].queue.Wait(&hold, 1) }.unwrap();
    // (The end reads texture 9.)
    b.s.go(0, vec![Order::Alone(copy(true, 0, 4, 9)), Order::Run(copy(false, 1, 5, 8)), Order::Run(copy(false, 2, 6, 9)), Order::Write { address: at, value: 1 }]);
    b.s.is_over(&[]);
    b.s.signal(0, &done, 1);
    b.until("what goes ahead", || b.has(8)[5] == 2);
    // Who begins a frame goes on meanwhile: nothing of the end is any of his business.
    b.until("who begins the next frame but one", || {
        b.s.land();
        done.soon.load(Relaxed) == 1
    });
    done.wait_soon(1);
    assert_eq!((b.has(8)[6], done.now(), word.load(Relaxed)), (0, 0, 0));
    // SAFETY: as above.
    unsafe { hold.Signal(1) }.unwrap();
    b.until("the end", || done.now() == 1 && word.load(Relaxed) == 1);
    assert_eq!(b.has(8), [1, 2, 3, 4, 1, 2, 3, 0]);
    // With the engine's queue held up, the end's word waits for what went ahead.
    // SAFETY: as above.
    unsafe { b.s.cards[0].queue.Wait(&hold, 2) }.unwrap();
    b.s.go(0, vec![Order::Alone(copy(true, 3, 4, 9)), Order::Run(copy(false, 0, 7, 8)), Order::Write { address: at, value: 2 }]);
    b.s.is_over(&[]);
    b.s.signal(0, &done, 2);
    std::thread::sleep(Duration::from_millis(20));
    b.s.land();
    assert_eq!((done.now(), word.load(Relaxed), done.soon.load(Relaxed)), (1, 1, 1));
    // SAFETY: as above.
    unsafe { hold.Signal(2) }.unwrap();
    b.until("the second end", || done.now() == 2 && word.load(Relaxed) == 2);
    assert_eq!(b.has(8), [1, 2, 3, 4, 4, 2, 3, 1]);
    // An end with an answer for the processor is waited for.
    let asks = Order::Run({
        let mut open = copy(false, 2, 6, 9);
        open.touch.as_mut().unwrap().asks = true;
        open
    });
    // SAFETY: as above.
    unsafe { b.s.cards[LAST].queue.Wait(&hold, 3) }.unwrap();
    b.s.go(0, vec![Order::Alone(copy(true, 0, 4, 9)), asks]);
    b.s.is_over(&[]);
    b.s.signal(0, &done, 3);
    std::thread::sleep(Duration::from_millis(20));
    b.s.land();
    assert_eq!((done.now(), done.soon.load(Relaxed)), (2, 2));
    // SAFETY: as above.
    unsafe { hold.Signal(3) }.unwrap();
    b.until("the third end", || done.now() == 3);
    // A frame without an end is not behind the end of the one before it: that is waited for.
    // SAFETY: as above.
    unsafe { b.s.cards[LAST].queue.Wait(&hold, 4) }.unwrap();
    b.s.go(0, vec![Order::Alone(copy(true, 0, 4, 9)), Order::Run(copy(false, 1, 5, 8))]);
    b.s.is_over(&[]);
    b.s.goes_on();
    b.s.signal(0, &done, 4);
    b.s.goes_on();
    b.s.signal(0, &done, 5);
    b.until("the fourth frame", || {
        b.s.land();
        done.soon.load(Relaxed) == 4
    });
    std::thread::sleep(Duration::from_millis(20));
    b.s.land();
    assert_eq!((done.now(), done.soon.load(Relaxed)), (3, 4));
    // SAFETY: as above.
    unsafe { hold.Signal(4) }.unwrap();
    b.until("the frame without an end", || done.now() == 5);
    overlap::is_ready(false);
    assert!(lock(&b.s.pairs).iter().all(|p| !p.begun), "a list was forgotten");
    b.quiet();
}

/// Lists begun, sent and given back by three threads at once while two follow the queues: what each keeps is there until its batch is through, is gone
/// before anybody hears of that, and needs no new memory from the second time on.
#[test]
fn what_lists_keep_goes_with_their_batch_while_others_begin_some() {
    const ROUNDS: u64 = 200;
    for optimize in [false, true] {
        let Some(mut b) = Bench::new() else { return };
        Arc::get_mut(&mut b.s).unwrap().signals.optimize = optimize;
        let done: [Arc<Word>; 3] = Default::default();
        let over = AtomicU64::new(0);
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| while over.load(Acquire) < 3 {
                    b.s.land();
                });
            }
            for which in 0..3 {
                let (s, gpu, done, over) = (&b.s, &b.gpu.device, &done[which], &over);
                scope.spawn(move || {
                    // (Each its own, to see what is left of a batch.)
                    let shelf = crate::render::shelf::Shelf::default();
                    let began = Instant::now();
                    let (mut wrong, mut rooms) = (0, HashMap::new());
                    for n in 1..=ROUNDS {
                        let mut open = s.open(which != 0).unwrap();
                        // SAFETY: a fresh list of ours, with no commands.
                        unsafe { open.list.Close() }.unwrap();
                        let number = open.number;
                        open.holds.extend((0..3).map(|_| shelf.take(gpu, 512).unwrap().0));
                        open.touch = Some(Box::default());
                        s.go(which, vec![Order::Run(open)]);
                        wrong += u64::from(shelf.used() == 0);
                        s.signal(which, done, n);
                        while done.now() < n && began.elapsed() < Duration::from_secs(60) {
                            std::hint::spin_loop();
                        }
                        wrong += u64::from(shelf.used() != 0);
                        // (The other two take turns with theirs.)
                        if which == 0 {
                            let room = lock(&s.pairs)[number].holds.capacity();
                            wrong += u64::from(room < 3 || *rooms.entry(number).or_insert(room) != room);
                        }
                    }
                    over.fetch_add(1, Release);
                    assert_eq!((wrong, done.now()), (0, ROUNDS));
                });
            }
        });
        assert!(lock(&b.s.pairs).iter().all(|p| !p.begun && !p.sent && p.holds.is_empty()));
        b.quiet();
    }
}

/// A list nobody on the card waits for runs behind the word that others wait for. The engine hears of the batch only when that is through too.
#[test]
fn a_late_list_runs_behind_the_word_and_belongs_to_its_batch() {
    let Some(b) = Bench::new() else { return };
    let shelf = crate::render::shelf::Shelf::default();
    let late = |from, to, behind| match b.copy(true, from, to) {
        Order::Run(mut o) => {
            o.behind = behind;
            o.holds.push(shelf.take(&b.gpu.device, 512).unwrap().0);
            Order::Late(o)
        }
        _ => unreachable!(),
    };
    let named = |order, name| match order {
        Order::Run(mut o) => {
            o.name = name;
            Order::Run(o)
        }
        _ => unreachable!(),
    };
    let word = Box::new(AtomicU64::new(0));
    let address = word.as_ptr() as u64;
    let done: [Arc<Word>; 2] = Default::default();
    b.put(&[1, 2, 0, 0, 0, 0]);
    b.s.go(1, vec![named(b.copy(true, 0, 2), 5), late(0, 3, 5), Order::Write { address, value: 1 }]);
    // The other queue goes on at the word, though the late list was not even sent; and changes what that one reads.
    b.s.go(0, vec![Order::Wait { address, value: 1 }, b.copy(false, 1, 0)]);
    b.s.signal(0, &done[0], 1);
    b.until("who waits for the word", || done[0].now() == 1);
    assert_eq!(b.has(4), [2, 2, 1, 0]);
    // SAFETY: plain calls; the fence lives as long as the test.
    let hold: ID3D12Fence = unsafe { b.gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
    unsafe { b.s.cards[1].queue.Wait(&hold, 1) }.unwrap();
    b.s.signal(1, &done[1], 1);
    std::thread::sleep(Duration::from_millis(50));
    b.s.land();
    assert_eq!((done[1].now(), shelf.used()), (0, 512), "the late list has not run yet");
    // SAFETY: as above.
    unsafe { hold.Signal(1) }.unwrap();
    b.until("its batch", || done[1].now() == 1);
    assert_eq!((b.has(4), shelf.used()), (vec![2, 2, 1, 2], 0));

    // With no word behind it, it runs in front of the next list; and at the end of the batch, if there is none.
    b.put(&[4, 0, 0, 0, 0, 0]);
    b.s.go(1, vec![late(0, 1, 0), b.copy(true, 1, 2), late(2, 3, 0)]);
    b.s.signal(1, &done[1], 2);
    b.until("two of them", || done[1].now() == 2);
    assert_eq!(b.has(4), [4; 4]);

    // It never runs without the list it goes with: that one is of the wrong kind, or the engine's list began anew.
    let torn = b.s.counts.torn.load(Relaxed);
    b.s.go(1, vec![named(b.copy(false, 0, 5), 9), late(0, 4, 9)]);
    b.s.forgotten(vec![late(0, 4, 0)]);
    b.s.signal(1, &done[1], 3);
    b.until("nothing", || done[1].now() == 3);
    assert_eq!((b.has(6)[4..].to_vec(), b.s.counts.torn.load(Relaxed) - torn, shelf.used()), (vec![0, 0], 1, 0));
    assert!(lock(&b.s.pairs).iter().all(|p| !p.begun), "a list was forgotten");
    b.quiet();
}

/// A list that is through is none the card was at, one that waits on its queue was not begun ([`crate::render::trail`]).
#[test]
#[ignore = "by itself: what the card was at is asked once in a process"]
fn a_list_that_waits_was_not_begun_when_the_card_stopped() {
    use crate::render::{clock, trail};
    let Some(b) = Bench::new() else { return };
    trail::start(&b.gpu.device);
    let list = |compute: bool| {
        let o = b.s.open(compute).unwrap();
        trail::kind(&o, clock::CLEARS);
        trail::ends(&o);
        // SAFETY: a fresh list of ours.
        unsafe { o.list.Close() }.unwrap();
        Order::Run(o)
    };
    let done = Arc::new(Word::default());
    b.s.go(0, vec![list(false), list(false)]);
    b.s.signal(0, &done, 1);
    b.until("two lists", || done.now() == 1);
    // SAFETY: a fence of our own that is said at the end.
    let gate: ID3D12Fence = unsafe { b.gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
    // SAFETY: as above.
    unsafe { b.s.queue(1).Wait(&gate, 1) }.unwrap();
    b.s.go(1, vec![list(true)]);
    b.s.signal(1, &done, 2);
    b.s.land();
    let says = trail::stopped();
    // SAFETY: as above.
    unsafe { gate.Signal(1) }.unwrap();
    b.until("the other", || done.now() == 2);
    assert!(says.starts_with("; none of our lists was under way, 1 were not begun"), "{says}");
    b.quiet();
}
