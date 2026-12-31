use super::super::joinwake::{MAIN_JOIN_RET, WAIT_END, WAIT_END_AFTER, WAIT_END_BYTES, WAIT_RESET_PROLOGUE, WAIT_THUNK};
use super::*;
use larp_loader::callhook::{self, Regs};
use std::mem::offset_of;
use std::sync::Arc;
use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};
use windows_sys::Win32::System::Threading::{CreateEventW, GetCurrentThread, SetEvent, SetThreadPriority, WaitForSingleObject};

/// Behind each call of the wait in the title. (Two more places jump to it; those go on where their callers do.)
const GO_ON: [u32; 15] = [
    0x1D_A22F, 0x47_0A49, 0x53_9A1A, 0x60_EC7D, 0x67_4B2D, 0x67_4B69, 0x67_B779, 0x67_B7A3, 0x6C_539A, 0x7B_5A9D, 0xA6_12AE, 0x1CD_6FAD, 0x21B_8BEC, 0x29E_0B25,
    0x3D9_7378,
];
const JUMPS: [usize; 2] = [0x1D_D940, 0x594_2B20];

#[test]
fn how_long_it_looks() {
    for (raw, us) in [(None, 30), (Some(" "), 30), (Some("0"), 0), (Some(" off "), 0), (Some("NO"), 0), (Some("on"), 30), (Some("12"), 12), (Some("999"), 200)] {
        assert_eq!(look_us(raw, USUAL_US), us, "{raw:?}");
    }
    for bad in ["-3", "30us", "1.5"] {
        assert_eq!([0, 30].map(|usual| look_us(Some(bad), usual)), [0, 30], "{bad}");
    }
    // Where it is off by itself, only the player turns it on.
    assert_eq!([None, Some(""), Some("30"), Some("on")].map(|raw| look_us(raw, 0)), [0, 0, 30, 30]);
    assert_eq!([4, 7, 8, 24].map(|processors| usual_us(false, processors)), [0, 0, 30, 30]);
    assert_eq!([4, 24].map(|processors| usual_us(true, processors)), [0, 0]);
}

#[test]
fn a_place_that_waits_long_is_only_tried_now_and_then() {
    let (site, long, short) = (Site::new(), AtomicU32::new(1), AtomicU32::new(0));
    let next = |count: &AtomicU32| site.look(count, Duration::ZERO);
    for _ in 0..3 {
        for _ in 0..MISSES {
            assert_eq!(next(&long), Look::Nothing);
        }
        for _ in 0..3 {
            for _ in 1..EVERY {
                assert_eq!(next(&long), Look::LeftOut);
            }
            assert_eq!(next(&long), Look::Nothing);
        }
        for _ in 1..EVERY {
            assert_eq!(next(&short), Look::LeftOut);
        }
        // One that is short, and all of them are looked at again.
        assert_eq!(next(&short), Look::Over);
    }
    // One in between is enough to go on.
    for i in 0..10 * MISSES {
        assert_ne!(next(if i % MISSES == 0 { &short } else { &long }), Look::LeftOut);
    }
}

#[test]
fn a_look_ends_with_the_jobs_or_with_its_time() {
    let most = Duration::from_micros(300);
    let begun = Instant::now();
    assert!(!nought_within(&AtomicU32::new(1), most));
    assert!(begun.elapsed() >= most);
    assert!(nought_within(&AtomicU32::new(0), Duration::ZERO));
    let count = Arc::new(AtomicU32::new(1));
    let worker = std::thread::spawn({
        let count = count.clone();
        move || count.store(0, Release)
    });
    assert!(nought_within(&count, Duration::from_secs(60)));
    worker.join().unwrap();
}

#[test]
fn every_place_of_the_titles_is_judged_by_itself() {
    static SITES: [Site; 32] = [const { Site::new() }; 32];
    let of = |from: u32| std::ptr::from_ref(site(&SITES, from)) as usize;
    let mut all = GO_ON.map(of);
    assert_eq!(GO_ON.map(of), all, "found again");
    all.sort_unstable();
    assert!(all.windows(2).all(|two| two[0] != two[1]));
    // More than there is room for share one, and take nobody's.
    (1..200).for_each(|i| assert_ne!(of(0x900_0000 + i), 0));
    let mut again = GO_ON.map(of);
    again.sort_unstable();
    assert_eq!(again, all);
}

#[test]
fn the_wait_is_the_one_the_other_hooks_know() {
    assert!(WAIT_CODE.starts_with(&WAIT_RESET_PROLOGUE));
    let end = [&WAIT_END_BYTES[..], &WAIT_END_AFTER].concat();
    assert_eq!(WAIT_CODE[WAIT_END - WAIT..][..end.len()], end);
    // lock xadd [rcx+48h], eax; ...; call WaitForSingleObject(rcx, forever)
    assert_eq!(WAIT_CODE[0x35..0x3A], [0xF0, 0x0F, 0xC1, 0x41, COUNT as u8]);
    let to = i32::from_le_bytes(WAIT_CODE[0x49..0x4D].try_into().unwrap());
    assert_eq!((WAIT_CODE[0x48], (WAIT + 0x4D).wrapping_add_signed(to as isize)), (0xE8, WAIT_THUNK));
    assert!(GO_ON.contains(&(MAIN_JOIN_RET as u32)));
}

#[test]
fn what_it_says() {
    let sites = [const { Site::new() }; 3];
    assert!(lines(&sites, 100, 30).is_empty());
    sites[0].from.store(0x100, Relaxed);
    sites[2].from.store(0x200, Relaxed);
    for _ in 0..50 {
        sites[0].note(Look::Over, Duration::from_micros(8));
        sites[2].note(Look::LeftOut, Duration::from_micros(900));
        sites[2].note(Look::Nothing, Duration::from_millis(9));
    }
    let lines = lines(&sites, 100, 30);
    assert_eq!(lines.len(), 4);
    assert!(lines[0].contains("100 frames, each with 1.5 waits of 4954 us together; with a look of 30 us 0.50 were over in it, 0.50 were not, 0.50 had none"), "{}", lines[0]);
    assert!(lines[1].contains(" 5 us 0.00, 10 us 0.50, ") && lines[1].contains("1000 us 0.50, 3000 us 0.00, longer 0.50"), "{}", lines[1]);
    assert!(lines[2].contains("before +0x200 1.00 a frame of 4950 us, 0.0 % within 30 us; 0 over in the look, 50 not, 50 without"), "{}", lines[2]);
    assert!(lines[3].contains("before +0x100 0.50 a frame of 8 us, 100.0 % within 30 us; 50 over"), "{}", lines[3]);
}

/// As much of the title's graph as its wait has to do with.
#[repr(C, align(64))]
struct Graph {
    class: *const [usize; 9],
    _8: [u8; 0x40],
    count: AtomicU32,
    _4c: u32,
    event: usize,
    _58: [u8; 0x560],
}
const _: () = assert!(offset_of!(Graph, count) == COUNT && offset_of!(Graph, event) == 0x50);

static CLASS: [AtomicU64; 9] = [const { AtomicU64::new(0) }; 9];
static ENDED: AtomicU32 = AtomicU32::new(0);
static SLEPT: AtomicU32 = AtomicU32::new(0);
static LOST: AtomicBool = AtomicBool::new(false);

/// What the title does when a graph is done; its wait jumps there last.
unsafe extern "system" fn ended(_: *const Graph) {
    ENDED.fetch_add(1, Relaxed);
}

/// In place of `WaitForSingleObject`. (A wake that is lost must not keep the test.)
unsafe extern "system" fn sleep(event: usize, _forever: u32) -> u32 {
    SLEPT.fetch_add(1, Relaxed);
    // SAFETY: the graph's event.
    let answer = unsafe { WaitForSingleObject(event as _, 10_000) };
    LOST.fetch_or(answer != WAIT_OBJECT_0, Relaxed);
    answer
}

/// As the hooks of `joinwake.rs` do.
unsafe extern "C" fn hooked_before(regs: *mut Regs) {
    // SAFETY: the hook's registers, and the graph the wait was called with.
    unsafe { before((*regs).rcx, 0x67_B779 + BASE.load(Relaxed)) };
}

unsafe extern "C" fn hooked_after(regs: *mut Regs) {
    // SAFETY: the hook's registers.
    after(unsafe { (*regs).rcx });
}

impl Graph {
    fn new() -> Graph {
        CLASS[8].store(ended as *const () as u64, Relaxed);
        // SAFETY: an event of our own that lets one wait through for each signal, as the title's.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) } as usize;
        assert_ne!(event, 0);
        Graph { class: CLASS.as_ptr().cast(), _8: [0; 0x40], count: AtomicU32::new(0), _4c: 0, event, _58: [0; 0x560] }
    }

    /// The end of a job, as at +0x500A232.
    fn done(&self) {
        if self.count.fetch_sub(1, SeqCst) == 0x8000_0001 {
            // SAFETY: the graph's event.
            unsafe { SetEvent(self.event as _) };
        }
    }

    fn signalled(&self) -> bool {
        // SAFETY: as above.
        unsafe { WaitForSingleObject(self.event as _, 0) != WAIT_TIMEOUT }
    }
}

impl Drop for Graph {
    fn drop(&mut self) {
        // SAFETY: made in `new`.
        unsafe { CloseHandle(self.event as _) };
    }
}

// SAFETY: only the count and the event are used by others.
unsafe impl Sync for Graph {}

/// The title's wait, byte by byte, at its distance from the function it sleeps in, with our hooks.
struct Title(usize);

impl Title {
    fn new() -> Title {
        const PAGE: usize = 0x1000;
        // SAFETY: memory of the test's own; code is written before it runs.
        unsafe {
            let base = VirtualAlloc(std::ptr::null(), WAIT + PAGE, MEM_RESERVE, PAGE_EXECUTE_READWRITE) as usize;
            assert_ne!(base, 0);
            let mut thunk = vec![0x48, 0xB8]; // mov rax, sleep; jmp rax
            thunk.extend((sleep as *const () as usize).to_le_bytes());
            thunk.extend([0xFF, 0xE0]);
            for (at, code) in [(WAIT, &WAIT_CODE[..]), (WAIT_THUNK, &thunk)] {
                assert!(!VirtualAlloc((base + at / PAGE * PAGE) as _, PAGE, MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
                std::ptr::copy_nonoverlapping(code.as_ptr(), (base + at) as *mut u8, code.len());
            }
            callhook::hook_entry(base + WAIT_END, &WAIT_END_BYTES, hooked_after).unwrap();
            callhook::hook_entry(base + WAIT, &WAIT_RESET_PROLOGUE, hooked_before).unwrap();
            Title(base)
        }
    }

    fn wait(&self, graph: &Graph) {
        // SAFETY: the function laid out in `new`; the graph has what it reads and writes.
        unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(*const Graph)>(self.0 + WAIT)(graph) };
    }
}

impl Drop for Title {
    fn drop(&mut self) {
        LOOK_US.store(0, Relaxed);
        MEASURED.store(false, Relaxed);
        // SAFETY: reserved in `new`, and nobody runs there.
        unsafe { VirtualFree(self.0 as _, 0, MEM_RELEASE) };
    }
}

fn busy(time: Duration) {
    let begun = Instant::now();
    while begun.elapsed() < time {
        std::hint::spin_loop();
    }
}

/// Jobs that end before, within, right at the end of and long after a look, on two threads.
#[test]
fn nobody_is_lost_between_the_look_and_the_titles_sleep() {
    const ROUNDS: u32 = 4_000;
    let (title, graph, round, stop) = (Title::new(), Graph::new(), AtomicU32::new(0), AtomicBool::new(false));
    ENDED.store(0, Relaxed);
    SLEPT.store(0, Relaxed);
    LOOK_US.store(30, Relaxed);
    MEASURED.store(true, Relaxed);
    let mut rounds = 0;
    std::thread::scope(|scope| {
        for me in 0..2u64 {
            let (graph, round, stop) = (&graph, &round, &stop);
            scope.spawn(move || {
                let mut random = 0x9E37_79B9_7F4A_7C15 ^ me;
                let mut now = 1;
                while !stop.load(Relaxed) {
                    if round.load(Acquire) < now {
                        std::hint::spin_loop();
                        continue;
                    }
                    now += 1;
                    random = random.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
                    busy(Duration::from_nanos((random >> 33) % 45_000));
                    graph.done();
                }
            });
        }
        // (On a PC so busy that the two hardly get a processor, no job is short for a while: go on until one was.)
        let begun = Instant::now();
        while rounds < ROUNDS || (SLEPT.load(Relaxed) == rounds && begun.elapsed() < Duration::from_secs(60)) {
            rounds += 1;
            graph.count.store(2, SeqCst);
            round.store(rounds, Release);
            title.wait(&graph);
            // (What fails here must let the others end first.)
            let fine = graph.count.load(SeqCst) == 0 && ENDED.load(Relaxed) == rounds && !graph.signalled();
            LOST.fetch_or(!fine, Relaxed);
        }
        stop.store(true, Relaxed);
    });
    assert!(!LOST.load(Relaxed));
    // Both ways out were taken.
    let slept = SLEPT.load(Relaxed);
    assert!((1..rounds).contains(&slept), "{slept} of {rounds} slept");
}

/// `TEQUILA_TEST_PROGRAM=<the game's exe>`: the wait there, who calls it, and the title's own code on both sides of it, run with all that
/// [`joinwake`](super::super::joinwake) puts in.
#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn the_wait_is_the_programs() {
    /// Ends a graph's last job: with no nodes (+0Ch, +3Ch) it only counts and signals.
    const DONE: usize = 0x500_A0F0;
    /// The two functions of Windows' that both sides end in.
    const WAIT_FOR: usize = 0x679_3B20;
    const SIGNAL: usize = 0x679_3B18;
    const ROUNDS: u32 = 20_000;

    let laid = super::super::program_tests::lay_out();
    let base = laid.base;
    // SAFETY: laid out as large as this.
    let text = unsafe { std::slice::from_raw_parts((base + 0x1000) as *const u8, 0x5F0_0000) };
    let mut callers = (Vec::new(), Vec::new());
    for (i, five) in text.windows(5).enumerate().filter(|(_, five)| matches!(five[0], 0xE8 | 0xE9)) {
        let (at, to) = (i + 0x1000, i32::from_le_bytes(five[1..].try_into().unwrap()));
        if (at + 5).wrapping_add_signed(to as isize) == WAIT {
            if five[0] == 0xE8 { callers.0.push(at as u32 + 5) } else { callers.1.push(at) }
        }
    }
    assert_eq!((&callers.0[..], &callers.1[..]), (&GO_ON[..], &JUMPS[..]));
    assert!(super::super::image::matches(base, WAIT, &WAIT_CODE));

    // SAFETY: the program is laid out for good and nothing of it runs but the three functions below, which need no more than is here.
    unsafe {
        super::super::joinwake::install(crate::title::BUILD, base);
        let usual = usual_us(false, super::super::placement::frame_threads());
        assert_eq!(LOOK_US.load(Relaxed), look_us(std::env::var("LARP_UPDATE_SPIN_US").ok().as_deref(), usual));
        ((base + WAIT_FOR) as *mut usize).write(sleep as *const () as usize);
        ((base + SIGNAL) as *mut usize).write(SetEvent as *const () as usize);
    }
    let (graph, round, looks) = (Graph::new(), AtomicU32::new(0), LOOK_US.load(Relaxed) >= USUAL_US);
    ENDED.store(0, Relaxed);
    SLEPT.store(0, Relaxed);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            // SAFETY: the title's function, with a graph that has no nodes.
            let done = unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(*const Graph)>(base + DONE) };
            for now in 1..=ROUNDS {
                while round.load(Acquire) < now {
                    std::hint::spin_loop();
                }
                busy(Duration::from_micros(u64::from(now * 7 % 45)));
                // SAFETY: as above.
                unsafe { done(&graph) };
            }
        });
        // The world's wait: by it the hook knows the update thread. Its graph is what +0x9265398 names, and the second wait there is not taken.
        // SAFETY: the title's function at a call of the wait.
        let wait = unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(*const Graph)>(base + 0x67_B770) };
        // SAFETY: the pointer the function reads behind its wait.
        unsafe { ((base + 0x926_5398) as *mut *const Graph).write(&graph) };
        for now in 1..=ROUNDS {
            graph.count.store(1, SeqCst);
            round.store(now, Release);
            // SAFETY: as above.
            unsafe { wait(&graph) };
            LOST.fetch_or(graph.count.load(SeqCst) != 0 || ENDED.load(Relaxed) != now || graph.signalled(), Relaxed);
        }
    });
    LOOK_US.store(0, Relaxed);
    assert!(!LOST.load(Relaxed));
    // Two of three jobs are shorter than the look.
    let slept = SLEPT.load(Relaxed);
    println!("{slept} of {ROUNDS} waits slept");
    assert!(slept != 0 && (!looks || slept < ROUNDS / 10 * 9));
}

/// `cargo test ... -- --ignored --nocapture what_a_look_is_worth`, with `TEQUILA_TEST_LOAD=<threads>` that keep the processors busy meanwhile
/// (default: one for each).
///
/// First one worker with one job, awake, as in the middle of a graph: how long after its end the update thread goes on. Then graphs of many jobs on 13
/// workers that sleep in between, on a PC that is busy: how long a graph takes from its start, where a look can only be in the way.
#[test]
#[ignore = "a measurement"]
fn what_a_look_is_worth() {
    let title = Title::new();
    // SAFETY: the test's own thread, as important as the title's main thread here.
    unsafe { SetThreadPriority(GetCurrentThread(), 1) };
    let show = |what: &str, of: [&mut Vec<u64>; 2]| {
        let of = of.map(|all| {
            all.sort_unstable();
            let us = |n: u64| n as f64 / 1000.0;
            [all.len() / 10, all.len() / 2, all.len() * 9 / 10].map(|at| us(all[at])).map(|us| format!("{us:9.2}")).concat()
        });
        println!("{what} | sleeps at once {} | looks first {}", of[0], of[1]);
    };
    // (By turns, so that whatever else runs on the PC meets both.)
    let turns = |rounds: usize| (0..rounds).map(|i| i / 8 % 2);

    println!("one job, us from its end until the update thread goes on: a tenth, half, nine tenths of the waits within");
    let (graph, start, clock) = (Graph::new(), AtomicU64::new(0), Instant::now());
    let (end, stop) = (AtomicU64::new(0), AtomicBool::new(false));
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !stop.load(Acquire) {
                let us = start.swap(0, AcqRel);
                if us != 0 {
                    busy(Duration::from_micros(us));
                    end.store(clock.elapsed().as_nanos() as u64, Release);
                    graph.done();
                }
                std::hint::spin_loop();
            }
        });
        for us in [2, 5, 10, 20, 28, 40, 100, 400] {
            let mut late = [Vec::new(), Vec::new()];
            for look in turns(3_000) {
                LOOK_US.store([0, 30][look], Relaxed);
                graph.count.store(1, SeqCst);
                start.store(us, Release);
                title.wait(&graph);
                late[look].push((clock.elapsed().as_nanos() as u64).saturating_sub(end.load(Acquire)));
                busy(Duration::from_micros(15));
            }
            let [a, b] = &mut late;
            show(&format!("{us:5} us"), [a, b]);
        }
        stop.store(true, Release);
    });

    let load = std::env::var("TEQUILA_TEST_LOAD").ok().and_then(|n| n.parse().ok()).unwrap_or(std::thread::available_parallelism().unwrap().get());
    println!("graphs on 13 workers beside {load} busy threads, us from start to end: a tenth, half, nine tenths of the graphs within");
    let (left, next, stop) = (AtomicU32::new(0), AtomicU32::new(0), AtomicBool::new(false));
    let job = AtomicU64::new(0);
    std::thread::scope(|scope| {
        for _ in 0..load {
            scope.spawn(|| {
                while !stop.load(Relaxed) {
                    busy(Duration::from_micros(50));
                }
            });
        }
        let workers: Vec<_> = (0..13)
            .map(|_| {
                scope.spawn(|| {
                    while !stop.load(Acquire) {
                        // Takes a job, if there is one.
                        if next.fetch_update(AcqRel, Acquire, |n| n.checked_sub(1)).is_err() {
                            std::thread::park();
                            continue;
                        }
                        busy(Duration::from_nanos(job.load(Relaxed)));
                        if left.fetch_sub(1, AcqRel) == 1 {
                            graph.done();
                        }
                    }
                })
            })
            .collect();
        for (jobs, us) in [(1, 3), (13, 3), (40, 5), (100, 10), (400, 20)] {
            let mut took = [Vec::new(), Vec::new()];
            for look in turns(1_200) {
                LOOK_US.store([0, 30][look], Relaxed);
                job.store(us * 1000, Relaxed);
                graph.count.store(1, SeqCst);
                left.store(jobs, Relaxed);
                let begun = Instant::now();
                next.store(jobs, Release);
                workers.iter().take(jobs as usize).for_each(|worker| worker.thread().unpark());
                title.wait(&graph);
                took[look].push(begun.elapsed().as_nanos() as u64);
                busy(Duration::from_micros(60));
            }
            let [a, b] = &mut took;
            show(&format!("{jobs:4} jobs of {us:2} us"), [a, b]);
        }
        stop.store(true, Release);
        workers.iter().for_each(|worker| worker.thread().unpark());
    });
    assert!(!LOST.load(Relaxed));
}
