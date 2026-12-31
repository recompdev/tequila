use std::hint::black_box;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};

use windows_sys::Win32::System::Diagnostics::Debug::RtlLookupFunctionEntry;
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
use windows_sys::Win32::System::Performance::QueryPerformanceCounter;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

use super::*;

// ---- Asking ------------------------------------------------------------------------------------------------------------------------------

#[test]
fn nothing_is_done_unless_it_is_asked_for() {
    for file in [None, Some(""), Some("0"), Some("off"), Some("OFF")] {
        assert_eq!(asked(file.map(OsStr::new), None), (None, None), "{file:?}");
    }
    let (none, wrong) = asked(None, Some("500"));
    assert!(none.is_none() && wrong.unwrap().contains(FILE), "the other variable alone is told of");
    assert!(std::env::var_os(FILE).is_none(), "this test is of a game that is not looked at");
    // SAFETY: with the variable unset it returns before it touches the program: there is none at 0.
    unsafe { start(0, 0) };
}

#[test]
fn the_pause_between_looks_stays_in_its_bounds() {
    let every = |said: Option<&str>| {
        let (asked, wrong) = asked(Some(OsStr::new("a.txt")), said);
        let asked = asked.expect("a file is named");
        assert_eq!(asked.file, Path::new("a.txt"));
        (asked.every.as_micros() as u64, wrong.is_some())
    };
    assert_eq!(every(None), (EVERY_US, false));
    assert_eq!(every(Some(" ")), (EVERY_US, false));
    assert_eq!(every(Some(" 500 ")), (500, false));
    assert_eq!(every(Some("0")), (EVERY_FROM, true));
    assert_eq!(every(Some("9999999")), (EVERY_TO, true));
    assert_eq!(every(Some("-5")), (EVERY_US, true));
    assert_eq!(every(Some("often")), (EVERY_US, true));

    let mut sampler = Sampler::new(places(), PathBuf::new(), Duration::from_micros(1000));
    let pauses: Vec<_> = (0..4000).map(|_| sampler.pause().as_micros() as u64).collect();
    assert!(pauses.iter().all(|us| (750..=1250).contains(us)));
    let mean = pauses.iter().sum::<u64>() / pauses.len() as u64;
    assert!((980..=1020).contains(&mean), "{mean}");
}

// ---- Addresses ---------------------------------------------------------------------------------------------------------------------------

/// The unwind data's idea of a function.
fn range_of(function: usize) -> Range<u64> {
    let mut image = 0;
    // SAFETY: looks up a function of the test's own.
    unsafe {
        let entry = RtlLookupFunctionEntry(function as u64, &mut image, std::ptr::null_mut());
        assert!(!entry.is_null());
        image + u64::from((*entry).BeginAddress)..image + u64::from((*entry).EndAddress)
    }
}

#[test]
fn an_address_counts_for_the_function_it_is_in() {
    let mut names = Names::new(module_at(the_job as *const () as u64).unwrap().at);
    let job = range_of(the_job as *const () as usize);
    for pc in [job.start, job.start + 1, job.end - 1] {
        assert_eq!(names.met(pc), Met { function: job.start, waits: false });
    }
    // A call that is the last thing in a function returns behind it.
    assert_eq!(names.caller(job.end), job.start);
    let rva = job.start - names.title;
    assert_eq!(names.label(job.start), format!("{}+{rva:#x}", crate::title::PROGRAM));
    assert_eq!(names.rva(job.start + 5), rva + 5);
}

#[test]
fn a_wait_has_the_name_the_system_gives_it() {
    let mut names = Names::new(0..0);
    assert!(names.know_waits());
    let of = |module: *const u16, name: *const u8| {
        // SAFETY: modules that are always there, and names that end.
        unsafe { GetProcAddress(GetModuleHandleW(module), name) }.expect("it is exported") as usize as u64
    };
    let ntdll = windows_sys::w!("ntdll.dll");
    // (Where a thread that waits is: behind the `syscall`.)
    let waits = of(ntdll, c"NtWaitForSingleObject".as_ptr().cast());
    assert_eq!(names.met(waits + 0x14), Met { function: waits, waits: true });
    assert_eq!(names.label(waits), "ntdll.dll!NtWaitForSingleObject");
    let maps = of(ntdll, c"NtAllocateVirtualMemory".as_ptr().cast());
    assert_eq!(names.met(maps + 0x14), Met { function: maps, waits: false }, "a call of the kernel's, and no wait");
    let asks = of(windows_sys::w!("kernelbase.dll"), c"WaitForSingleObjectEx".as_ptr().cast());
    assert_eq!(names.met(asks + 0x20), Met { function: asks, waits: false });
    assert!(names.label(asks).to_ascii_lowercase().ends_with("kernelbase.dll!waitforsingleobjectex"), "{}", names.label(asks));
    assert_eq!(names.modules.len(), 3, "each module is asked for once");
}

#[test]
fn what_is_in_no_module_is_told_by_its_page() {
    let mut names = Names::new(0..0);
    let stub = Box::leak(vec![0u8; 0x3000].into_boxed_slice()).as_ptr() as u64 + 0x1000;
    let met = names.met(stub);
    assert_eq!(met, Met { function: stub & !0xFFF, waits: false });
    assert_eq!(names.label(met.function), format!("{:#x} (in no module)", met.function));
    assert_eq!(names.modules.len(), 1);
}

#[test]
fn a_function_without_unwind_data_begins_behind_the_padding() {
    #[repr(C, align(4096))]
    struct Code([u8; 4096]);
    let code = Box::leak(Box::new(Code([0x90; 4096])));
    code.0[0x1F8..0x200].fill(0xCC);
    code.0[0x2F0..0x2F4].fill(0xCC);
    let base = code as *const Code as u64;
    assert_eq!(leaf(base + 0x200, base), base + 0x200);
    assert_eq!(leaf(base + 0x2E7, base), base + 0x200, "an int3 that nothing begins behind says nothing");
    assert_eq!(leaf(base + 0x3FF, base), base + 0x200);
    assert_eq!(leaf(base + 0x1F0, base), base + 0x1F0, "there is no beginning: it stays what it is");
}

#[test]
fn the_titles_functions_have_their_names() {
    assert_eq!(about(0x81_2620).as_deref(), Some("the tick"));
    assert_eq!(about(0xB1_AE00).as_deref(), Some("system 2.11, CTheScripts"));
    assert_eq!(about(0x1D_A1F0).as_deref(), Some("system 1.7, Network"));
    assert_eq!(about(0x67_B730).as_deref(), Some("system 2.3, name 4a825a8b"));
    assert_eq!(about(0x1F6_73A0).as_deref(), Some("several systems"));
    assert_eq!(about(0x81_2621), None);
    for (rva, name) in NAMES {
        let system = SYSTEMS.iter().find(|system| system.0 == rva).unwrap();
        assert_eq!(joaat(name), system.1, "{name}");
    }
}

/// The title's hash of a name.
fn joaat(name: &str) -> u32 {
    let hash = name.to_ascii_lowercase().bytes().fold(0u32, |hash, byte| {
        let hash = hash.wrapping_add(byte.into());
        let hash = hash.wrapping_add(hash << 10);
        hash ^ hash >> 6
    });
    let hash = hash.wrapping_add(hash << 3);
    let hash = hash ^ hash >> 11;
    hash.wrapping_add(hash << 15)
}

#[test]
#[ignore = "requires TEQUILA_TEST_PROGRAM, the shipped title executable"]
fn the_places_are_the_programs() {
    let laid = super::super::program_tests::lay_out();
    let read = |rva: usize| {
        // SAFETY: inside the program as it is laid out.
        unsafe { ((laid.base + rva) as *const u32).read_unaligned() }
    };
    // SAFETY: the same.
    unsafe { title_code::compare(laid.base, &SITES.each_ref()) }.unwrap();
    // The stamps are what those two instructions write.
    for (site, stamp) in SITES[1..3].iter().zip(STAMPS) {
        assert_eq!(site.at + 7 + read(site.at + 3) as usize, stamp);
    }
    assert_eq!(JOB.start as usize, SITES[3].at + 2);
    let table = laid.info.sections.iter().find(|section| section.name == ".pdata").unwrap();
    let functions: Vec<_> = (0..table.virtual_size / 12).map(|n| (table.rva + n * 12) as usize).map(|at| u64::from(read(at))..u64::from(read(at + 4))).collect();
    for range in [TICK, HAND_OVER, WORKER] {
        assert!(functions.contains(&range), "{range:x?}");
    }
    // Where the title registers its systems: `lea rcx, function; mov edx, hash` for each.
    let mut found = Vec::new();
    for pass in [0x589_F120..0x589_F1EB, 0x589_F200..0x589_F3C5] {
        for at in pass {
            if read(at) & 0xFF_FFFF == 0x0D_8D48 && read(at + 7) & 0xFF == 0xBA {
                found.push(((at as u32 + 7).wrapping_add(read(at + 3)), read(at + 8)));
            }
        }
        assert!(found.len() == FIRST_PASS || found.len() == SYSTEMS.len(), "{}", found.len());
    }
    assert_eq!(found, SYSTEMS);
    for (rva, _) in SYSTEMS.iter().chain(&[]).map(|system| (system.0, ())).chain(KNOWN.iter().map(|known| (known.0, ()))) {
        // (A function begins at sixteen.)
        assert_eq!(rva % 16, 0, "{rva:#x}");
    }
}

// ---- Counting ----------------------------------------------------------------------------------------------------------------------------

const A: u64 = 0x1000;
const B: u64 = 0x2000;
const C: u64 = 0x3000;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// A function's own time in a tick, and that with what it calls.
fn time(profile: &Profile, key: u64) -> [f64; 2] {
    let all = profile.with_callees();
    let of = |rows: Vec<(u64, Times)>| rows.into_iter().find(|row| row.0 == key).map_or(0.0, |row| row.1[ALL]);
    [of(profile.by_function(|at| profile.nodes[at].own, false)), of(profile.by_function(|at| all[at], true))]
}

#[test]
fn looks_add_up_to_the_tick() {
    let mut profile = Profile::new();
    // What there is of the first tick is not all of it.
    profile.seen(Kind::Works, &[C], C, 1.0);
    profile.ends(50.0, 0.0);
    assert_eq!(profile.sums[ALL].ticks, 0);

    profile.seen(Kind::Works, &[A, B], B + 4, 1.0);
    profile.seen(Kind::Works, &[A, B], B + 4, 1.0);
    profile.seen(Kind::Works, &[A, B], B + 8, 1.0);
    // Two jobs share a look.
    profile.seen(Kind::Jobs, &[A, JOBS, B], B + 8, 0.5);
    profile.seen(Kind::Jobs, &[A, JOBS, C], C, 0.5);
    profile.ends(20.0, 2.0);
    let sum = profile.sums[ALL];
    assert_eq!(sum.ticks, 1);
    assert!(close(sum.ms, 20.0) && close(sum.handed, 2.0));
    assert_eq!(time(&profile, A), [0.0, 20.0]);
    assert_eq!(time(&profile, B), [17.5, 17.5]);
    assert_eq!(time(&profile, C), [2.5, 2.5]);
    assert_eq!(time(&profile, JOBS), [0.0, 5.0]);
    assert!(close(profile.kinds[Kind::Works as usize], 15.0) && close(profile.kinds[Kind::Jobs as usize], 5.0));
    assert_eq!(profile.hottest()[&B], (B + 4, 10.0));
    assert!(profile.tick.is_empty());
}

#[test]
fn a_function_that_calls_itself_counts_once() {
    let mut profile = Profile::new();
    profile.ends(1.0, 0.0);
    profile.seen(Kind::Works, &[A, B, A, B], B, 1.0);
    profile.ends(8.0, 0.0);
    assert_eq!(time(&profile, A), [0.0, 8.0]);
    assert_eq!(time(&profile, B), [8.0, 8.0]);
}

#[test]
fn ticks_that_are_none_are_left_out() {
    let mut profile = Profile::new();
    profile.ends(1.0, 0.0);
    for ms in [0.0, BROKEN + 1.0] {
        profile.seen(Kind::Works, &[A], A, 1.0);
        profile.ends(ms, 0.0);
    }
    assert_eq!((profile.sums[ALL].ticks, profile.left_out), (0, 2));
    // A loading screen's hand-overs are none of the game's in play, and are not worth a word.
    profile.seen(Kind::Outside, &[OUTSIDE, A], A, 1.0);
    profile.ends(20.0, 0.0);
    assert_eq!((profile.sums[ALL].ticks, profile.left_out), (0, 2));
    // Nor is one whose looks were interrupted.
    profile.seen(Kind::Works, &[A], A, 1.0);
    profile.interrupted();
    profile.seen(Kind::Works, &[A], A, 1.0);
    profile.ends(20.0, 0.0);
    assert_eq!((profile.sums[ALL].ticks, profile.left_out), (0, 2));
    profile.seen(Kind::Works, &[A], A, 1.0);
    profile.ends(20.0, 0.0);
    assert_eq!(profile.sums[ALL].ticks, 1);
}

/// As in the flights of the benchmark: two ticks of three take 6 ms longer, and all of it is one function's.
#[test]
fn what_makes_a_tick_slow_is_at_the_top() {
    let mut profile = Profile::new();
    profile.ends(1.0, 0.0);
    for tick in 0..1200 {
        let slow = tick % 3 != 0;
        (0..16).for_each(|_| profile.seen(Kind::Works, &[A, B], B, 1.0));
        (0..if slow { 6 } else { 0 }).for_each(|_| profile.seen(Kind::Works, &[A, C], C, 1.0));
        profile.ends(if slow { 22.0 } else { 16.0 }, 0.0);
    }
    let [_, slow, fast] = profile.sums;
    assert!(slow.ticks > 200 && close(slow.ms / slow.ticks as f64, 22.0), "{}", slow.ticks);
    assert!(fast.ticks > 200 && close(fast.ms / fast.ticks as f64, 16.0), "{}", fast.ticks);
    let text = profile.report("a test", |key| format!("f{key:x}"), |pc| pc);
    let table = text.split("the most more in a slow tick").nth(1).unwrap().split("Who calls whom").next().unwrap();
    let rows: Vec<&str> = table.lines().skip(2).filter(|line| !line.is_empty()).collect();
    // (The one that calls it has as much more. What takes the same in both is not there.)
    assert_eq!(rows.len(), 2, "{table}");
    assert!(rows.iter().all(|row| row.contains("+6.000")) && rows[1].ends_with(" f3000"), "{table}");
}

#[test]
fn the_report_has_its_thirty_and_the_tree() {
    let mut profile = Profile::new();
    let report = |profile: &Profile| profile.report("a test", |key| format!("<{key}>"), |pc| pc);
    assert!(report(&profile).contains("Nothing yet"));
    profile.ends(1.0, 0.0);
    for n in 0..50u64 {
        (0..=n).for_each(|_| profile.seen(Kind::Works, &[A, 100 + n], 100 + n, 1.0));
    }
    profile.ends(12.75, 0.75);
    let text = report(&profile);
    assert!(text.contains("All: 1 ticks of 12.75 ms, 0.75 for the render thread and 12.00 without."), "{text}");
    let own = text.split("time of their own").nth(1).unwrap().split("\n\n").next().unwrap();
    let rows: Vec<&str> = own.lines().skip(2).collect();
    assert_eq!(rows.len(), ROWS, "{own}");
    assert_eq!(rows[0].split_whitespace().collect::<Vec<_>>().join(" "), "0.500 3.9 +0.000 100 % at +0x95 <149>");
    let tree: Vec<&str> = text.split("Who calls whom").nth(1).unwrap().lines().skip(2).collect();
    assert!(tree[0].ends_with(" <4096>") && tree[1].ends_with("   <149>"), "{text}");
    // From one per cent on: 13 looks of the 1275.
    assert_eq!(tree.len(), 1 + 38, "{text}");
}

#[test]
fn a_tree_that_is_full_still_counts_all_the_time() {
    let mut profile = Profile::new();
    profile.ends(1.0, 0.0);
    profile.seen(Kind::Works, &[A], A, 1.0);
    profile.nodes.resize_with(MOST, || Node { key: 9, parent: 0, own: [0.0; 3] });
    profile.seen(Kind::Works, &[A, B, C], C, 1.0);
    profile.ends(10.0, 0.0);
    assert_eq!(profile.nodes.len(), MOST);
    assert_eq!(time(&profile, A), [10.0, 10.0]);
}

// ---- Threads -----------------------------------------------------------------------------------------------------------------------------

static STAMPED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// One tick at a time: a thread in it is known by its stack.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn stamp(at: usize) {
    let mut now = 0;
    // SAFETY: writes our own number.
    unsafe { QueryPerformanceCounter(&mut now) };
    STAMPED[at].store(now as u64, Relaxed);
}

#[inline(never)]
fn works(ms: u64) -> u64 {
    let (began, mut n) = (Instant::now(), 0u64);
    while began.elapsed() < Duration::from_millis(ms) {
        n = black_box(n + 1);
    }
    n
}

#[inline(never)]
fn its_own_work() -> u64 {
    black_box(works(2)) + 1
}

#[inline(never)]
fn the_hand_over() {
    stamp(0);
    std::thread::sleep(Duration::from_millis(2));
    stamp(1);
    black_box(());
}

#[inline(never)]
fn the_tick(asks: &Sender<()>, done: &Receiver<()>) -> u64 {
    let n = its_own_work();
    asks.send(()).unwrap();
    done.recv().unwrap();
    the_hand_over();
    black_box(n)
}

#[inline(never)]
fn the_job() -> u64 {
    black_box(works(6)) + 1
}

#[inline(never)]
fn calls_a_job() -> u64 {
    black_box(the_job()) + 1
}

#[inline(never)]
fn the_worker(asked: &Receiver<()>, done: &Sender<()>) {
    while asked.recv().is_ok() {
        black_box(calls_a_job());
        if done.send(()).is_err() {
            break;
        }
    }
    black_box(());
}

fn places() -> Places {
    let title = module_at(the_tick as *const () as u64).unwrap().at;
    Places {
        title,
        tick: range_of(the_tick as *const () as usize),
        hand_over: range_of(the_hand_over as *const () as usize),
        worker: range_of(the_worker as *const () as usize),
        job: range_of(calls_a_job as *const () as usize),
        stamps: [&raw const STAMPED[0] as usize, &raw const STAMPED[1] as usize],
    }
}

/// Ticks until `stop`, then both threads end.
fn a_game(stop: Receiver<()>) -> [std::thread::JoinHandle<()>; 2] {
    let ((asks, asked), (says, done)) = (channel(), channel());
    let worker = std::thread::spawn(move || the_worker(&asked, &says));
    let update = std::thread::spawn(move || {
        while stop.try_recv() == Err(std::sync::mpsc::TryRecvError::Empty) {
            black_box(the_tick(&asks, &done));
        }
    });
    [update, worker]
}

fn found() -> Found {
    (0..500).find_map(|_| Found::now(&places()).filter(|found| !found.workers.is_empty())).expect("both threads are there")
}

fn a_file(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("tequila-update-profile-{name}-{}.txt", std::process::id()))
}

#[test]
fn a_wait_goes_to_the_job_that_is_waited_for() {
    let _alone = alone();
    let (stop, stopped) = channel();
    let threads = a_game(stopped);
    let file = a_file("job");
    let mut sampler = Sampler::new(places(), file.clone(), Duration::from_millis(1));
    let until = Instant::now() + Duration::from_secs(3);
    sampler.follow(found(), || Instant::now() < until);
    stop.send(()).unwrap();
    threads.into_iter().for_each(|thread| thread.join().unwrap());

    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    let profile = &sampler.profile;
    let ticks = profile.sums[ALL].ticks as f64;
    assert!(ticks > 50.0, "{text}");
    // Of a tick 2 ms are its own, 6 the job's and 2 the hand-over's, and a little more where the PC is busy.
    let of = |kind: Kind| profile.kinds[kind as usize] / ticks;
    assert!(of(Kind::Works) > 1.0 && of(Kind::Jobs) > 3.0 && of(Kind::Jobs) > of(Kind::Works), "{text}");
    assert!(of(Kind::HandOver) > 1.0 && profile.sums[ALL].handed / ticks > 1.9, "{text}");
    let all: f64 = profile.kinds.iter().sum();
    assert!((all - profile.sums[ALL].ms).abs() < 1e-6 * all, "nothing is lost");
    // The job is there with its time below the wait of the tick, and not as a wait.
    let start = |function: usize| range_of(function).start;
    let (tick, job, own) = (start(the_tick as *const () as usize), start(the_job as *const () as usize), start(its_own_work as *const () as usize));
    assert!(time(profile, job)[1] > 3.0 && time(profile, own)[1] > 1.0, "{text}");
    let at = profile.nodes.iter().position(|node| node.key == job).unwrap();
    let callers: Vec<u64> = profile.callers(at).map(|at| profile.nodes[at].key).collect();
    assert!(callers.contains(&JOBS) && callers.last() == Some(&tick), "{callers:x?}");
    let names = &sampler.names;
    assert!([tick, job, own].iter().all(|&key| text.contains(&names.label(key))), "{text}");
    println!("{text}");
}

#[test]
fn it_ends_with_the_thread_it_follows() {
    let _alone = alone();
    let (stop, stopped) = channel();
    let threads = a_game(stopped);
    let found = found();
    stop.send(()).unwrap();
    threads.into_iter().for_each(|thread| thread.join().unwrap());
    let file = a_file("end");
    // (The thread is gone, and its handle is still good to be asked.)
    Sampler::new(places(), file.clone(), Duration::from_millis(1)).follow(found, || true);
    assert!(std::fs::read_to_string(&file).unwrap().contains("Nothing yet"));
    std::fs::remove_file(&file).unwrap();
    assert!(Found::now(&places()).is_none(), "nobody is in a tick any more");
}

#[test]
fn no_thread_stays_open_or_stopped() {
    let _alone = alone();
    let handles = || {
        let mut count = 0;
        // SAFETY: a question about this process, into our own number.
        assert_ne!(unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) }, 0);
        count
    };
    let (stop, stopped) = channel();
    let threads = a_game(stopped);
    found();
    let before = handles();
    const TIMES: usize = 60;
    (0..TIMES).for_each(|_| drop(found()));
    // Every time at least four threads were opened. (Other tests may have some of their own meanwhile.)
    let after = handles();
    assert!(after < before + 2 * TIMES as u32, "{before} handles, then {after}");
    // They run on: ticks go by.
    let last = STAMPED[1].load(Relaxed);
    let until = Instant::now() + Duration::from_secs(10);
    while STAMPED[1].load(Relaxed) == last {
        assert!(Instant::now() < until, "a thread was left stopped");
        std::thread::sleep(Duration::from_millis(1));
    }
    stop.send(()).unwrap();
    threads.into_iter().for_each(|thread| thread.join().unwrap());
}

#[test]
fn a_file_that_cannot_be_written_is_no_reason_to_begin() {
    let asked = Asked { file: a_file("none").join("there/is/no/such/folder.txt"), every: Duration::from_millis(1) };
    assert!(begin(places(), asked).unwrap_err().contains("folder.txt"));
    // The one that is there is replaced as a whole.
    let file = a_file("whole");
    replace(&file, "one").unwrap();
    replace(&file, "two").unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
    std::fs::remove_file(&file).unwrap();
}
