//! How long a frame may prepare streamed textures (`LARP_TEX_PREP_BUDGET_MS`, 1 without it, 0: as long as it takes).
//!
//! The engine gathers textures that are to change their levels into jobs, and before a frame is drawn one function (`+0x4FD22D0`) goes through those that
//! wait, oldest first: for each the levels are given up, asked for and read (`crate::engine::textures`). Mostly that is one job or none. After a turn or a
//! fast drive there are several at once, and one frame pays for all of them.
//!
//! Each job has the number of the frame it may first run in, and the engine stops at the first whose frame has not come. So where a frame has spent its time
//! the next job gets the number of the next frame, and the engine stops there by its own rule. Their order stays, and as the time is looked at behind a job,
//! at least one runs in every frame. When the engine wants all of them now (a flush, a reset, one that waited too long) it does not look at that number at
//! all. Nor does the number outlive this: the engine writes it anew before it looks at it to give up a job's old levels.
//!
//! On a loading screen everything runs as it comes. With [`FULL`] jobs waiting none is put off either: the engine has 64, and without a free one it changes no
//! texture in that frame.
//!
//! The rule and its numbers are adapted from EngineHook's `dstorage/textures/frame_limit.rs` (GPL-3.0-or-later).
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

const USUAL: Duration = Duration::from_millis(1);
/// So many jobs in line are not made to wait any longer.
const FULL: usize = 8;
/// A job's fields: the next one, and the frame it may first run in.
const NEXT: usize = 0;
const FROM: usize = 0x88;
/// The number of the frame the engine is at.
const FRAME: usize = 0xA94_37AC;

/// The engine's look at a job's number: not if all are wanted (`cmp [rsp+2Fh], 0; jne`), else `mov ecx, [FRAME]; cmp ecx, [job+88h]; jb` to the end.
const LOOK: (usize, [u8; 25]) = (
    0x4FD_231A,
    [
        0x80, 0x7C, 0x24, 0x2F, 0x00, 0x75, 0x12, // all of them?
        0x8B, 0x0D, 0x85, 0x14, 0x97, 0x05, // the engine's frame
        0x3B, 0x88, 0x88, 0x00, 0x00, 0x00, // the job's
        0x0F, 0x82, 0xD7, 0x00, 0x00, 0x00, // not yet
    ],
);
/// Where a job that was read gets another number (`mov [rcx+88h], eax`), before the engine looks at it for anything else.
const ANEW: (usize, [u8; 6]) = (0x12_2151, [0x89, 0x81, 0x88, 0x00, 0x00, 0x00]);

/// Where the frame's number is, in an image that is as it should be.
static AT: OnceLock<usize> = OnceLock::new();

/// A value that is no time is as none at all.
fn budget_of(value: Option<&str>) -> Option<Duration> {
    let ms = value.and_then(|v| v.trim().parse::<f64>().ok()).filter(|ms| (0.0..=1000.0).contains(ms));
    let budget = ms.map_or(USUAL, |ms| Duration::from_secs_f64(ms / 1e3));
    (!budget.is_zero()).then_some(budget)
}

fn budget() -> Option<Duration> {
    static BUDGET: OnceLock<Option<Duration>> = OnceLock::new();
    *BUDGET.get_or_init(|| budget_of(std::env::var("LARP_TEX_PREP_BUDGET_MS").ok().as_deref()))
}

/// Whether the engine's code is what is written above. If not: where it is another one.
///
/// # Safety
/// The engine's image is mapped at `base`.
unsafe fn known(base: usize) -> Result<(), usize> {
    for (at, bytes) in [(LOOK.0, &LOOK.1[..]), (ANEW.0, &ANEW.1[..])] {
        // SAFETY: by the caller.
        if unsafe { std::slice::from_raw_parts((base + at) as *const u8, bytes.len()) } != bytes {
            return Err(at);
        }
    }
    Ok(())
}

/// From here on frames have a budget, if the image is the one this is for. Changes nothing in it.
///
/// # Safety
/// The engine's image is mapped at `base`, for good.
pub(crate) unsafe fn install(base: usize) {
    let Some(budget) = budget() else {
        tracing::info!("texture budget: off (LARP_TEX_PREP_BUDGET_MS), a frame prepares all textures that wait");
        return;
    };
    // SAFETY: by the caller.
    match unsafe { known(base) } {
        Ok(()) => {
            let _ = AT.set(base + FRAME);
            tracing::info!("texture budget: a frame that prepared textures for {budget:?} leaves the rest to the next");
        }
        Err(at) => tracing::warn!("texture budget: title+{at:#x} is not the code this knows; a frame prepares all textures that wait"),
    }
}

/// What the frame that is being prepared has spent.
struct Spent {
    frame: AtomicU32,
    ns: AtomicU64,
}

impl Spent {
    const fn new() -> Spent {
        Spent { frame: AtomicU32::new(0), ns: AtomicU64::new(0) }
    }

    /// A job of `frame` took `time`: what all of its jobs took so far. (One thread at a time, under the engine's lock.)
    fn add(&self, frame: u32, time: Duration) -> Duration {
        let before = if self.frame.swap(frame, Relaxed) == frame { self.ns.load(Relaxed) } else { 0 };
        let all = before.saturating_add(time.as_nanos().try_into().unwrap_or(u64::MAX));
        self.ns.store(all, Relaxed);
        Duration::from_nanos(all)
    }
}

static SPENT: Spent = Spent::new();
/// Since the last line: jobs, their microseconds, jobs put off, and times too many were waiting for that.
static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// What became of the job behind the one that ran.
#[derive(Debug, PartialEq)]
enum Behind {
    /// There is none, or the engine lets it wait by itself.
    Nothing,
    PutOff,
    Full,
}

/// The job `first` does not run before the frame after `frame`.
///
/// # Safety
/// 0, or the first of the engine's list of jobs, which nobody changes meanwhile.
unsafe fn put_off(first: usize, frame: u32) -> Behind {
    let from = (first + FROM) as *mut u32;
    // (At the very last number there is none behind it.)
    let Some(after) = frame.checked_add(1).filter(|_| first != 0) else { return Behind::Nothing };
    // SAFETY: a field of a job, by the caller.
    if unsafe { from.read() } > frame {
        return Behind::Nothing;
    }
    // SAFETY: as above.
    let next = |job: &usize| Some(unsafe { ((job + NEXT) as *const usize).read() }).filter(|&job| job != 0);
    if std::iter::successors(Some(first), next).nth(FULL - 1).is_some() {
        return Behind::Full;
    }
    // SAFETY: as above.
    unsafe { from.write(after) };
    Behind::PutOff
}

/// The engine ran the job it began at `began`, and `first` is the first of those that still wait (0: none).
///
/// # Safety
/// The engine's list of waiting jobs, under its lock.
pub(crate) unsafe fn ran(began: Instant, first: usize) {
    let (Some(&at), Some(most)) = (AT.get(), budget()) else { return };
    // SAFETY: the engine's number, in its image ([`install`]).
    let frame = unsafe { AtomicU32::from_ptr(at as *mut u32) }.load(Relaxed);
    let time = began.elapsed();
    COUNTS[0].fetch_add(1, Relaxed);
    COUNTS[1].fetch_add(time.as_micros() as u64, Relaxed);
    if SPENT.add(frame, time) < most || tequila_input::on_loading_screen() {
        return;
    }
    // SAFETY: by the caller.
    match unsafe { put_off(first, frame) } {
        Behind::Nothing => 0,
        Behind::PutOff => COUNTS[2].fetch_add(1, Relaxed),
        Behind::Full => COUNTS[3].fetch_add(1, Relaxed),
    };
}

/// The log's line of what was counted since the last. None where nothing ran.
pub(super) fn line() -> Option<String> {
    let [jobs, time, put_off, full] = COUNTS.each_ref().map(|c| c.swap(0, Relaxed));
    (jobs > 0).then(|| {
        let ms = time as f64 / 1e3;
        format!("texture budget: {jobs} jobs, {ms:.2} ms in all; {put_off} times the next was left to the next frame, {full} times too many waited for that")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// A job of the engine's, as far as it matters here.
    #[repr(C)]
    struct Job {
        next: usize,
        rest: [u64; 16],
        from: u32,
        number: u32,
    }

    const _: () = assert!(std::mem::offset_of!(Job, next) == NEXT && std::mem::offset_of!(Job, from) == FROM);

    /// A list of them, for as long as the tests run: they are written to as the engine's are.
    fn jobs(from: &[u32]) -> Vec<*mut Job> {
        let all: Vec<_> = (0..).zip(from).map(|(number, &from)| Box::into_raw(Box::new(Job { next: 0, rest: [0; 16], from, number }))).collect();
        for two in all.windows(2) {
            // SAFETY: made above.
            unsafe { (*two[0]).next = two[1] as usize };
        }
        all
    }

    fn from(job: *mut Job) -> u32 {
        // SAFETY: one of [`jobs`].
        unsafe { (*job).from }
    }

    /// The engine's function, each job `each` long: which ran in `frame`.
    fn drain(waiting: &mut usize, spent: &Spent, frame: u32, all: bool, each: Duration) -> Vec<u32> {
        let mut ran = Vec::new();
        while *waiting != 0 {
            let job = *waiting as *mut Job;
            if !all && frame < from(job) {
                break;
            }
            // SAFETY: one of [`jobs`].
            unsafe {
                *waiting = (*job).next;
                ran.push((*job).number);
                if spent.add(frame, each) >= USUAL {
                    put_off(*waiting, frame);
                }
            }
        }
        ran
    }

    #[test]
    fn one_millisecond_unless_it_says_otherwise() {
        assert_eq!([None, Some("x"), Some("-1"), Some("nan"), Some("5000")].map(budget_of), [Some(MS); 5]);
        assert_eq!([Some("0"), Some(" 0.0 ")].map(budget_of), [None; 2]);
        assert_eq!([Some("2"), Some("0.5")].map(budget_of), [Some(2 * MS), Some(MS / 2)]);
    }

    #[test]
    fn a_frame_spends_anew() {
        let spent = Spent::new();
        assert_eq!([(7, 4), (7, 5), (8, 1), (8, 1)].map(|(frame, tenths)| spent.add(frame, tenths * MS / 10)), [4, 9, 1, 2].map(|t| t * MS / 10));
    }

    #[test]
    fn a_burst_is_spread_over_frames_in_its_order() {
        let all = jobs(&[5, 0, 5, 5, 6]);
        let (mut waiting, spent) = (all[0] as usize, Spent::new());
        let ran: Vec<_> = (5..9).map(|frame| drain(&mut waiting, &spent, frame, false, MS * 6 / 10)).collect();
        assert_eq!(ran, [vec![0, 1], vec![2, 3], vec![4], vec![]]);
    }

    #[test]
    fn a_job_longer_than_the_budget_still_runs_each_frame() {
        let all = jobs(&[1; 4]);
        let (mut waiting, spent) = (all[0] as usize, Spent::new());
        assert_eq!((1..6).map(|frame| drain(&mut waiting, &spent, frame, false, 20 * MS).len()).collect::<Vec<_>>(), [1, 1, 1, 1, 0]);
    }

    #[test]
    fn short_jobs_all_run_in_their_frame() {
        let all = jobs(&[1; 6]);
        let mut waiting = all[0] as usize;
        assert_eq!(drain(&mut waiting, &Spent::new(), 1, false, MS / 10).len(), 6);
    }

    #[test]
    fn when_the_engine_wants_all_of_them_it_gets_them() {
        let all = jobs(&[1, 1, 9, 1]);
        let (mut waiting, spent) = (all[0] as usize, Spent::new());
        assert_eq!(drain(&mut waiting, &spent, 1, false, 2 * MS), [0]);
        assert_eq!(from(all[1]), 2, "put off");
        // In the same frame.
        assert_eq!(drain(&mut waiting, &spent, 1, true, 2 * MS), [1, 2, 3]);
        assert_eq!(waiting, 0);
    }

    #[test]
    fn a_long_line_is_not_made_longer() {
        let all = jobs(&[3; FULL]);
        let of = |i: usize| all[i] as usize;
        // SAFETY: lists of the test's.
        unsafe {
            assert_eq!(put_off(of(0), 3), Behind::Full);
            assert!(all.iter().all(|&job| from(job) == 3));
            assert_eq!(put_off(of(1), 3), Behind::PutOff);
            assert_eq!((from(all[1]), from(all[2])), (4, 3));
            // What waits already, no job at all, and the end of all numbers.
            assert!([put_off(of(1), 3), put_off(0, 3), put_off(of(2), u32::MAX)].iter().all(|b| *b == Behind::Nothing));
        }
    }

    #[test]
    fn the_code_names_the_number_and_the_field_used_here() {
        let word = |at: usize| i32::from_le_bytes(LOOK.1[at..at + 4].try_into().unwrap());
        assert_eq!((LOOK.0 + 13).wrapping_add_signed(word(9) as isize), FRAME);
        assert_eq!(word(15) as usize, FROM);
        assert_eq!(i32::from_le_bytes(ANEW.1[2..].try_into().unwrap()) as usize, FROM);
    }

    #[test]
    #[ignore = "needs the retail image (TEQUILA_TEST_PROGRAM), no title code is run"]
    fn retail_code_is_what_is_written_here() {
        let base = crate::engine::program_tests::lay_out().base;
        // SAFETY: a copy of the image of the test's own.
        unsafe {
            assert_eq!(known(base), Ok(()));
            for (at, old) in [(LOOK.0 + 7, &LOOK.1[7..9]), (ANEW.0, &ANEW.1[..2])] {
                larp_loader::patch(base + at, old, &[0x90; 2]).unwrap();
                assert!(known(base).is_err_and(|found| found == LOOK.0 || found == ANEW.0));
                larp_loader::patch(base + at, &[0x90; 2], old).unwrap();
            }
            assert_eq!(known(base), Ok(()));
        }
    }
}
