//! The title appends visible objects from multiple jobs without checking either array.
//! The next record would overwrite the free pointer, the next batch its count.
//! Adapted from LarpSandwich Native (MochaMishu), engine/visible.rs, after Darner,
//! VK (grosterr) and sanleesam, GPL-3.0-or-later.

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*};

use super::{image, patch_pair, title_code};

// Single record: push rsi, rdi, rbx / mov eax, 20h. Batch: same pushes / sub rsp, 20h.
const ONE: (usize, &[u8]) = (0x25E_6310, &[0x56, 0x57, 0x53, 0xB8, 0x20, 0, 0, 0]);
const MANY: (usize, &[u8]) = (0x4F2_AAD0, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20]);
const JOB_LIST: usize = 0x2_8578;
const BATCHES: usize = 0x93F_6820;
const COUNT: usize = 0x940_BFE0;
const RECORDS: usize = 0x940_BFF0;
const NEXT: usize = 0x957_F170;
const STRIDE: usize = 32;
const MAX_RECORDS: usize = (NEXT - RECORDS) / STRIDE;
const MAX_BATCHES: usize = (COUNT - BATCHES) / 16;
const JOB_CAPACITY: u32 = 320;

static BASE: AtomicUsize = AtomicUsize::new(0);
static ADD_ONE: AtomicUsize = AtomicUsize::new(0);
static ADD_MANY: AtomicUsize = AtomicUsize::new(0);
static PENDING: AtomicU64 = AtomicU64::new(0);

/// An invalid free pointer is never permission to append.
fn records(base: usize, next: usize) -> usize {
    let bytes = next.wrapping_sub(base + RECORDS);
    if bytes <= NEXT - RECORDS && bytes.is_multiple_of(STRIDE) {
        bytes / STRIDE
    } else {
        MAX_RECORDS
    }
}

fn used(base: usize, batch: bool) -> (usize, usize) {
    // SAFETY: aligned globals of the verified image. The title updates the
    // pointer with lock xadd and the count with lock inc.
    unsafe {
        let next = AtomicUsize::from_ptr((base + NEXT) as *mut usize).load(SeqCst);
        let count = if batch {
            AtomicU32::from_ptr((base + COUNT) as *mut u32).load(SeqCst)
        } else {
            0
        };
        (records(base, next), count as usize)
    }
}

/// Low 32 bits count records, high 32 bits batches. Publish both before reading
/// the title's counters. Earlier writers have either finished (already counted)
/// or are in the returned reservation total. During the handoff they can be in
/// both, so a frame at the limit can leave a few slots unused.
struct Reservation<'a> {
    pending: &'a AtomicU64,
    claim: u64,
    fit: u32,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        self.pending.fetch_sub(self.claim, SeqCst);
    }
}

fn reserve(
    pending: &AtomicU64,
    wanted: u32,
    batch: bool,
    used: impl FnOnce() -> (usize, usize),
) -> Reservation<'_> {
    // No job can supply more than 320 records. Bound even a malformed count
    // before adding it to the packed word. Hold the claim through the copy.
    let wanted = wanted.min(JOB_CAPACITY);
    let claim = u64::from(wanted) | (u64::from(batch) << 32);
    let others = pending.fetch_add(claim, SeqCst);
    let (records, batches) = used();
    let fit = if batch && batches + (others >> 32) as usize >= MAX_BATCHES {
        0
    } else {
        let free = MAX_RECORDS.saturating_sub(records + others as u32 as usize);
        wanted.min(free as u32)
    };
    Reservation {
        pending,
        claim,
        fit,
    }
}

fn omitted(n: u32) {
    static TIMES: AtomicU64 = AtomicU64::new(0);
    let times = TIMES.fetch_add(1, Relaxed).wrapping_add(1);
    if title_code::to_say(times) {
        tracing::warn!(
            omitted = n,
            times,
            "visible list at capacity, skipping excess objects for this frame"
        );
    }
}

extern "system" fn one(object: usize) -> usize {
    let base = BASE.load(Acquire);
    let room = reserve(&PENDING, 1, false, || used(base, false));
    if room.fit == 0 {
        drop(room);
        omitted(1);
        // Both retail callers ignore the return value.
        return 0;
    }
    // SAFETY: the original single-object entry, published before the detour.
    let add: extern "system" fn(usize) -> usize =
        unsafe { std::mem::transmute(ADD_ONE.load(Acquire)) };
    add(object)
}

extern "system" fn many(job: *const usize, batch: *mut u32) -> usize {
    // SAFETY: the original batch entry and the private batch on the caller's stack.
    let add: extern "system" fn(*const usize, *mut u32) -> usize =
        unsafe { std::mem::transmute(ADD_MANY.load(Acquire)) };
    let count = unsafe { batch.add(1) };
    let found = unsafe { count.read() };
    let base = BASE.load(Acquire);
    // SAFETY: as in the title, an empty batch never dereferences the job.
    // Other jobs point at a different list and must not use our limits.
    if found == 0 || unsafe { ((*job + JOB_LIST) as *const usize).read() } != base + NEXT {
        return add(job, batch);
    }
    let room = reserve(&PENDING, found, true, || used(base, true));
    let fit = room.fit;
    if fit < found {
        // SAFETY: the title uses this count for both the copy and the batch
        // descriptor. Zero follows its own empty-batch path.
        unsafe { count.write(fit) };
    }
    let result = add(job, batch);
    drop(room);
    if fit < found {
        omitted(found - fit);
    }
    result
}

/// # Safety
/// The verified retail image is mapped at base and no title thread runs yet.
pub(super) unsafe fn install(hash: &str, base: usize) -> Result<(), String> {
    if hash != image::BUILD || base == 0 || !super::enabled("LARP_PC_VISIBLE_GUARD") {
        return Ok(());
    }
    let hooks = [
        (one as *const () as usize, &ADD_ONE),
        (many as *const () as usize, &ADD_MANY),
    ];
    // SAFETY: both entries are checked before either is changed. The displaced
    // instructions have no relative operands. Roll back on a second failure.
    unsafe {
        patch_pair::apply(
            base,
            "visible object and batch bounds",
            [ONE, MANY],
            |i, at, old| {
                let (hook, original) = hooks[i];
                larp_loader::detour(at, old, &[], hook, original).map_err(|e| e.to_string())?;
                if i == 1 {
                    BASE.store(base, Release);
                }
                Ok(())
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_aligned_records_in_the_array_are_writable() {
        let base = 0x1_4000_0000;
        let start = base + RECORDS;
        assert_eq!((MAX_RECORDS, MAX_BATCHES), (47_500, 5_500));
        assert_eq!(records(base, start), 0);
        assert_eq!(records(base, base + NEXT - STRIDE), 47_499);
        for next in [
            0,
            start - STRIDE,
            start + 1,
            base + NEXT,
            base + NEXT + STRIDE,
            usize::MAX,
        ] {
            assert_eq!(records(base, next), MAX_RECORDS);
        }
    }

    #[test]
    fn reservations_cover_both_limits_and_release_every_claim() {
        let pending = AtomicU64::new(0);
        let take = |n, batch, r, b| reserve(&pending, n, batch, || (r, b));
        assert_eq!(take(320, true, 47_180, 0).fit, 320);
        assert_eq!(take(320, true, 47_181, 0).fit, 319);
        assert_eq!(take(u32::MAX, true, 0, 0).fit, 320);
        assert_eq!(take(1, true, 0, u32::MAX as usize).fit, 0);
        assert_eq!(take(1, false, 0, MAX_BATCHES).fit, 1);
        let a = take(320, true, 47_000, 5_498);
        let b = take(320, true, 47_000, 5_498);
        assert_eq!((a.fit, b.fit), (320, 180));
        assert_eq!(take(1, false, 47_000, 0).fit, 0);
        assert_eq!(take(1, true, 0, 5_498).fit, 0);
        drop((a, b));
        assert_eq!(pending.load(SeqCst), 0);
    }

    #[test]
    fn concurrent_singles_and_batches_never_overbook_either_array() {
        for (start, initial) in [(0, 0), (0, MAX_BATCHES - 4), (MAX_RECORDS - 1, 0)] {
            let pending = AtomicU64::new(0);
            let records = AtomicUsize::new(start);
            let batches = AtomicUsize::new(initial);
            let gate = std::sync::Barrier::new(8);
            std::thread::scope(|scope| {
                let (gate, pending, records, batches) = (&gate, &pending, &records, &batches);
                for id in 0..8 {
                    scope.spawn(move || {
                        gate.wait();
                        for i in 0..300 {
                            let batch = (i + id) % 3 != 0;
                            let n = if batch { 1 + (i * 37 + id) % 320 } else { 1 };
                            let room = reserve(pending, n, batch, || {
                                (records.load(SeqCst), batches.load(SeqCst))
                            });
                            if room.fit != 0 {
                                let n = room.fit as usize;
                                assert!(records.fetch_add(n, SeqCst) + n <= MAX_RECORDS);
                                if batch {
                                    assert!(batches.fetch_add(1, SeqCst) < MAX_BATCHES);
                                }
                            }
                        }
                    });
                }
            });
            assert_eq!(pending.load(SeqCst), 0);
            assert!(records.load(SeqCst) > start);
        }
    }

    #[test]
    fn a_mismatched_batch_entry_does_not_arm_the_single_writer() {
        let test = super::super::title_code::image::Image::new(&[]);
        test.write(ONE.0, ONE.1);
        test.write(MANY.0, &[0x90; 7]);
        // SAFETY: the test image holds both sites, and neither runs.
        unsafe { install(image::BUILD, test.base).unwrap() };
        assert_eq!(test.read(ONE.0, ONE.1.len()), ONE.1);
        assert_eq!(test.read(MANY.0, MANY.1.len()), [0x90; 7]);
    }

    #[test]
    #[ignore = "needs the retail image (TEQUILA_TEST_PROGRAM)"]
    fn retail_batch_stops_at_either_end_and_other_lists_pass_through() {
        let base = super::super::program_tests::lay_out().base;
        // SAFETY: isolated copy. No game threads are running.
        unsafe { install(image::BUILD, base).unwrap() };
        let on = super::super::enabled("LARP_PC_VISIBLE_GUARD");
        for (site, old) in [ONE, MANY] {
            assert_eq!(image::matches(base, site, old), !on);
        }
        if !on {
            return;
        }
        extern "C" fn copy(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
            // SAFETY: the test's batch and destination arrays are disjoint.
            unsafe { std::ptr::copy_nonoverlapping(from, to, n) };
            to
        }
        // SAFETY: provide the test copy's memcpy import. Stub the single
        // writer's tail call after the record is complete (return its address).
        let (single, batch) = unsafe {
            ((base + 0x679_4358) as *mut usize).write(copy as *const () as usize);
            larp_loader::patch(
                base + 0x4F2_AB60,
                &[0x41, 0x57, 0x41, 0x56],
                &[0x48, 0x89, 0xC8, 0xC3],
            )
            .unwrap();
            (
                std::mem::transmute::<usize, extern "system" fn(usize) -> usize>(base + ONE.0),
                std::mem::transmute::<usize, extern "system" fn(*const usize, *mut u32) -> usize>(
                    base + MANY.0,
                ),
            )
        };
        let mut lists = vec![0usize; JOB_LIST / 8 + 4];
        let list = &mut lists[JOB_LIST / 8..];
        list.copy_from_slice(&[base + NEXT, 0, base + BATCHES, base + COUNT]);
        let job = lists.as_ptr() as usize;
        let append = |n| {
            let mut data = [0x1234_5678u32; 4 + 320 * STRIDE / 4];
            data[1] = n;
            batch(&job, data.as_mut_ptr());
            data[1]
        };
        // SAFETY: all counters are aligned words in our private image.
        let next = unsafe { AtomicUsize::from_ptr((base + NEXT) as *mut usize) };
        let count = unsafe { AtomicU32::from_ptr((base + COUNT) as *mut u32) };
        next.store(base + NEXT - 300 * STRIDE, SeqCst);
        count.store(0, SeqCst);
        assert_eq!((append(320), append(1), append(0)), (300, 0, 0));
        assert_eq!(single(0), 0);
        assert_eq!(next.load(SeqCst), base + NEXT);
        assert_eq!(count.load(SeqCst), 1);
        next.store(base + RECORDS, SeqCst);
        count.store(MAX_BATCHES as u32 - 1, SeqCst);
        assert_eq!((append(320), append(1)), (320, 0));
        assert_eq!(next.load(SeqCst), base + RECORDS + 320 * STRIDE);
        assert_eq!(count.load(SeqCst), MAX_BATCHES as u32);

        // A single uses no descriptor. Give it the very last record, with
        // the object's model set to the title's "none" sentinel.
        let mut object = [0u32; 0xA8 / 4];
        object[0xA4 / 4] = 0x7FFE;
        next.store(base + NEXT - STRIDE, SeqCst);
        assert_eq!(single(object.as_mut_ptr() as usize), base + NEXT - STRIDE);
        assert_eq!(next.load(SeqCst), base + NEXT);
        assert_eq!(count.load(SeqCst), MAX_BATCHES as u32);

        // Race real batch copies, with separate input buffers per worker.
        // SAFETY: no worker has started. Clear the slots claimed above.
        unsafe { std::ptr::write_bytes((base + BATCHES) as *mut u8, 0, COUNT - BATCHES) };
        next.store(base + RECORDS, SeqCst);
        count.store(0, SeqCst);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    for _ in 0..100 {
                        append(100);
                    }
                });
            }
        });
        assert!(next.load(SeqCst) <= base + NEXT);
        // Any slots conservatively withheld during handoff remain usable.
        for _ in 0..MAX_RECORDS.div_ceil(320) {
            if append(320) == 0 {
                break;
            }
        }
        assert_eq!(next.load(SeqCst), base + NEXT);
        assert!(count.load(SeqCst) <= MAX_BATCHES as u32);

        // A different list has room even when the guarded one is full.
        let mut other = base + RECORDS;
        let mut other_count = count.load(SeqCst);
        let previous = other_count;
        lists[JOB_LIST / 8] = (&raw mut other) as usize;
        lists[JOB_LIST / 8 + 3] = (&raw mut other_count) as usize;
        let mut data = [0u32; 4 + 7 * STRIDE / 4];
        data[1] = 7;
        batch(&(lists.as_ptr() as usize), data.as_mut_ptr());
        assert_eq!(data[1], 7);
        assert_eq!(
            (other, other_count),
            (base + RECORDS + 7 * STRIDE, previous + 1)
        );
        assert_eq!(PENDING.load(SeqCst), 0);
    }
}
