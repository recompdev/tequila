//! A program of ours with the job's calls where the engine has them, one for each way to cut it. Its steps only say that they were there.
//! From Xiaohu v4.3.0 (`engine/light_halves_tests.rs`, GPL-3.0-or-later).
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::OnceLock;

use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};

use super::*;

/// What the engine queues a job with.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Record {
    view: usize,
    job: usize,
    phase: usize,
    number: u32,
    kind: u32,
}

/// Steps the job does in any case: a mark in front of the cuts, the view it is given and takes up again, a table of the thread's own, and one behind them.
const MARK: (usize, usize) = (0x15B_4B21, 0x36_9A50);
const TABLE: (usize, usize) = (0x15B_4CE2, 0x52D_22E0);
const VIEWED_AGAIN: (usize, usize) = (0x15B_6207, 0x329_8510);
const LAST: (usize, usize) = (0x15B_6591, 0x24E_76A0);
/// The steps that look at what they are given.
const WITH_WORDS: (usize, usize) = (0x15B_4C21, 0x262_26F0);
const WITH_NUMBERS: (usize, usize) = (0x15B_4C84, 0x262_4330);

thread_local! {
    static LOG: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    static QUEUE: RefCell<Vec<Record>> = const { RefCell::new(Vec::new()) };
    /// The views the job had, as it was given one and as it took it up again.
    static SEEN: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

extern "system" fn log(step: usize) {
    LOG.with_borrow_mut(|l| l.push(step));
}

extern "system" fn words(a: usize, b: usize, c: usize, d: usize) {
    log(if [a, b, c, d] == [11, 12, 13, 14] { WITH_WORDS.1 } else { 0 });
}

extern "system" fn numbers(a: f64, b: f64, c: f64, d: f64) {
    log(if [a, b, c, d] == [1.5, 2.5, 3.5, 4.5] { WITH_NUMBERS.1 } else { 0 });
}

extern "system" fn current(view: usize) -> usize {
    SEEN.with_borrow_mut(|s| s.push(view));
    log(VIEW.1);
    0
}

extern "system" fn viewed_again(_: usize, view: usize) {
    SEEN.with_borrow_mut(|s| s.push(view));
    log(VIEWED_AGAIN.1);
}

extern "system" fn queue(phase: usize, kind: u32, job: usize, number: u32, viewless: u8) {
    assert_eq!((kind, viewless), (1, 0));
    QUEUE.with_borrow_mut(|q| q.push(Record { view: 0, job, phase, number, kind }));
}

/// Room for a program, and what writes into it.
fn room() -> (usize, impl Fn(usize, &[u8])) {
    // SAFETY: room of our own.
    let base = unsafe { VirtualAlloc(std::ptr::null(), 0x900_0000, MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
    assert_ne!(base, 0);
    let write = move |rva: usize, bytes: &[u8]| {
        // SAFETY: as above; every piece of it is there before something is written into it.
        unsafe {
            assert!(!VirtualAlloc((base + rva) as *const _, bytes.len(), MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
            ((base + rva) as *mut u8).copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        }
    };
    (base, write)
}

/// The job's calls that matter here, in its order.
fn calls() -> Vec<(usize, usize)> {
    let all: BTreeSet<_> = PLANS.iter().flat_map(|plan| plan.steps).copied().chain([MARK, VIEW, TABLE, VIEWED_AGAIN, LAST]).collect();
    all.into_iter().collect()
}

/// The job's calls as the engine has them, its end, and the code beside them that is looked at.
fn write_calls(write: &impl Fn(usize, &[u8])) {
    write(JOB.0, &leads(0xE9, JOB));
    write(JOB.1, &[0x90; ENDS.0 - JOB.1]);
    for call in calls().into_iter().chain([ENDS, QUEUES]) {
        write(call.0, &leads(0xE8, call));
    }
    PLANS.iter().flat_map(|plan| plan.code).copied().flatten().for_each(|(at, bytes)| write(*at, bytes));
}

fn make<const N: usize>() -> usize {
    let base = unchanged();
    // SAFETY: a program with these calls, of which nothing runs yet.
    unsafe { put::<N>(base) }.unwrap();
    base
}

/// The program as the engine has it.
fn unchanged() -> usize {
    let (base, write) = room();
    write_calls(&write);
    // mov rax, there; jmp rax
    let goes_to = |rva: usize, to: usize| write(rva, &[&[0x48, 0xB8][..], &to.to_le_bytes(), &[0xFF, 0xE0]].concat());
    // mov ecx, itself; then log
    let says = |rva: usize, at: usize| {
        write(at, &[&[0xB9][..], &(rva as u32).to_le_bytes()].concat());
        goes_to(at + 5, log as *const () as usize);
    };
    // (One step is code that is looked at, and stays as it is: a jump, to where it says so.)
    calls().into_iter().chain([ENDS]).for_each(|step| says(step.1, if step.1 == 0x262_45E0 { 0x75_5130 } else { step.1 }));
    goes_to(WITH_WORDS.1, words as *const () as usize);
    goes_to(WITH_NUMBERS.1, numbers as *const () as usize);
    goes_to(VIEW.1, current as *const () as usize);
    goes_to(VIEWED_AGAIN.1, viewed_again as *const () as usize);
    goes_to(QUEUES.1, queue as *const () as usize);
    // The two functions of the engine's that are called by us, behind the code that is looked at: add rsp, 0x28; pop rdi; pop rsi. (The other one has nothing to undo.)
    write(BINDS_ONE + 6, &[0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E]);
    says(BINDS_ONE, BINDS_ONE + 12);
    says(WAS_BOUND, WAS_BOUND + 9);
    // (Slot 5, third of the four kinds.)
    write(OTHER.0, &(5u16 << 2 | 2).to_le_bytes());
    write(STATES, &[0x11, 0x12, 0x21, 0x22, 0x31]);
    says(WAS_READ, WAS_READ + 9);
    // (Slots 16, 17 and so on, all of the first of the four kinds; an object for each place, whose word says which it is.)
    for (n, read) in (0u16..).zip(LEFT_TO_READ) {
        write(read.slot, &((16 + n) << 2).to_le_bytes());
        for object in read.from {
            let leak = |words: [u64; 6]| Box::leak(Box::new(words)).as_ptr() as u64;
            let (Object::At(place) | Object::Within(place)) = *object;
            let itself = leak([0, 0, 0, 0, 0, place as u64]);
            write(place, &if matches!(object, Object::Within(_)) { leak([0, itself, 0, 0, 0, 0]) } else { itself }.to_le_bytes());
        }
    }
    // The job: push rbx; mov rbx, rcx; sub rsp, 0xA0. At its end: add rsp, 0xA0; pop rbx; ret.
    write(JOB.1, &[0x53, 0x48, 0x89, 0xCB, 0x48, 0x81, 0xEC, 0xA0, 0, 0, 0]);
    write(ENDS.0 + 5, &[0x48, 0x81, 0xC4, 0xA0, 0, 0, 0, 0x5B, 0xC3]);
    // As the engine has them: lea rcx, [rbx + 0x780]; mov [rsp + 0x98], rcx; and in front of the other call mov rdx, [rsp + 0x98].
    write(VIEW.0 - 15, &[0x48, 0x8D, 0x8B, 0x80, 0x07, 0, 0, 0x48, 0x89, 0x8C, 0x24, 0x98, 0, 0, 0]);
    write(0x15B_61FA, &[0x48, 0x8B, 0x94, 0x24, 0x98, 0, 0, 0]);
    // mov rcx, 11; mov rdx, 12; mov r8, 13; mov r9, 14
    let given = [0x48, 0xC7, 0xC1, 11, 0, 0, 0, 0x48, 0xC7, 0xC2, 12, 0, 0, 0, 0x49, 0xC7, 0xC0, 13, 0, 0, 0, 0x49, 0xC7, 0xC1, 14, 0, 0, 0];
    write(WITH_WORDS.0 - given.len(), &given);
    // mov rax, a number; movq xmm0 to xmm3, rax
    let given: Vec<u8> = [1.5f64, 2.5, 3.5, 4.5]
        .iter()
        .zip(0u8..)
        .flat_map(|(n, k)| [&[0x48, 0xB8][..], &n.to_bits().to_le_bytes(), &[0x66, 0x48, 0x0F, 0x6E, 0xC0 + 8 * k]].concat())
        .collect();
    write(WITH_NUMBERS.0 - given.len(), &given);
    // What queues it: sub rsp, 40; lea r8, job; mov edx, 1; xor r9d, r9d; mov byte ptr [rsp + 32], 0; the call; add rsp, 40; ret
    let begin = QUEUES.0 - 24;
    let job = (JOB.0 as i32 - (begin as i32 + 11)).to_le_bytes();
    write(begin, &[&[0x48, 0x83, 0xEC, 0x28, 0x4C, 0x8D, 0x05][..], &job, &[0xBA, 1, 0, 0, 0, 0x45, 0x31, 0xC9, 0xC6, 0x44, 0x24, 0x20, 0]].concat());
    write(QUEUES.0 + 5, &[0x48, 0x83, 0xC4, 0x28, 0xC3]);
    base
}

/// Where the program is that is cut after this plan; the job's calls are ours in it.
fn program(plan: usize) -> usize {
    static AT: [OnceLock<usize>; PLANS.len()] = [const { OnceLock::new() }; PLANS.len()];
    *AT[plan].get_or_init(|| [make::<0>, make::<1>, make::<2>][plan]())
}

/// A phase with a view in it, which nobody but the engine may change.
fn phase() -> &'static [u8] {
    static ONE: OnceLock<Vec<u8>> = OnceLock::new();
    ONE.get_or_init(|| (0..0x780 + VIEW_BYTES).map(|k| k as u8).collect())
}

/// What the render thread queues in a frame.
fn frame(plan: usize) -> Vec<Record> {
    let base = program(plan);
    // SAFETY: the function written above.
    unsafe { std::mem::transmute::<usize, extern "system" fn(usize)>(base + QUEUES.0 - 24)(phase().as_ptr() as usize) };
    QUEUE.take()
}

fn of(job: &Record) -> Option<Half> {
    // SAFETY: a record as the engine's.
    unsafe { which(std::ptr::from_ref(job) as usize) }
}

/// What a recording thread does with a job: the steps it came to, without the job's end.
fn record(job: &Record) -> Vec<usize> {
    // SAFETY: a record of a job of the program above.
    unsafe {
        let _half = records(std::ptr::from_ref(job) as usize);
        std::mem::transmute::<usize, extern "system" fn(usize, u32)>(job.job)(job.phase, job.number);
    }
    let mut log = LOG.take();
    assert_eq!(log.pop(), Some(ENDS.1), "its end puts back what the thread had");
    log
}

/// One at a time: a second half looks for the first of its pair at a place that later pairs have too.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The functions of the job's calls in its order.
fn all() -> Vec<usize> {
    calls().into_iter().map(|(_, step)| step).collect()
}

/// What the halves of a plan do.
fn halves_of(plan: usize) -> [Vec<usize>; 2] {
    let (own, cut) = ([MARK, VIEW, TABLE, VIEWED_AGAIN], PLANS[plan].cut);
    let step = |(_, step): (usize, usize)| step;
    let first = calls().into_iter().filter(|c| c.0 < cut).map(step).collect();
    let second = calls().into_iter().filter(|c| c.0 >= cut || own.contains(c) || !PLANS[plan].steps.contains(c)).map(step).collect();
    [first, second]
}

#[test]
fn the_steps_are_in_the_job_in_its_order() {
    for plan in PLANS {
        assert!(plan.steps.is_sorted_by_key(|s| s.0) && plan.steps[0].0 > JOB.1 && plan.steps.last().unwrap().0 < ENDS.0);
        assert!(plan.steps.iter().any(|s| s.0 == plan.cut));
        assert!(plan.also.iter().all(|(at, _)| plan.steps.iter().any(|s| s.0 == *at)), "nothing is done where no step is ours");
        // The second half waits only for what is the first one's: the first comes to one more step of ours behind it, or it would never say that it is past.
        for (at, also) in plan.also {
            if let Also::Behind(there) = also {
                assert!(*there < plan.cut && plan.steps.iter().any(|s| s.0 > *there && s.0 <= plan.cut));
                // What it waits for is no later than what it comes to itself before its next step.
                assert!(plan.steps.iter().find(|s| s.0 > *at).is_none_or(|next| *there < next.0));
            }
        }
        // One thing at a place: only the first would be done.
        assert!(plan.also.is_sorted_by(|a, b| a.0 < b.0));
    }
    // Where something of the thread's or the context's own is changed and put back a little later no cut may lie.
    assert!([0x15B_594A..0x15B_59E3, 0x15B_65CD..0x15B_6C53].iter().all(|r| PLANS.iter().all(|p| !r.contains(&p.cut))));
    // As they stand in the program.
    assert_eq!((leads(0xE8, EARLY.steps[10]), leads(0xE8, QUEUES)), ([0xE8, 0x3A, 0x1E, 0xA1, 0x03], [0xE8, 0xA3, 0x22, 0xFE, 0x02]));
    assert_eq!(leads(0xE8, VIEW), [0xE8, 0xA1, 0xF3, 0xA4, 0x03]);
}

#[test]
fn two_halves_do_what_the_whole_does() {
    let _alone = alone();
    for plan in 0..PLANS.len() {
        let jobs = frame(plan);
        let phase = phase().as_ptr() as usize;
        assert_eq!((jobs.len(), jobs[0].phase, jobs[1].phase, jobs[0].kind, jobs[1].kind), (2, phase, phase, 1, 1));
        assert_eq!([of(&jobs[0]), of(&jobs[1])], [Some(Half::First), Some(Half::Second)]);
        assert_eq!([record(&jobs[0]), record(&jobs[1])], halves_of(plan), "{plan}");
        assert_eq!(stood(), 0, "the first is done");
    }
    // Each step that gives the card work is done once.
    for (plan, [first, second]) in [halves_of(0), halves_of(1), halves_of(2)].into_iter().enumerate() {
        let twice = first.len() + second.len() - all().len();
        assert_eq!(twice, [3, 7, 5][plan], "what is for a thread's own context in front of the cut");
    }
}

#[test]
fn any_other_job_is_recorded_whole() {
    let _alone = alone();
    for plan in 0..PLANS.len() {
        let mut job = frame(plan)[0];
        for number in [0, 1] {
            job.number = number;
            assert_eq!((of(&job), record(&job)), (None, all()));
        }
        // Another function's, with a number like ours.
        (job.job, job.number) = (program(plan) + JOB.1, 2);
        assert_eq!((of(&job), record(&job)), (None, all()));
    }
    // SAFETY: nought is no record.
    assert_eq!(unsafe { which(0) }, None);
}

#[test]
fn the_second_half_waits_for_the_first_where_it_has_to() {
    let _alone = alone();
    for plan in [1, 2] {
        let jobs = frame(plan);
        let long = Duration::from_millis(30);
        let (first, (second, stood)) = std::thread::scope(|threads| {
            let second = threads.spawn(|| (record(&jobs[1]), stood()));
            std::thread::sleep(long);
            (record(&jobs[0]), second.join().unwrap())
        });
        assert_eq!([first, second], halves_of(plan));
        assert!((10_000..1_500_000).contains(&stood), "{plan}: {stood}");
    }
}

#[test]
fn all_waits_of_a_second_half_have_one_limit() {
    let _alone = alone();
    // Nobody ever records the first half of this pair, and the second has stood for nearly as long as it may.
    let pair = 0x7000;
    STOOD.set(LONGEST.as_micros() as u32 - 20_000);
    let since = Instant::now();
    waits(pair, SAYS_ITS_PICTURES);
    waits(pair, BINDS_THE_FOURTH);
    assert!(since.elapsed() < LONGEST / 2, "{:?}", since.elapsed());
    assert!(u128::from(STOOD.replace(0)) >= LONGEST.as_micros());
}

#[test]
fn how_far_the_first_half_is() {
    let seen = |pair: u32, at: usize| pair << 16 | place(at);
    assert!(!is_past(seen(7, SAYS_ITS_PICTURES), 7, SAYS_ITS_PICTURES), "it is at it");
    assert!(is_past(seen(7, SAYS_ITS_PICTURES + 5), 7, SAYS_ITS_PICTURES) && is_past(seen(7, usize::MAX), 7, ENDS.0));
    // Another pair's: an earlier one, or none yet; a later one.
    assert!(!is_past(seen(6, usize::MAX), 7, JOB.0) && !is_past(0, 7, JOB.0));
    assert!(is_past(seen(15, JOB.0), 7, ENDS.0) && is_past(seen(0x1_0002, JOB.0), 0xFFFF, ENDS.0));
}

#[test]
fn each_half_has_a_view_of_its_own_and_the_whole_job_the_engines() {
    let _alone = alone();
    let engines = phase()[0x780..].as_ptr() as usize;
    for plan in 0..PLANS.len() {
        let jobs = frame(plan);
        SEEN.take();
        record(&Record { number: 0, ..jobs[0] });
        assert_eq!(SEEN.take(), [engines; 2]);
        // (The first half may leave in front of the step that takes the view from the stack.)
        for (job, times) in jobs.iter().zip([[1, 2, 2][plan], 2]) {
            record(job);
            let views = SEEN.take();
            assert_eq!(views.len(), times);
            assert!(views[0] != engines && views[0] % 16 == 0 && views.iter().all(|&view| view == views[0]));
            // SAFETY: this thread's own room.
            assert_eq!(unsafe { std::slice::from_raw_parts(views[0] as *const u8, VIEW_BYTES) }, &phase()[0x780..]);
        }
    }
}

#[test]
fn the_second_half_leaves_and_binds_what_the_steps_it_passes_over_would() {
    let _alone = alone();
    let mut context = vec![0u64; 0x8000 / 8];
    let mut block = vec![0u64; 0x1300 / 8];
    block[CONTEXT / 8] = context.as_mut_ptr() as u64;
    // Another job left its own words there.
    block[0x9A0 / 8] = 0x0000_0100_0000_0002;
    context[(BUFFER_WORDS + 8) / 8] = u64::MAX;
    let jobs = frame(1);
    record(&jobs[0]);
    TEST_BLOCK.set(block.as_mut_ptr() as usize);
    let second = record(&jobs[1]);
    TEST_BLOCK.set(0);
    let (block, context) = (std::hint::black_box(block), std::hint::black_box(context));
    assert_eq!(block[0x9A0 / 8], 0x0000_0001_0000_0000, "0; 1, 0");
    assert_eq!(context[BUFFERS / 8 + 5], (program(1) + OTHER.1) as u64);
    assert_eq!((context[CHANGED / 8], context[(BUFFER_WORDS + 8) / 8]), (0x4000, 0xFFFF_FFFF_0000_FFFF));
    // Right in front of the cut.
    let cut = second.iter().position(|&step| step == 0x357_1AA0).unwrap();
    assert_eq!(second[cut - 2..cut], [BINDS_ONE, WAS_BOUND]);
}

#[test]
fn the_second_half_draws_with_the_states_the_first_would_have_left_it() {
    let _alone = alone();
    let mut context = vec![0u64; 0x1_2600 / 8];
    let mut block = vec![0u64; 0x1300 / 8];
    block[CONTEXT / 8] = context.as_mut_ptr() as u64;
    // As a job begins, but for the bits. The faces' state was the last one sent, and the blending is what it is to be.
    context[0x1_2360 / 8] = u64::MAX;
    context[0x1_2378 / 8] = 0x1211;
    context[(0x1_2368 + SENT) / 8] = 0x31 << 32;
    context[STATES_CHANGED / 8] = 1 << 19 | 1;
    let jobs = frame(0);
    record(&jobs[0]);
    TEST_BLOCK.set(block.as_mut_ptr() as usize);
    let second = record(&jobs[1]);
    TEST_BLOCK.set(0);
    let context = std::hint::black_box(context);
    assert_eq!(second, halves_of(0)[1], "it calls nothing for it");
    assert_eq!(context[0x1_2368 / 8], 0x2221_0031_0000_00FF, "the stencil's number, the faces, the depth");
    assert_eq!((context[0x1_2360 / 8], context[0x1_2378 / 8]), (u64::MAX, 0x1211));
    assert_eq!(context[0x1_2310 / 8..0x1_2320 / 8], [0x3F80_0000_3F80_0000; 2]);
    // To be sent: the depth, the stencil's number and the factors. No longer: the faces. The bit of something else stays.
    assert_eq!(context[STATES_CHANGED / 8], 1 << 20 | 1 << 25 | 1 << 26 | 1);
}

/// A context of its own for the calling thread, while `f` runs.
fn with_context(f: impl FnOnce(&mut [u64], &mut [u64])) -> (Vec<u64>, Vec<u64>) {
    let mut context = vec![0u64; 0x1_2600 / 8];
    let mut block = vec![0u64; 0x1300 / 8];
    block[CONTEXT / 8] = context.as_mut_ptr() as u64;
    TEST_BLOCK.set(block.as_mut_ptr() as usize);
    f(&mut context, &mut block);
    TEST_BLOCK.set(0);
    (std::hint::black_box(context), std::hint::black_box(block))
}

#[test]
fn halfway_too_the_second_half_has_the_words_and_the_buffers() {
    let _alone = alone();
    let base = program(2);
    let jobs = frame(2);
    record(&jobs[0]);
    let mut second = Vec::new();
    let (context, block) = with_context(|_, block| {
        // Another job left its own words there.
        block[0x9A0 / 8] = 0x0000_0100_0000_0002;
        second = record(&jobs[1]);
    });
    assert_eq!(block[0x9A0 / 8], 0x0000_0001_0000_0000, "0; 1, 0");
    assert_eq!((context[BUFFERS / 8 + 5], context[CHANGED / 8]), ((base + OTHER.1) as u64, 0x4001), "the third of the constants' kinds, the first of the others");
    // Right in front of the cut.
    let cut = second.iter().position(|&step| step == 0x357_2850).unwrap();
    assert_eq!(second[cut - 2..cut], [BINDS_ONE, WAS_BOUND]);
}

#[test]
fn the_second_half_goes_on_with_the_states_the_first_had_at_the_cut() {
    let _alone = alone();
    let states = |context: &[u64]| [0x1_2310, 0x1_2318, 0x1_2360, 0x1_2368, 0x1_2378].map(|at| context[at / 8]);
    let begins = |context: &mut [u64], n: u64| {
        (context[0x1_2310 / 8], context[0x1_2360 / 8]) = (n, n + 1);
        (context[0x1_2368 / 8], context[0x1_2378 / 8]) = ((n + 2) << 48 | (n + 3) << 32 | (n + 4), n + 5);
    };
    let by_hand = [0x3F80_0000_3F80_0000, 0x3F80_0000_3F80_0000, u64::MAX, 0x2221_0031_0000_00FF, 0x1211];
    // The first time there is nothing yet, and the first half says nothing: the states of the one step.
    *LEFT.lock().unwrap() = None;
    let jobs = frame(2);
    record(&jobs[0]);
    let (context, _) = with_context(|_, _| _ = record(&jobs[1]));
    assert_eq!(states(&context), by_hand);
    // The first time the second half comes there first, and waits for them.
    let jobs = frame(2);
    let (second, first) = std::thread::scope(|threads| {
        let second = threads.spawn(|| with_context(|_, _| _ = record(&jobs[1])).0);
        std::thread::sleep(Duration::from_millis(30));
        let first = with_context(|context, _| {
            begins(context, 0x41);
            record(&jobs[0]);
        });
        (second.join().unwrap(), first.0)
    });
    assert_eq!((states(&second), states(&second)[0]), (states(&first), 0x41));
    assert_eq!(second[STATES_CHANGED / 8], 1 << 19 | 1 << 20 | 1 << 21 | 1 << 25 | 1 << 26);
    // From then on it takes the last ones, and does not wait at that step: the first is past the one before.
    let jobs = frame(2);
    // SAFETY: a record of ours.
    let (_, pair) = unsafe { of_pair(std::ptr::from_ref(&jobs[0]) as usize) }.unwrap();
    tell(pair, 0x15B_62F0);
    let (context, _) = with_context(|_, _| _ = record(&jobs[1]));
    assert_eq!((states(&context), stood()), (states(&first), 0));
    // The other cuts keep none.
    for plan in [0, 1] {
        let jobs = frame(plan);
        with_context(|context, _| {
            begins(context, 0x51);
            record(&jobs[0]);
        });
        assert_eq!(LEFT.lock().unwrap().unwrap().stencil, [0x45, 0, 0, 0]);
    }
    *LEFT.lock().unwrap() = None;
}

#[test]
fn halfway_the_second_half_binds_what_the_first_leaves_to_be_read() {
    let _alone = alone();
    let base = program(2);
    // What a context has in these slots.
    let there = |context: &[u64]| -> Vec<u64> { (0..LEFT_TO_READ.len()).map(|n| context[(TO_READ + (16 + n) * 8) / 8]).collect() };
    let words = |mirror: usize| -> Vec<u64> {
        let of = |read: &Read| match read.from[mirror.min(read.from.len() - 1)] {
            Object::At(place) | Object::Within(place) => place as u64,
        };
        LEFT_TO_READ.iter().map(of).collect()
    };
    let second_after = |left: Option<&[u64]>| {
        let jobs = frame(2);
        with_context(|context, _| {
            left.into_iter().flatten().enumerate().for_each(|(n, word)| context[(TO_READ + (16 + n) * 8) / 8] = *word);
            record(&jobs[0]);
        });
        let mut steps = Vec::new();
        let (context, _) = with_context(|context, _| {
            context[(READ_WORDS + 16 * 2) / 8] = u64::MAX;
            steps = record(&jobs[1]);
        });
        assert_eq!(steps.iter().filter(|&&step| step == WAS_READ).count(), LEFT_TO_READ.len());
        assert_eq!(context[(READ_WORDS + 16 * 2) / 8], 0, "each one's word");
        there(&context)
    };
    LEFT_READS.iter().for_each(|left| left.store(0, Relaxed));
    ELSE_THERE.iter().for_each(|n| n.store(0, Relaxed));
    // The first half's context has none of them: the ones without a mirror, and it is counted.
    assert_eq!(second_after(None), words(0));
    assert!(said().ends_with("1 times in +0x876ea2c, 1 times in +0x8d41dfc"), "the log says where");
    assert_eq!(ELSE_THERE.each_ref().map(|n| n.load(Relaxed)), [0; LEFT_TO_READ.len()]);
    // With a mirror, and without one again.
    assert_eq!(second_after(Some(&words(1))), words(1));
    assert_eq!(second_after(Some(&words(0))), words(0));
    assert_eq!(ELSE_THERE.each_ref().map(|n| n.load(Relaxed)), [0; LEFT_TO_READ.len()]);
    // An object that is not there yet is not bound, and nobody looks into it.
    let place = (base + 0x876_E2D0) as *mut usize;
    // SAFETY: a place of the program above, whose jobs only this test records now.
    let was = unsafe { place.replace(0) };
    let jobs = frame(2);
    record(&jobs[0]);
    let (context, _) = with_context(|_, _| _ = record(&jobs[1]));
    // SAFETY: as above.
    unsafe { place.write(was) };
    assert_eq!((there(&context)[1], there(&context)[2]), (0, words(0)[2]));
    LEFT_READS.iter().for_each(|left| left.store(0, Relaxed));
}

#[test]
fn halfway_the_second_half_waits_for_what_the_first_shares_with_it() {
    let does = |place: usize| HALFWAY.also.iter().find(|(at, _)| *at == place).map(|(_, also)| format!("{also:?}"));
    // As the later one does, but for where it stands: for the pictures only right in front of the cut, and for the tables that are bound first by then where it needs them.
    let moved = [0x15B_4F02, BEFORE_THE_FOURTH];
    let same: Vec<_> = LATER.also.iter().filter(|(_, also)| matches!(also, Also::Behind(_) | Also::Leaves(..))).filter(|(at, _)| !moved.contains(at)).collect();
    assert_eq!(same.len(), 3);
    assert!(same.iter().all(|(at, also)| does(*at) == Some(format!("{also:?}"))));
    let behind = |place| Some(format!("{:?}", Also::Behind(place)));
    assert_eq!(moved.map(does), [None, None]);
    assert_eq!([0x15B_62E6, BINDS_WHAT_THE_FIRST_FILLS].map(does), [behind(SAYS_ITS_PICTURES), behind(BINDS_THE_FOURTH)]);
    assert_eq!([0x15B_6C63, 0x15B_6C75].map(does), [behind(MIRRORS_END), behind(MIRRORS_END)]);
    // All steps between the two cuts are the first half's.
    assert!(HALFWAY.steps.is_sorted_by(|a, b| a.0 < b.0) && LATER.steps.iter().all(|step| HALFWAY.steps.contains(step)));
    assert_eq!(HALFWAY.steps.iter().filter(|s| s.0 >= LATER.cut && s.0 < HALFWAY.cut).count(), 5);
}

#[test]
fn table_4_is_the_first_halfs_alone_in_front_of_the_cut_halfway() {
    let _alone = alone();
    // (The job binds another table with the same function once, and both halves do that.)
    for (plan, binds) in [(0, [1, 3]), (1, [3, 3]), (2, [3, 1])] {
        let jobs = frame(plan);
        let seen = [0, 1].map(|half| record(&jobs[half]).iter().filter(|&&step| step == BINDS_A_TABLE).count());
        assert_eq!(seen, binds, "{plan}");
    }
}

#[test]
fn where_the_cut_halfway_cannot_be_had_the_early_one_is_taken() {
    let _alone = alone();
    let _made = [0, 1, 2].map(program);
    let bases = BASES.each_ref().map(|base| base.load(Acquire));
    let try_one = |other: Option<usize>, n: usize| {
        let base = unchanged();
        if let Some(at) = other {
            // SAFETY: a byte of a program of ours, of which nothing runs.
            unsafe { *((base + at) as *mut u8) ^= 1 };
        }
        // SAFETY: as above.
        let took = unsafe { put_one(n, base) };
        BASES.iter().zip(bases).for_each(|(at, was)| at.store(was, Release));
        took
    };
    assert_eq!([try_one(None, 2), try_one(None, 1), try_one(None, 0)], [Some(2), Some(1), Some(0)]);
    // Something that only this cut counts on; something all of them do; the second one has none in its place.
    assert_eq!([try_one(Some(0x15B_62EB + 1), 2), try_one(Some(0x359_543E), 2), try_one(Some(0x15B_6C63 + 1), 2)], [Some(0); 3]);
    assert_eq!([try_one(Some(VIEW.0 + 1), 2), try_one(Some(BINDS_ONE), 1)], [None, None]);
}

#[test]
fn a_program_with_one_byte_of_another_kind_is_found_out() {
    let (base, write) = room();
    write_calls(&write);
    for plan in PLANS {
        // SAFETY: the pieces that are looked at are there.
        let other = || unsafe { other(base, plan) };
        assert_eq!(other(), None);
        let code = plan.code.iter().copied().flatten().map(|(at, _)| *at);
        for at in [plan.steps[0].0, plan.cut, VIEW.0, QUEUES.0, ENDS.0, JOB.0].into_iter().chain(code) {
            // SAFETY: as above.
            let was = unsafe { ((base + at + 4) as *const u8).read() };
            write(at + 4, &[was ^ 1]);
            assert_eq!(other(), Some(at));
            write(at + 4, &[was]);
        }
        assert_eq!(other(), None);
    }
}

#[test]
fn a_call_that_cannot_be_changed_leaves_the_program_as_it_was() {
    let base = unchanged();
    let calls = [HALFWAY_STEPS[0], VIEW];
    let saved = calls.map(|call| SavedPatch { addr: base + call.0, orig: leads(0xE8, call).to_vec() });
    for call in calls {
        // SAFETY: a program of ours, of which nothing runs.
        unsafe { larp_loader::call_site(base + call.0, &leads(0xE8, call), base) }.unwrap();
    }
    // SAFETY: as above.
    assert_eq!(unsafe { other(base, &HALFWAY) }, Some(calls[0].0));
    assert!(undo(saved.into()));
    // SAFETY: as above.
    assert_eq!(unsafe { other(base, &HALFWAY) }, None);
}

#[test]
fn what_the_switch_asks_for() {
    let never = || -> bool { panic!("nobody asks how the last run ended") };
    let said = [" 0 ", "yes", "4", "1", " 2 ", "3"];
    for split_off in [false, true] {
        assert_eq!(said.map(|said| wanted(Some(said), split_off, never)), [None, None, None, Some(0), Some(1), Some(2)], "that very cut");
    }
    for unset in [None, Some(""), Some("  ")] {
        assert_eq!(wanted(unset, false, || false), Some(BY_ITSELF - 1));
        assert_eq!(wanted(unset, false, || true), None, "the last run crashed");
        assert_eq!(wanted(unset, true, never), None, "the player wants one job");
    }
}

/// The places and bytes are those of the game's own program, and each cut goes in there. None of its code runs.
#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn every_cut_fits_the_games_program() {
    let _alone = alone();
    let _made = [0, 1, 2].map(program);
    let bases = BASES.each_ref().map(|base| base.load(Acquire));
    for n in 0..PLANS.len() {
        let base = super::super::program_tests::lay_out().base;
        assert!(super::super::image::matches(base, PATH_TRACING.0, &leads(0xE8, PATH_TRACING)));
        for plan in PLANS {
            // SAFETY: a copy of the program, of which nothing runs.
            assert_eq!(unsafe { other(base, plan) }.map(|at| format!("{at:#x}")), None);
        }
        // SAFETY: as above.
        assert_eq!(unsafe { put_one(n, base) }, Some(n));
        // SAFETY: as above.
        assert_eq!(unsafe { other(base, PLANS[n]) }, Some(PLANS[n].steps[0].0));
        BASES[n].store(bases[n], Release);
    }
}
