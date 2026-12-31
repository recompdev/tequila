use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::*;

fn ran(thread: u32, cycles: u64, system: u64, all: u64) -> Ran {
    Ran { thread, cycles, system, all }
}

#[test]
fn a_thread_that_works_all_the_time_has_a_whole_processor() {
    let before = [ran(1, 100, 0, 10), ran(2, 500, 5, 5), ran(3, 900, 0, 0)];
    // 3 ended, and its number went to a thread that ran 250 since.
    let now = [ran(1, 300, 0, 10), ran(2, 1500, 25, 85), ran(3, 250, 0, 0), ran(4, 100, 1, 1)];
    let share = |thread, busy, system| Share { thread, busy, system };
    assert_eq!(shares(&before, &now, 1000), [share(2, 100.0, 25.0), share(3, 25.0, 0.0), share(1, 20.0, 0.0), share(4, 10.0, 100.0)]);
    let still = shares(&before, &now, 0);
    assert!(still.len() == 4 && still.iter().all(|s| s.busy == 0.0));
}

#[test]
fn the_line_names_the_busiest_and_counts_the_rest() {
    let share = |thread, busy| Share { thread, busy, system: 10.0 };
    assert_eq!(busiest(&[share(7, 98.4), share(8, 0.4)], |t| format!("t{t}")), "7 t7 98% (10% of it in Windows); 0 more over 10%");
    assert_eq!(busiest(&[share(8, 0.4)], |t| format!("t{t}")), "none over 1%; 0 more over 10%");
    let many: Vec<Share> = (0..NAMED as u32 + 4).map(|t| share(t, if t < NAMED as u32 + 2 { 50.0 } else { 5.0 })).collect();
    let text = busiest(&many, |t| format!("t{t}"));
    assert_eq!(text.matches("50%").count(), NAMED);
    assert!(text.ends_with("; 2 more over 10%"), "{text}");
}

#[test]
fn the_line_says_how_full_the_processor_is() {
    let at = Instant::now();
    let before = Reading { at, clock: 0, threads: vec![ran(1, 0, 0, 0)], process: 100, idle: 1000, total: 5000, faults: 10, read: 0 };
    let later = |ms| Reading { at: at + Duration::from_millis(ms), clock: 1000, threads: vec![ran(1, 900, 0, 9)], process: 4600, idle: 1200, total: 10_000, faults: 210, read: 50_000_000 };
    let said = line(&before, &later(1000), 50, |t| format!("t{t}")).unwrap();
    assert!(said.starts_with("threads over 50 frames (20.0 ms each)"), "{said}");
    assert!(said.contains("1 t1 90% (0% of it in Windows); 0 more over 10%"), "{said}");
    assert!(said.ends_with("this process 90%, the PC 96%; per frame 4 page faults, 1.00 MB read"), "{said}");
    assert_eq!(line(&before, &later(1000), 0, |_| String::new()), None, "nothing was shown");
    assert_eq!(line(&before, &later(100), 5, |_| String::new()), None, "too short to tell");
}

/// The real questions: a thread that spins has near all of a processor, one that sleeps near nothing, and roles and names come through.
#[test]
fn a_spinning_thread_is_told_from_a_sleeping_one() {
    let stop = Arc::new(AtomicBool::new(false));
    let (tell, told) = std::sync::mpsc::channel();
    let run = |name: &str, spins: bool| {
        let (stop, tell) = (stop.clone(), tell.clone());
        let work = move || {
            if spins {
                here(Role::Jobs);
                here(Role::Records);
            }
            // SAFETY: always there.
            tell.send((spins, unsafe { GetCurrentThreadId() })).unwrap();
            while !stop.load(Relaxed) {
                if spins { std::hint::spin_loop() } else { std::thread::sleep(Duration::from_millis(5)) }
            }
        };
        std::thread::Builder::new().name(name.to_owned()).spawn(work).unwrap()
    };
    let threads = [run("busy-test-spins", true), run("busy-test-sleeps", false)];
    let ids: HashMap<bool, u32> = [told.recv().unwrap(), told.recv().unwrap()].into();
    let before = read().unwrap();
    std::thread::sleep(Duration::from_millis(600));
    let began = Instant::now();
    let now = read().unwrap();
    println!("one reading of {} threads: {:?}", now.threads.len(), began.elapsed());
    let shares = shares(&before.threads, &now.threads, now.clock - before.clock);
    let busy = |spins: bool| shares.iter().find(|s| s.thread == ids[&spins]).map(|s| s.busy);
    let (spins, sleeps) = (busy(true), busy(false));
    let (called, began) = (name(ids[&true]), began_in(ids[&true]));
    stop.store(true, Relaxed);
    for thread in threads {
        thread.join().unwrap();
    }
    let (spins, sleeps) = (spins.unwrap(), sleeps.unwrap());
    // (Room for a PC that is busy with other tests.)
    assert!((20.0..=110.0).contains(&spins), "spins: {spins}");
    assert!(sleeps < 15.0 && sleeps < spins / 2.0, "sleeps: {sleeps}");
    assert_eq!(called, "\"busy-test-spins\" (engine: does jobs, records lists)");
    let program = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(began.as_deref(), Some(&*program), "the file, without its folder");
}

/// What a reading costs a process with as many threads as the game's has.
#[test]
#[ignore = "measurement: run in an optimized test build with --nocapture"]
fn what_a_reading_costs() {
    let stop = Arc::new(AtomicBool::new(false));
    let rest = |_| {
        let stop = stop.clone();
        std::thread::spawn(move || while !stop.load(Relaxed) { std::thread::park_timeout(Duration::from_millis(200)) })
    };
    let threads: Vec<_> = (0..250).map(rest).collect();
    let mut times: Vec<_> = (0..200).map(|_| { let began = Instant::now(); std::hint::black_box(read()); began.elapsed() }).collect();
    times.sort_unstable();
    let (a, b) = (read().unwrap(), { std::thread::sleep(Duration::from_millis(600)); read().unwrap() });
    let began = Instant::now();
    let said = line(&a, &b, 20, name).unwrap();
    println!("{} threads: a reading {:?} (median), {:?} at most; a line of {} bytes {:?}", b.threads.len(), times[100], times[199], said.len(), began.elapsed());
    stop.store(true, Relaxed);
    threads.into_iter().for_each(|t| t.join().unwrap());
}
