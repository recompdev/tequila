//! What the processor does: in every frame how much each thread worked, and when a frame does not end, where all of them stand meanwhile and why.
//!
//! A thread of the journal's goes along with the frames. How much a thread has worked it asks of Windows without stopping it. Only when a frame takes more
//! than twice as long as usual (and once a minute in a usual one, to compare) it also looks where each thread is: for that a thread is stopped for some
//! ten microseconds, and only if it has moved since the last look. (After Tequila's own `render/looks.rs`, which writes to the log and has to be asked for by
//! a variable; the two do not need each other.)
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use larp_loader::Thread;
use tequila_journal::kinds::{FrameWork, LookedAt, Paging};
use tequila_journal::{fact, is_on, note, wants};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};

use super::all_programs::{self, Asks, Now, PROGRAMS};
use super::places::Places;
use super::stacks::Stacks;
use crate::render::frames;

/// A frame is looked at from twice what is usual on, or so much more, whichever is later.
const LATE: Duration = Duration::from_millis(50);
/// From one look to the next, and after how many looks that doubles, trebles and so on. No more than that many of a frame.
const EVERY: Duration = Duration::from_millis(16);
const SLOWER: u32 = 16;
const LOOKS: u32 = 48;
/// A list of the threads is good for so long, and so many long frames are looked at in that time.
/// So long a look waits for the answers of the threads it asked where they are; what comes later is added then. `LOOKED`: in a usual frame, which has
/// one look only, and what is waited for when a frame is over.
const ANSWERS: Duration = Duration::from_millis(16);
const LOOKED: Duration = Duration::from_millis(60);
/// So many ask, and that many threads that do not answer are borne.
const HELPERS: usize = 4;
const LISTED: Duration = Duration::from_secs(5);
const FRAMES: u32 = 4;
const SECOND: Duration = Duration::from_secs(1);
const COMPARED: Duration = Duration::from_secs(60);
/// Stacks that get a number; what comes after that has nought.
const STACKS: usize = 5000;
/// Of other programs less than this in a frame is not told, in nanoseconds.
const LITTLE: u64 = 1_000_000;
/// Nor less than so many bytes read and written in a second.
const FEW: u64 = 64 << 10;

/// For the file: what a thread is for.
pub(super) const ROLES: [&str; 10] = [
    "main thread",
    "the thread that draws",
    "threads that record",
    "workers",
    "threads that read files",
    "Tequila's others",
    "the driver's",
    "the game's others",
    "Windows' and others'",
    "the journal's",
];
const MAIN: usize = 0;
const DRAWS: usize = 1;
const RECORDS: usize = 2;
const WORKERS: usize = 3;
const READS: usize = 4;
const OURS: usize = 5;
const DRIVER: usize = 6;
const GAME: usize = 7;
const OTHERS: usize = 8;
const JOURNAL: usize = 9;
/// It was met in the middle of a frame that did not end, and what it is for is found out behind that.
const NOT_KNOWN_YET: usize = usize::MAX;

/// Where the game's own threads begin, by their numbers.
static BEGIN: Mutex<Option<HashMap<u32, usize>>> = Mutex::new(None);

/// See [`super::thread_begins`].
pub(super) fn begins(id: u32, at: usize) {
    BEGIN.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default().insert(id, at);
}

/// What a thread is for. `begins`: where the game's program begins it, if it does; `inside`: the library its first function lies in.
fn role(main: bool, begins: Option<usize>, base: usize, name: &str, inside: &str) -> usize {
    let of = crate::engine::placement::ROUTINES;
    let begins_with = |all: &[&str]| all.iter().any(|a| name.starts_with(a));
    match begins.map(|at| at.wrapping_sub(base)) {
        _ if main => MAIN,
        Some(at) if at == of[0] => DRAWS,
        Some(at) if at == of[1] => RECORDS,
        Some(at) if at == of[2] => WORKERS,
        Some(_) => GAME,
        None if begins_with(&["pc-journal"]) => JOURNAL,
        None if begins_with(&["pc-reads-", "pc-kept"]) => READS,
        None if begins_with(&["pc-", "pipelines", "larp-", "tequila-", "prepare "]) => OURS,
        None if name.starts_with("D3D Background") || ["nv", "ati", "amd", "igd"].iter().any(|maker| inside.starts_with(maker)) => DRIVER,
        None if inside.starts_with("tequila_native") => OURS,
        None => OTHERS,
    }
}

/// Begins, if anything of this is wanted. `base`: the game's program.
pub(super) fn install(base: usize) {
    if !(wants::<FrameWork>() || wants::<Paging>()) {
        return;
    }
    let work = move || {
        hurries();
        match Watch::new(base) {
            Ok(watch) => watch.work(),
            Err(why) => super::not_available(&format!("what the threads do: {why}")),
        }
    };
    if let Err(why) = std::thread::Builder::new().name("pc-journal-threads".into()).spawn(work) {
        super::not_available(&format!("what the threads do: {why}"));
    }
}

/// (The calling thread has to run just when nobody gets to run.)
fn hurries() {
    // SAFETY: this thread.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
}

/// A thread, for the one that asks where it is, and what it had worked when somebody wanted to know (none: it was running, and is where it is).
struct Asked(Arc<Thread>, Option<u64>);
// SAFETY: a number, a handle and an address, which are good on every thread of the program. Nothing of it changes.
unsafe impl Send for Asked {}

/// Where it is. (Where in its function matters less than which that is, and would make a new stack of every look. To find that out can take as long as the
/// rest: the table of functions may not be in memory.)
fn stack_of(asked: &Asked) -> Vec<u64> {
    let mut frames = Vec::new();
    // (It has gone on in the meantime: where it is now is not where it stood. That can be long after, when whoever asks was held up himself.)
    if asked.1.is_some_and(|then| asked.0.cycles() != then) {
        return frames;
    }
    asked.0.stack(&mut frames);
    if let Some(first) = frames.first_mut() {
        *first = Thread::function(*first);
    }
    frames
}

struct Known {
    thread: Arc<Thread>,
    role: usize,
    /// How much it had worked when the frame began.
    cycles: u64,
    /// ... and since the last record of [`Threads`], up to there.
    lately: u64,
}

/// How a thread stood in some looks at a frame, and where: [`all_programs::STANDINGS`], Windows' own number for it, and the stack's.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Stood {
    thread: u32,
    standing: u64,
    reason: u32,
    stack: u64,
}

struct Seen {
    looks: u64,
    first: Duration,
    last: Duration,
}

struct Watch {
    base: usize,
    /// When it began, and the processor's clock then: that is what a thread's work is counted in.
    began: (Instant, u64),
    asks: Asks,
    asked: Stacks<Asked>,
    threads: Vec<Known>,
    stacks: HashMap<Vec<u64>, u64>,
    /// Those of them the file has not heard of. (Who names a place asks Windows for its libraries, and may wait there for the one that holds a frame up.)
    new: Vec<(u64, Vec<u64>)>,
    places: Places,
    /// When the last records of a second were, and what each other program had worked by then.
    second: (Instant, HashMap<u64, u64>),
    /// ... and read and written.
    files: HashMap<u64, [u64; 2]>,
    /// Since when hard faults and others are counted, for Windows' own count is of 32 bits.
    faults: [(u32, u64); 2],
}

/// The processor's own clock.
fn clock() -> u64 {
    // SAFETY: every such processor has it.
    unsafe { std::arch::x86_64::_rdtsc() }
}

impl Watch {
    fn new(base: usize) -> std::io::Result<Watch> {
        let now = Instant::now();
        Ok(Watch {
            base,
            began: (now, clock()),
            asks: Asks::default(),
            asked: Stacks::new(HELPERS, hurries, stack_of)?,
            threads: Vec::new(),
            stacks: HashMap::new(),
            new: Vec::new(),
            places: Places::default(),
            second: (now, HashMap::new()),
            files: HashMap::new(),
            faults: Default::default(),
        })
    }

    fn work(mut self) {
        let (mut listed, mut left, mut compared) = (None::<Instant>, 0, Instant::now());
        // The frame that is over, if that was seen when it was, and when.
        let mut over: Option<(u64, Instant)> = None;
        while is_on() {
            if listed.is_none_or(|at| at.elapsed() >= LISTED) {
                (listed, left) = (Some(Instant::now()), FRAMES);
                self.list();
                over = None;
            }
            if self.second.0.elapsed() >= SECOND {
                self.a_second();
                over = over.filter(|o| o.0 == frames::so_far());
            }
            let usual = frames::usual();
            let Some((shown, began)) = over.take().filter(|_| !usual.is_zero()) else {
                // (Where a frame begins is only known when the one before is shown.)
                if let Some(shown) = frames::next(frames::so_far(), Duration::from_millis(300)) {
                    self.begin();
                    over = Some((shown, Instant::now()));
                }
                continue;
            };
            let compares = compared.elapsed() >= COMPARED && frames::world_drawn();
            let patience = if compares { usual / 2 } else { (usual * 2).max(usual + LATE) };
            let mut next = frames::next(shown, patience.saturating_sub(began.elapsed()));
            if next.is_none() && frames::world_drawn() && (left > 0 || compares) && wants::<LookedAt>() {
                if compares {
                    compared = Instant::now();
                } else {
                    left -= 1;
                }
                next = self.looks_on(shown, began, !compares);
            } else if next.is_none() {
                next = frames::next(shown, SECOND);
            }
            // (One it did not see the end of is not told.)
            if let Some(next) = next {
                let now = Instant::now();
                if next == shown + 1 {
                    self.told(next, now - began);
                } else {
                    self.begin();
                }
                over = Some((next, now));
            }
        }
    }

    fn list(&mut self) {
        let old: HashMap<u32, (u64, u64, usize)> = self.threads.drain(..).map(|k| (k.thread.id(), (k.cycles, k.lately, k.role))).collect();
        let main = crate::engine::joinwake::main_thread();
        for thread in Thread::others() {
            let (id, now) = (thread.id(), thread.cycles());
            // (A number that was another thread's before begins anew. And the main thread is known a little later than the others.)
            let before = old.get(&id).filter(|o| o.0 <= now);
            let (cycles, lately, role) = before.copied().unwrap_or((now, 0, NOT_KNOWN_YET));
            self.threads.push(Known { thread: Arc::new(thread), role: if id == main && role != MAIN { NOT_KNOWN_YET } else { role }, cycles, lately });
        }
        self.finds_out();
    }

    /// Finds out what the threads are for of which that is not known yet, and says it. (It can still be asked of one that has ended, for it is held open.)
    fn finds_out(&mut self) {
        let main = crate::engine::joinwake::main_thread();
        for known in self.threads.iter_mut().filter(|k| k.role == NOT_KNOWN_YET) {
            let (id, name) = (known.thread.id(), known.thread.name());
            let begins = BEGIN.lock().unwrap_or_else(PoisonError::into_inner).as_ref().and_then(|all| all.get(&id).copied());
            let first = larp_loader::locate(begins.unwrap_or_else(|| known.thread.begins()));
            known.role = role(main != 0 && id == main, begins, self.base, &name, &first.to_ascii_lowercase());
            fact(&format!("thread {id}"), &format!("\"{name}\", {}, begins at {first}", ROLES[known.role]));
        }
    }

    /// Nanoseconds of so many cycles.
    fn time(&self, cycles: u64) -> u64 {
        let rate = clock().wrapping_sub(self.began.1) as f64 / (self.began.0.elapsed().as_nanos() as f64).max(1.0);
        (cycles as f64 / rate.max(0.1)) as u64
    }

    /// A frame begins now: what each thread worked until now is not of it. What it was since the last time.
    fn begin(&mut self) -> Vec<u64> {
        let each = |k: &mut Known| {
            let now = k.thread.cycles();
            let worked = now.saturating_sub(k.cycles);
            k.cycles = k.cycles.max(now);
            k.lately += worked;
            worked
        };
        self.threads.iter_mut().map(each).collect()
    }

    /// The frame is over that made it `shown`, after so long.
    fn told(&mut self, shown: u64, took: Duration) {
        let worked = self.begin();
        let (mut sums, mut most) = ([0; ROLES.len()], [0; ROLES.len()]);
        for (k, &worked) in self.threads.iter().zip(&worked) {
            sums[k.role] += worked;
            most[k.role] = most[k.role].max(worked);
        }
        let [main, draws, records, workers, reads, others] = [sums[MAIN], sums[DRAWS], most[RECORDS], sums[WORKERS], sums[READS], sums[OURS] + sums[DRIVER] + sums[GAME] + sums[OTHERS]].map(|n| self.time(n));
        note!(FrameWork { shown, took: took.as_nanos() as u64, main, draws, records, workers, reads, others });
    }

    /// What stands at a moment, once a second.
    fn a_second(&mut self) {
        let time = self.second.0.elapsed();
        self.second.0 = Instant::now();
        self.begin();
        let now = self.asks.now().unwrap_or_default();
        let ready: HashSet<u32> = now.threads.iter().filter(|t| all_programs::standing(t.state, t.reason) == all_programs::READY).map(|t| t.id).collect();
        let part = |ns: u64| 100.0 * ns as f64 / (time.as_nanos() as f64).max(1.0);
        for role in 0..ROLES.len() {
            let of = || self.threads.iter().filter(|k| k.role == role);
            let (sum, most) = of().fold((0, 0), |(sum, most), k| (sum + k.lately, most.max(k.lately)));
            if of().next().is_some() {
                note!(Threads {
                    role: role as u64,
                    threads: of().count() as u64,
                    worked: part(self.time(sum)),
                    busiest: part(self.time(most)),
                    ready: of().filter(|k| ready.contains(&k.thread.id())).count() as u64,
                });
            }
        }
        self.threads.iter_mut().for_each(|k| k.lately = 0);
        let (first, before) = (self.second.1.is_empty(), std::mem::take(&mut self.second.1));
        for (kind, (programs, worked)) in worked(&now, &before).into_iter().enumerate().filter(|(_, of)| of.0 > 0 && !first) {
            note!(OtherPrograms { program: kind as u64, programs, worked: part(self.time(worked)) });
        }
        self.second.1 = now.others.iter().map(|o| (o.0, o.2)).collect();
        for (kind, [read, written]) in filed(&now, &self.files).into_iter().enumerate().filter(|(_, of)| of.iter().sum::<u64>() >= FEW && !first) {
            note!(ProgramFiles { program: kind as u64, read, written });
        }
        self.files = now.files.iter().map(|f| (f.0, f.2)).collect();
        if !now.threads.is_empty() {
            for ((last, sum), said) in self.faults.iter_mut().zip([now.hard_faults, now.faults]) {
                *sum += u64::from(said.wrapping_sub(*last));
                *last = said;
            }
            note!(Paging { hard: self.faults[0].1, all: self.faults[1].1, in_memory: now.in_memory });
        }
    }

    /// Looks where all threads are until the frame behind `shown`, which began then, is over, or long enough. The number of the next one, if it saw it.
    fn looks_on(&mut self, shown: u64, began: Instant, long: bool) -> Option<u64> {
        let first = began.elapsed();
        let mut seen: HashMap<Stood, Seen> = HashMap::new();
        let mut last: HashMap<u32, (u32, u64)> = HashMap::new();
        let (mut looks, mut ready, mut cost, mut faults) = (0u32, 0, Duration::ZERO, None::<[u32; 2]>);
        // (The longest of each step, so that the file says where the looking itself was held up.)
        let mut steps = [Duration::ZERO; 3];
        let (mut before, mut programs) = (None::<HashMap<u64, u64>>, Vec::new());
        let next = loop {
            let at = Instant::now();
            let asked = self.asks.now();
            steps[0] = steps[0].max(at.elapsed());
            if let Some(now) = asked {
                let when = began.elapsed();
                self.meets(&now);
                steps[1] = steps[1].max(began.elapsed().saturating_sub(when));
                let met = Instant::now();
                self.adds(&mut last, &mut seen, Duration::ZERO);
                self.look(&now, &mut last, if long { ANSWERS } else { LOOKED }, |stood| {
                    let of = seen.entry(stood).or_insert(Seen { looks: 0, first: when, last: when });
                    (of.looks, of.last) = (of.looks + 1, when);
                });
                steps[2] = steps[2].max(met.elapsed());
                ready = ready.max(now.threads.iter().filter(|t| all_programs::standing(t.state, t.reason) == all_programs::READY).count() as u64);
                faults = Some([faults.map_or(now.hard_faults, |f| f[0]), now.hard_faults]);
                let from = before.get_or_insert_with(|| now.others.iter().map(|o| (o.0, o.2)).collect());
                programs = worked(&now, from);
            }
            looks += 1;
            cost += at.elapsed();
            // (Of a usual frame one look is enough.)
            let wait = if long { EVERY * (1 + looks / SLOWER) } else { SECOND };
            let next = frames::next(shown, wait);
            if next.is_some() || looks >= LOOKS || !long {
                break next.or_else(|| frames::next(shown, SECOND * 10));
            }
        };
        self.adds(&mut last, &mut seen, LOOKED);
        self.names();
        self.finds_out();
        let shown = shown + 1;
        let programs: Vec<u64> = programs.into_iter().map(|of| self.time(of.1)).collect();
        note!(LookedAt {
            shown,
            long: long.into(),
            took: began.elapsed().as_nanos() as u64,
            first: first.as_nanos() as u64,
            looks: looks.into(),
            programs: programs.iter().sum(),
            ready,
            hard_faults: faults.map_or(0, |[a, b]| b.wrapping_sub(a).into()),
            cost: cost.as_nanos() as u64,
            asking: steps[0].as_nanos() as u64,
            meeting: steps[1].as_nanos() as u64,
            looking: steps[2].as_nanos() as u64,
        });
        for (kind, &worked) in programs.iter().enumerate().filter(|(_, worked)| **worked >= LITTLE) {
            note!(ProgramLook { shown, program: kind as u64, worked });
        }
        let of: HashMap<u32, (usize, u64)> = self.threads.iter().map(|k| (k.thread.id(), (k.role, k.thread.cycles().saturating_sub(k.cycles)))).collect();
        for (stood, seen) in seen {
            let Some(&(role, worked)) = of.get(&stood.thread) else { continue };
            note!(ThreadLook {
                shown,
                thread: stood.thread.into(),
                role: role as u64,
                standing: stood.standing,
                reason: stood.reason.into(),
                stack: stood.stack,
                looks: seen.looks,
                first: seen.first.as_nanos() as u64,
                last: seen.last.as_nanos() as u64,
                worked: self.time(worked),
            });
        }
        next
    }

    /// Threads that began since the last list: one of them may be what a frame waits for.
    fn meets(&mut self, now: &Now) {
        let known: HashSet<u32> = self.threads.iter().map(|k| k.thread.id()).collect();
        // SAFETY: a plain query.
        let own = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        let new: HashSet<u32> = now.threads.iter().map(|t| t.id).filter(|id| *id != own && !known.contains(id)).collect();
        if !new.is_empty() {
            let met = Thread::others().into_iter().filter(|t| new.contains(&t.id()));
            self.threads.extend(met.map(|thread| Known { cycles: thread.cycles(), thread: Arc::new(thread), role: NOT_KNOWN_YET, lately: 0 }));
        }
    }

    /// Answers that came after their look. The thread has not moved since, so it stood there in those looks too.
    fn adds(&mut self, last: &mut HashMap<u32, (u32, u64)>, seen: &mut HashMap<Stood, Seen>, patience: Duration) {
        for (id, switches, frames) in self.asked.answers(patience) {
            let stack = self.number(frames);
            let Some(is) = last.get_mut(&id).filter(|is| is.0 == switches && is.1 == 0 && stack != 0) else { continue };
            is.1 = stack;
            let open: Vec<_> = seen.keys().filter(|stood| stood.thread == id && stood.stack == 0).copied().collect();
            for stood in open {
                let Some(old) = seen.remove(&stood) else { continue };
                let of = seen.entry(Stood { stack, ..stood }).or_insert(Seen { looks: 0, first: old.first, last: old.last });
                (of.looks, of.first, of.last) = (of.looks + old.looks, of.first.min(old.first), of.last.max(old.last));
            }
        }
    }

    /// One look. `last`: how often each thread had been given a processor by the look before, and its stack then (nought: nobody knows yet).
    fn look(&mut self, now: &Now, last: &mut HashMap<u32, (u32, u64)>, patience: Duration, mut tells: impl FnMut(Stood)) {
        let stands: HashMap<u32, all_programs::Stands> = now.threads.iter().map(|t| (t.id, *t)).collect();
        let standing = |t: &all_programs::Stands| all_programs::standing(t.state, t.reason);
        let mut wanted = Vec::new();
        for known in &self.threads {
            let id = known.thread.id();
            let Some(t) = stands.get(&id) else { continue };
            // (One that has not run since is where it was.)
            let moved = last.get(&id).is_none_or(|is| is.0 != t.switches) || standing(t) == all_programs::RUNS;
            if moved {
                last.insert(id, (t.switches, 0));
            }
            if (moved || last[&id].1 == 0) && !self.asked.own.contains(&id) {
                let worked = (standing(t) != all_programs::RUNS).then(|| known.thread.cycles());
                let waits_inside = [all_programs::INSIDE, all_programs::PAGE].contains(&standing(t));
                wanted.push(((waits_inside, known.role), (id, t.switches, Asked(known.thread.clone(), worked))));
            }
        }
        // (Those that may keep whoever asks them waiting come last, and those the picture hangs on first.)
        wanted.sort_by_key(|w| w.0);
        self.asked.ask(wanted.into_iter().map(|w| w.1));
        for (id, switches, frames) in self.asked.answers(patience) {
            let stack = self.number(frames);
            if let Some(is) = last.get_mut(&id).filter(|is| is.0 == switches) {
                is.1 = stack;
            }
        }
        for known in &self.threads {
            let id = known.thread.id();
            let (Some(t), Some(&(_, stack))) = (stands.get(&id), last.get(&id)) else { continue };
            // (Of one that runs the reason is of its last wait.)
            let how = standing(t);
            tells(Stood { thread: id, standing: how, reason: if how == all_programs::RUNS { 0 } else { t.reason }, stack });
        }
    }

    /// The number of a stack.
    fn number(&mut self, stack: Vec<u64>) -> u64 {
        if stack.is_empty() {
            return 0;
        }
        if let Some(&n) = self.stacks.get(&stack) {
            return n;
        }
        if self.stacks.len() >= STACKS {
            return 0;
        }
        let n = self.stacks.len() as u64 + 1;
        self.new.push((n, stack.clone()));
        self.stacks.insert(stack, n);
        n
    }

    /// Says what the new stacks are.
    fn names(&mut self) {
        for (n, stack) in std::mem::take(&mut self.new) {
            let said: Vec<_> = stack.iter().map(|&at| self.places.said(at)).collect();
            fact(&format!("stack {n}"), &said.join(" < "));
        }
    }
}

/// How many other programs of each kind there are, and the cycles they have worked since `before`.
fn worked(now: &Now, before: &HashMap<u64, u64>) -> Vec<(u64, u64)> {
    let mut all = vec![(0, 0); PROGRAMS.len()];
    for &(id, kind, cycles) in &now.others {
        all[kind].0 += 1;
        // (One that is new has worked all of it since.)
        all[kind].1 += cycles.saturating_sub(before.get(&id).copied().unwrap_or(0));
    }
    all
}

/// What the programs of each kind have read and written since `before`. (One that is new has done all of it since.)
fn filed(now: &Now, before: &HashMap<u64, [u64; 2]>) -> Vec<[u64; 2]> {
    let mut all = vec![[0; 2]; PROGRAMS.len()];
    for &(id, kind, files) in &now.files {
        let old = before.get(&id).copied().unwrap_or_default();
        (0..2).for_each(|i| all[kind][i] += files[i].saturating_sub(old[i]));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_is_known_by_where_it_begins_or_by_its_name() {
        let [draws, records, works] = crate::engine::placement::ROUTINES;
        let base = 0x1_4000_0000;
        let of = |begins: Option<usize>, name, inside| ROLES[role(false, begins.map(|at| base + at), base, name, inside)];
        assert_eq!(ROLES[role(true, Some(base + draws), base, "", "")], "main thread");
        assert_eq!([draws, records, works, 0x1234].map(|at| of(Some(at), "", "tequila.exe+0x1")), ["the thread that draws", "threads that record", "workers", "the game's others"]);
        assert_eq!(of(None, "pc-journal", "tequila_native.dll+0x1"), "the journal's");
        assert_eq!(of(None, "pc-memory", "tequila_native.dll+0x1"), "Tequila's others");
        assert_eq!(of(None, "", "nvwgf2umx.dll+0x1"), "the driver's");
        assert_eq!(of(None, "", "ntdll.dll+0x1"), "Windows' and others'");
    }

    #[test]
    fn a_thread_that_works_and_one_that_waits_are_told_apart() {
        let (go_on, waits) = std::sync::mpsc::channel::<()>();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let over = stop.clone();
        let named = |name: &str| std::thread::Builder::new().name(name.into());
        let one = named("one that waits").spawn(move || waits.recv().is_err()).unwrap();
        let two = named("one that works").spawn(move || while !over.load(std::sync::atomic::Ordering::Relaxed) { std::hint::spin_loop() }).unwrap();
        let mut watch = Watch::new(0).unwrap();
        watch.list();
        // (A thread gives itself its name, a moment after it has begun.)
        let at = |watch: &Watch, name: &str| watch.threads.iter().position(|k| k.thread.name() == name);
        let ids = ["one that waits", "one that works"].map(|name| {
            (0..200).find_map(|_| at(&watch, name).or_else(|| { std::thread::sleep(Duration::from_millis(5)); None })).expect("it is among them")
        });
        std::thread::sleep(Duration::from_millis(50));
        watch.begin();
        std::thread::sleep(Duration::from_millis(200));
        let worked = watch.begin();
        let [waited, busy] = ids.map(|i| watch.time(worked[i]));
        assert!(waited < 2_000_000 && busy > 20_000_000 && busy < 400_000_000, "{waited} {busy}");
        let (mut last, mut stood) = (HashMap::new(), Vec::new());
        for _ in 0..3 {
            let now = watch.asks.now().unwrap();
            watch.look(&now, &mut last, Duration::from_secs(20), |s| stood.push(s));
        }
        let waits = watch.threads[ids[0]].thread.id();
        let all: HashSet<Stood> = stood.iter().copied().filter(|s| s.thread == waits).collect();
        assert_eq!((all.len(), all.iter().next().map(|s| (s.standing, s.stack > 0))), (1, Some((2, true))), "it stands where it stood");
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        drop(go_on);
        assert!(one.join().unwrap());
        two.join().unwrap();
    }

    #[test]
    fn a_thread_that_does_not_answer_holds_nobody_up_and_is_added_later() {
        let (go_on, waits) = std::sync::mpsc::channel::<()>();
        let waiting = std::thread::Builder::new().name("one that waits long".into()).spawn(move || waits.recv().is_err()).unwrap();
        let mut watch = Watch::new(0).unwrap();
        let (lets_go, stands) = std::sync::mpsc::channel::<()>();
        let stands = Arc::new(Mutex::new(stands));
        // (Nobody is answered for before all are let go, as when the SSD stands.)
        watch.asked = Stacks::new(1, || (), move |asked: &Asked| { let _ = stands.lock().unwrap().recv(); stack_of(asked) }).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        watch.list();
        let id = watch.threads.iter().find(|k| k.thread.name() == "one that waits long").unwrap().thread.id();
        let (mut last, mut seen) = (HashMap::new(), HashMap::new());
        let began = Instant::now();
        for _ in 0..3 {
            let now = watch.asks.now().unwrap();
            watch.adds(&mut last, &mut seen, Duration::ZERO);
            watch.look(&now, &mut last, Duration::from_millis(5), |stood| {
                let of = seen.entry(stood).or_insert(Seen { looks: 0, first: Duration::ZERO, last: Duration::ZERO });
                of.looks += 1;
            });
        }
        assert!(began.elapsed() < Duration::from_secs(3), "{:?}", began.elapsed());
        let of = |seen: &HashMap<Stood, Seen>| seen.iter().filter(|(stood, _)| stood.thread == id).map(|(stood, seen)| (stood.stack > 0, seen.looks)).collect::<Vec<_>>();
        assert_eq!(of(&seen), [(false, 3)]);
        drop(lets_go);
        watch.adds(&mut last, &mut seen, Duration::from_secs(20));
        assert_eq!(of(&seen), [(true, 3)], "it stood there in all three looks");
        drop(go_on);
        assert!(waiting.join().unwrap());
    }

    /// A game of its own (a journal is one in a program's life): frames of 10 ms, and one in which this thread waits for another that works 400 ms.
    #[test]
    fn a_frame_that_does_not_end_says_who_held_it_up() {
        const FOLDER: &str = "TEQUILA_TEST_JOURNAL_OF_THREADS";
        let Some(folder) = std::env::var_os(FOLDER).map(std::path::PathBuf::from) else {
            let folder = std::env::temp_dir().join(format!("tequila-journal-threads-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            let own = std::env::current_exe().unwrap();
            let name = "journal::threads::tests::a_frame_that_does_not_end_says_who_held_it_up";
            let ran = std::process::Command::new(own).args([name, "--exact", "--nocapture"]).env(FOLDER, &folder).output().unwrap();
            let said = String::from_utf8_lossy(&ran.stdout).into_owned() + &String::from_utf8_lossy(&ran.stderr);
            std::fs::remove_dir_all(&folder).unwrap();
            assert!(ran.status.success(), "{said}");
            return;
        };
        let options = tequila_journal::Options::read(Some("2"), Some("1s"), None).unwrap();
        let list = |unit: &str, names: &[&str]| (unit.to_owned(), names.iter().map(|&name| name.to_owned()).collect());
        let lists = vec![list("role", &ROLES), list("standing", &all_programs::STANDINGS), list("program", &PROGRAMS)];
        let start = tequila_journal::Start { options, folder, began: 1_700_000_000_000, ahead: 0, facts: Vec::new(), lists, sample: Box::new(|| ()) };
        let path = tequila_journal::start(start).unwrap();
        install(0);
        let frame = |time| {
            std::thread::sleep(Duration::from_millis(time));
            frames::pretend();
        };
        (0..150).for_each(|_| frame(10));
        let holds = || {
            let began = Instant::now();
            while began.elapsed() < Duration::from_millis(400) {
                std::hint::spin_loop();
            }
        };
        std::thread::Builder::new().name("pc-holds-it-up".into()).spawn(holds).unwrap().join().unwrap();
        // (This one came after the list of the threads was made. The next one is there long before.)
        frames::pretend();
        let (go_on, waits) = std::sync::mpsc::channel::<()>();
        let (over, done) = std::sync::mpsc::channel();
        let held = std::thread::Builder::new().name("pc-holds-it-up".into()).spawn(move || waits.iter().for_each(|()| { holds(); over.send(()).unwrap(); })).unwrap();
        (0..550).for_each(|_| frame(10));
        go_on.send(()).unwrap();
        done.recv().unwrap();
        frames::pretend();
        (0..50).for_each(|_| frame(10));
        drop(go_on);
        held.join().unwrap();
        tequila_journal::ends(Duration::from_secs(5));
        let journal = tequila_journal::file::Journal::read(std::fs::File::open(&path).unwrap()).unwrap();
        let summary = tequila_journal::summary::of(&journal);
        println!("{summary}");
        let looked = journal.rows("LookedAt", ["shown", "long", "took", "looks", "cost"]);
        let held: Vec<_> = looked.iter().filter(|r| r.is[1] == Some(1.0) && r.is[2] > Some(380e6)).map(|r| r.is).collect();
        assert_eq!(held.len(), 2, "{looked:?}");
        let threads = journal.rows("ThreadLook", ["shown", "thread", "standing", "worked", "looks"]);
        for frame in held {
            assert!(frame[3] >= Some(8.0), "{frame:?}");
            let holder = threads.iter().filter(|r| r.is[0] == frame[0]).max_by(|a, b| a.is[3].unwrap().total_cmp(&b.is[3].unwrap())).unwrap().is;
            assert!(holder[3].is_some_and(|worked| worked > 200e6), "{holder:?}");
            // (It may have ended before it could be asked for its name.)
            let name = format!("thread {}", holder[1].unwrap());
            assert!(journal.later.iter().any(|l| l.1 == name && l.2.starts_with("\"pc-holds-it-up\", Tequila's others")), "{name}");
        }
        // The frames before it are of the usual length and nobody looked at them more than once a minute.
        assert!(looked.len() < 12, "{looked:?}");
        let frames = journal.rows("FrameWork", ["shown", "took"]);
        assert!(frames.len() > 500, "{}", frames.len());
        assert!(summary.contains("Frames that did not end"));
    }

    #[test]
    fn what_other_programs_worked_is_summed_by_their_kind() {
        let now = Now { others: vec![(7, 0, 100), (8, 9, 50), (9, 9, 70)], ..Now::default() };
        let all = worked(&now, &HashMap::from([(7, 60), (8, 50)]));
        assert_eq!((all[0], all[9], all[1]), ((1, 40), (2, 70), (0, 0)));
        let now = Now { files: vec![(7, 0, [100, 5]), (8, 11, [50, 0]), (9, 11, [70, 9])], ..Now::default() };
        let all = filed(&now, &HashMap::from([(7, [60, 5]), (8, [80, 0])]));
        assert_eq!((all[0], all[11]), ([40, 0], [70, 9]));
    }
}
