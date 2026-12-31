//! The parts of the lighting's recording job no longer hold second contexts they have no use for.
//! `LARP_PC_CRIT_PATH=0`: they do, as before.
//!
//! **What the lighting and job 14 waited for.** With six to eight recording threads the engine
//! has five, four or three second contexts, which are lent to the jobs that need one
//! ([`super::beside`]). Which do goes by the function that records a job, and one that is not known
//! is taken for one that cannot do without. The lighting's is known, and needs none for the kinds
//! of work that go beside the drawing by default. But where it is cut in four ([`super::split`])
//! three parts begin in functions of ours, which nobody had told [`super::beside`] about. So each of
//! those took one. With four of them, the water (10 ms) and the ray structures (7 ms) had two and
//! two parts the rest: the last part and job 14, which does need one, could not begin before one came
//! back. A thread that finds nothing but such jobs sleeps until the next frame.
//!
//! **What is done.** Where the engine makes a task of a phase, a part of ours is shown to whoever
//! looks at that moment ([`super::order`]) as the job it is a part of: a copy of its record with
//! the title's function in it. The task then gets the part itself. Nothing else is told apart by
//! it, and the shared record is never written.
//!
//! **Why that is safe.**
//! - A part runs a stretch of the same code as the whole job (+0x15B4AB0), which is recorded without
//!   a second context when it is not cut, as its first part still is. Of all a part calls directly
//!   only two functions take one without a look whether there is one (+0x3373CE0, +0x35D4D20), and
//!   both are reached only if a kind of work goes beside the drawing that does not by default. Is it
//!   allowed (`LARP_PC_BESIDE`), the parts get one like the whole job. Work a part might reach
//!   through a table stays with the drawing then, and the log counts it ("dispatches kept on
//!   graphics").
//! - Neither the jobs' numbers, nor the order the card gets their lists in, nor who may go ahead of
//!   whom, nor the pages a job needs for that are touched ([`super::order`],
//!   [`super::command_pages`]). A part without a second context says itself that it left nothing
//!   for the other queues, as every job that only draws does.
//! - The parts wait for older parts only, and hold less than before while they do: no wait of one
//!   thread for another is new. The tests go through every order the rules allow.
//!
//! That a frame's critical path is worth measuring list by list, and that only the order of
//! recording may change and never that of sending, is from EngineHook (`record-phases`,
//! `first-list`; GPL-3.0-or-later). No code of it is here.
use std::ops::Range;
use std::sync::OnceLock;

use larp_game::hooks::Hooks;
use larp_game::mips::CallSite;

use super::{beside, image};

/// In `frame_run_render_phases`, the only call of the function that makes a task of a phase.
const MAKES: CallSite = CallSite {
    rva: 0x43C_3C67,
    bytes: [0xE8, 0xC4, 0x83, 0x20, 0x01],
};

/// In a phase: the function that records it, and its number.
const FUNCTION: usize = 0x8;
const NUMBER: usize = 0x1C;

/// The jobs [`super::split`] cuts, by their phases' number, and the title's functions for them.
const CUT: [(u32, usize); 2] = [(0x01, 0x15B_4AA0), (0x0B, 0x125_8AD0)];

/// `(task, phase, number, index, count)`: fills in a task, whose first word is its phase.
type Make = extern "system" fn(usize, usize, u32, u32, u32);

struct Placed {
    base: usize,
    make: Make,
    /// Where our own code lies.
    ours: Range<usize>,
}

static PLACED: OnceLock<Placed> = OnceLock::new();

/// A phase's record, as long as those of ours are.
#[repr(C, align(64))]
struct Phase([usize; 8]);

impl Placed {
    /// The title's function for the job a part of ours belongs to, by the function the part begins
    /// in and its phase's number. `None`: it is no part of ours.
    fn whole(&self, function: usize, number: u32) -> Option<usize> {
        if !self.ours.contains(&function) {
            return None;
        }
        CUT.iter()
            .find(|(cut, _)| *cut == number)
            .map(|(_, rva)| self.base + rva)
    }

    /// # Safety
    /// The arguments of the engine's call: a task nobody else has yet, and a live phase.
    unsafe fn made(&self, task: usize, phase: usize, number: u32, index: u32, count: u32) {
        // SAFETY: two fields of the engine's record, which it reads itself.
        let (function, id) = unsafe {
            (
                ((phase + FUNCTION) as *const usize).read(),
                ((phase + NUMBER) as *const u32).read(),
            )
        };
        let Some(whole) = self.whole(function, id) else {
            return (self.make)(task, phase, number, index, count);
        };
        // SAFETY: a record of ours (`split.rs`) is this long, and only the calling thread, the
        // engine's render thread, writes one.
        let mut shown = Phase(unsafe { (phase as *const [usize; 8]).read() });
        shown.0[FUNCTION / 8] = whole;
        (self.make)(
            task,
            std::ptr::from_ref(&shown) as usize,
            number,
            index,
            count,
        );
        // SAFETY: the task's first word. It is not in the ring before this returns.
        unsafe { (task as *mut usize).write(phase) };
    }
}

/// In place of the engine's call.
extern "system" fn made(task: usize, phase: usize, number: u32, index: u32, count: u32) {
    // (It is set before the call is redirected.)
    if let Some(placed) = PLACED.get() {
        // SAFETY: the engine's arguments.
        unsafe { placed.made(task, phase, number, index, count) };
    }
}

/// Where the module this code is in lies.
fn own_code() -> Option<Range<usize>> {
    let base = larp_loader::own_module();
    let word = |at: usize| {
        let mut word = [0; 4];
        image::read(at, &mut word).then(|| u32::from_le_bytes(word) as usize)
    };
    // `e_lfanew`, then `SizeOfImage` in the optional header.
    let header = word(base.checked_add(0x3C)?)?;
    let size = word(base.checked_add(header)?.checked_add(0x50)?)?;
    let code = base..base.checked_add(size)?;
    code.contains(&(made as *const () as usize)).then_some(code)
}

/// After [`super::order::install`], which says whether the lighting is cut and by whose rules its
/// parts are taken. Anything else than what this was made for leaves all as it is.
///
/// # Safety
/// As [`super::install`].
pub(super) unsafe fn install(base: usize, hooks: &Hooks) {
    const WHAT: &str = "the engine: the lighting's parts and the second contexts";
    // (Without lending no job is asked, and an uncut one is known.)
    let Some(lender) = beside::get().filter(|_| super::split::active()) else {
        return;
    };
    if !super::enabled("LARP_PC_CRIT_PATH") {
        tracing::info!("{WHAT}: each part takes one (LARP_PC_CRIT_PATH=0)");
        return;
    }
    let make = beside::goes_to(base, &MAKES);
    let fits = image::matches(base, MAKES.rva, &MAKES.bytes)
        && lender.table.record == FUNCTION
        && CUT
            .iter()
            .all(|(_, rva)| lender.table.uses.iter().any(|(job, _)| job == rva))
        && hooks
            .render_phases
            .as_ref()
            .is_some_and(|p| p.id == NUMBER && make == base + p.ring.task_init.rva);
    let Some(ours) = own_code().filter(|_| fits) else {
        tracing::warn!(
            "{WHAT}: not what was expected at +{:#x}, each part takes one",
            MAKES.rva
        );
        return;
    };
    // SAFETY: the function the call is to, which the table has with these arguments.
    let make = unsafe { std::mem::transmute::<usize, Make>(make) };
    if PLACED.set(Placed { base, make, ours }).is_err() {
        return;
    }
    // SAFETY: by contract; the bytes are compared, and ours takes what the engine's does.
    match unsafe {
        larp_loader::call_site(base + MAKES.rva, &MAKES.bytes, made as *const () as usize)
    } {
        Ok(()) => tracing::info!(
            contexts = lender.contexts(),
            "{WHAT}: a part takes one only where the whole job would"
        ),
        Err(e) => tracing::warn!("{WHAT}: {e}, each part takes one"),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    const BASE: usize = 0x1_4000_0000;

    /// What [`super::super::order`] has in place of the engine's function sees the record it is
    /// given; the engine's own keeps its address and copies its number.
    extern "system" fn make(task: usize, phase: usize, number: u32, index: u32, count: u32) {
        // SAFETY: the test's own task and phase.
        unsafe {
            let id = ((phase + NUMBER) as *const u32).read();
            let function = ((phase + FUNCTION) as *const usize).read();
            (task as *mut [usize; 6]).write([
                phase,
                id as usize,
                number as usize,
                index as usize,
                count as usize,
                function,
            ]);
        }
    }

    extern "system" fn part(_: usize, _: u32) -> u64 {
        0
    }

    fn placed() -> Placed {
        Placed {
            base: BASE,
            make,
            ours: own_code().expect("the test's own program"),
        }
    }

    fn phase(function: usize, id: u32) -> Phase {
        Phase([
            0x1111,
            function,
            0x2222,
            0x33 | (id as usize) << 32,
            4,
            5,
            6,
            7,
        ])
    }

    /// As `Beside::needs`, for the kinds of work that go beside the drawing by default.
    fn needs(function: usize) -> bool {
        let table = &super::super::places().unwrap().subrender.unwrap().beside;
        let job = function.wrapping_sub(BASE);
        match table.uses.binary_search_by_key(&job, |u| u.0) {
            Ok(k) => table.uses[k].1 & table.good_kinds != 0,
            Err(_) => table.drawing.binary_search(&job).is_err(),
        }
    }

    #[test]
    fn a_part_is_shown_as_its_job_and_queued_as_itself() {
        let ours = part as *const () as usize;
        for (id, rva, needs_one) in [(0x01, 0x15B_4AA0, false), (0x0B, 0x125_8AD0, true)] {
            let part = phase(ours, id);
            let (at, before) = (std::ptr::from_ref(&part) as usize, part.0);
            let mut task = [0usize; 6];
            // SAFETY: a task and a phase of the test's own.
            unsafe { placed().made(task.as_mut_ptr() as usize, at, 40, 41, 86) };
            assert_eq!(task, [at, id as usize, 40, 41, 86, BASE + rva]);
            assert_eq!(part.0, before, "the record is only read");
            // It was taken for a job that cannot do without; now it is what the whole job is.
            assert!(needs(ours));
            assert_eq!(needs(task[5]), needs_one);
        }
    }

    #[test]
    fn every_other_phase_is_handed_on_as_it_is() {
        let ours = part as *const () as usize;
        let elsewhere = {
            use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
            // SAFETY: a module every process has.
            unsafe { GetModuleHandleW(windows_sys::w!("kernel32.dll")) as usize + 0x1000 }
        };
        // The title's own, a mod's, and one of ours that is no part of a job that was cut.
        for (function, id) in [
            (BASE + 0x15B_4AA0, 0x01),
            (BASE + 0x130_4DD0, 0x0E),
            (elsewhere, 0x01),
            (ours, 0x4E),
            (0, 0x01),
        ] {
            let phase = phase(function, id);
            let at = std::ptr::from_ref(&phase) as usize;
            let mut task = [0usize; 6];
            // SAFETY: a task and a phase of the test's own.
            unsafe { placed().made(task.as_mut_ptr() as usize, at, 7, 8, 9) };
            assert_eq!(task, [at, id as usize, 7, 8, 9, function]);
        }
    }

    /// A job in [`every_order`]: waits, or is recorded (with the credits it holds), or is done.
    const RECORDED: u8 = 1;
    const AHEAD: u8 = 2;
    const PASSED: u8 = 4;
    const DONE: u8 = 8;

    /// Goes through every order in which `threads` threads can take and finish `jobs` (whether each
    /// needs a second context, the oldest first) by the rules of `order.rs`: whoever is not among
    /// the `ahead` that may pass older jobs takes the oldest it can, one context is kept for the
    /// oldest job that needs one, and a thread that finds nothing it can take sleeps. A job ends
    /// only when all older ones are done. That is the worst the engine's command memory can ask, and
    /// has in it that the lighting's parts wait for older parts.
    ///
    /// How often a thread was free and one of `parts` waited for nothing but a context. Panics if
    /// there is an order in which a frame does not end.
    fn every_order(
        jobs: &[bool],
        parts: Range<usize>,
        threads: usize,
        contexts: usize,
        ahead: usize,
    ) -> usize {
        let (mut seen, mut kept) = (HashSet::new(), 0);
        let mut open = vec![(vec![0u8; jobs.len()], 0usize)];
        while let Some((state, asleep)) = open.pop() {
            if !seen.insert((state.clone(), asleep)) {
                continue;
            }
            let count = |bit: u8| state.iter().filter(|s| *s & bit != 0).count();
            let mut next = Vec::new();
            if let Some(k) = state
                .iter()
                .position(|s| *s != DONE)
                .filter(|&k| state[k] != 0)
            {
                let mut after = state.clone();
                after[k] = DONE;
                next.push((after, asleep));
            }
            if threads > count(RECORDED) + asleep && state.contains(&0) {
                let lent = (0..jobs.len())
                    .filter(|&k| jobs[k] && state[k] & RECORDED != 0)
                    .count();
                let first = (0..jobs.len()).find(|&k| jobs[k] && state[k] == 0);
                let can = |k: usize| !jobs[k] || lent < contexts;
                let waits: Vec<_> = (0..jobs.len()).filter(|&k| state[k] == 0).collect();
                kept += usize::from(waits.iter().any(|k| parts.contains(k) && !can(*k)));
                let oldest = waits.iter().copied().find(|&k| can(k));
                for &k in waits.iter().filter(|&&k| can(k)) {
                    let may_pass = !jobs[k] || first == Some(k) || count(PASSED) + 1 < contexts;
                    if oldest != Some(k) && !(count(AHEAD) < ahead && may_pass) {
                        continue;
                    }
                    let mut after = state.clone();
                    after[k] = RECORDED
                        | if waits[0] < k { AHEAD } else { 0 }
                        | if jobs[k] && first != Some(k) {
                            PASSED
                        } else {
                            0
                        };
                    next.push((after, asleep));
                }
                if oldest.is_none() {
                    next.push((state.clone(), asleep + 1));
                }
            }
            assert!(
                !next.is_empty() || count(DONE) == jobs.len(),
                "stands still: {state:?}"
            );
            open.extend(next);
        }
        kept
    }

    #[test]
    fn in_every_order_a_frame_ends_and_no_part_waits_for_a_context() {
        let ours = part as *const () as usize;
        let whole = placed().whole(ours, 0x01).unwrap();
        // A draw, the ray structures, the lighting (its first part is the title's own phase), the
        // water, another draw and job 14.
        let frame = |part: usize| {
            [
                0xF0_8D20 + BASE,
                0x93_CD10 + BASE,
                0x15B_4AA0 + BASE,
                part,
                part,
                part,
                0x125_8AD0 + BASE,
                0x115_44B0 + BASE,
                0x130_4DD0 + BASE,
            ]
            .map(needs)
        };
        let (before, after) = (frame(ours), frame(whole));
        assert_eq!(
            before,
            [false, true, false, true, true, true, true, false, true]
        );
        assert_eq!(
            after,
            [false, true, false, false, false, false, true, false, true]
        );
        for (threads, contexts, ahead) in [(4, 2, 2), (5, 2, 3), (5, 3, 3), (6, 3, 3)] {
            assert_ne!(every_order(&before, 2..6, threads, contexts, ahead), 0);
            assert_eq!(every_order(&after, 2..6, threads, contexts, ahead), 0);
        }
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_program_makes_its_tasks_in_one_place() {
        let laid = super::super::program_tests::lay_out();
        let make = super::super::places()
            .unwrap()
            .render_phases
            .as_ref()
            .unwrap()
            .ring
            .task_init;
        assert!(image::matches(laid.base, MAKES.rva, &MAKES.bytes));
        assert_eq!(beside::goes_to(laid.base, &MAKES), laid.base + make.rva);
        // `mov [rcx], rdx`: the phase is a task's first word.
        assert!(image::matches(laid.base, make.rva, &[0x48, 0x89, 0x11]));
        let text = laid
            .info
            .sections
            .iter()
            .find(|s| s.name == ".text")
            .unwrap();
        let mut code = vec![0; text.virtual_size as usize];
        assert!(image::read(laid.base + text.rva as usize, &mut code));
        let calls: Vec<_> = code
            .windows(5)
            .enumerate()
            .filter(|(_, bytes)| matches!(bytes[0], 0xE8 | 0xE9))
            .map(|(at, bytes)| CallSite {
                rva: text.rva as usize + at,
                bytes: bytes.try_into().unwrap(),
            })
            .filter(|call| beside::goes_to(0, call) == make.rva)
            .map(|call| call.rva)
            .collect();
        assert_eq!(calls, [MAKES.rva]);
    }
}
