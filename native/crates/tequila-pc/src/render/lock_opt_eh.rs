//! Keep the recording thread's context lookups local, following EngineHook's
//! draw_list::index. Tequila hands us the context itself. No title TLS offsets
//! or mutable list tokens are needed to identify it. LARP_PC_LOCK_OPT_EH=0
//! restores last-context-only lookup and heap staging on hook flushes.
use std::cell::Cell;
use std::sync::OnceLock;

use super::{Context, Contexts, Said, block, get, registered};

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::render::dlss_inputs::says("LARP_PC_LOCK_OPT_EH"))
}

// A worker switches between graphics, async compute and borrowed contexts.
// Keep the keys here too so a miss needn't read other recorders' cache lines.
// The usual set fits even if a worker visits all the contexts of a frame.
const SLOTS: usize = 16;
type Entry = (usize, &'static Context);
thread_local! {
    static LAST: Cell<Option<&'static Context>> = const { Cell::new(None) };
    static RECENT: [Cell<Option<Entry>>; SLOTS] = const { [const { Cell::new(None) }; SLOTS] };
    static NEXT: Cell<usize> = const { Cell::new(0) };
}

#[inline]
pub(super) fn context(contexts: &Contexts, ctx: usize) -> Option<&'static Context> {
    lookup(contexts, ctx, enabled)
}

#[inline]
fn lookup(
    contexts: &Contexts,
    ctx: usize,
    optimize: impl FnOnce() -> bool,
) -> Option<&'static Context> {
    if let Some(c) = LAST.get()
        && c.ctx == ctx
    {
        return Some(c);
    }
    if ctx == 0 {
        return None;
    }
    let c = if optimize() {
        switched(contexts, ctx)
    } else {
        registered(contexts, ctx)
    };
    LAST.set(Some(c));
    Some(c)
}

#[inline(never)]
fn switched(contexts: &Contexts, ctx: usize) -> &'static Context {
    // STATE is installed once and its map never removes a Context. A hit
    // conveys no ownership: the engine still serializes handoff, and with()
    // still checks busy. Only the registry can create a context on a miss.
    RECENT.with(|recent| {
        for slot in recent {
            let Some((key, c)) = slot.get() else { break };
            if key == ctx {
                return c;
            }
        }
        let c = registered(contexts, ctx);
        let next = NEXT.get();
        recent[next].set(Some((ctx, c)));
        NEXT.set((next + 1) % SLOTS);
        c
    })
}

// Only the hook that flushes while a recorder can be busy needs staging.
// The recorder itself already appends to its reusable barrier storage.
pub(super) const INLINE: usize = 8;

/// Specialize recorder::waiting for one small texture or memory group.
/// On a miss leave the block untouched for the general decoder.
///
/// # Safety
/// As for waiting, with exactly one group in the calling thread's block.
pub(super) unsafe fn take_group(b: usize, batch: &mut [Said; INLINE]) -> Option<&[Said]> {
    let group = b + block::GROUPS;
    // SAFETY: same header, strides, fields and counter reset as recorder::append_waiting.
    unsafe {
        let (kind, count, records) = (
            get::<u32>(group),
            get::<u32>(group + 4),
            get::<usize>(group + 8),
        );
        let stride = match kind {
            1 if records != 0 => 64,
            2 if records != 0 => 40,
            _ => return None,
        };
        let said = batch.get_mut(..count as usize)?;
        for (i, slot) in said.iter_mut().enumerate() {
            let record = records + stride * i;
            let (sync, access) = (get(record), get(record + 8));
            *slot = if kind == 2 {
                Said::Memory { sync, access }
            } else {
                Said::Texture {
                    sync,
                    access,
                    layouts: get(record + 16),
                    object: get(record + 24),
                    sub: get(record + 32),
                }
            };
        }
        ((b + block::GROUP_COUNT) as *mut [u64; 2]).write([0; 2]);
        ((b + block::GROUP_ROOM) as *mut u64).write(0);
        Some(said)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::recorder::waiting;
    use std::hint::black_box;
    use std::sync::Barrier;
    use std::thread;
    use std::time::Instant;

    #[test]
    fn concurrent_first_lookup_and_eviction_keep_one_context_per_address() {
        let all = Contexts::default();
        let start = Barrier::new(8);
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    start.wait();
                    assert!(context(&all, 0).is_none());
                    let first = context(&all, 1).unwrap();
                    for ctx in 2..=SLOTS + 3 {
                        let c = context(&all, ctx).unwrap();
                        assert_eq!(c.ctx, ctx);
                        assert!(std::ptr::eq(context(&all, ctx).unwrap(), c));
                    }
                    assert!(std::ptr::eq(context(&all, 1).unwrap(), first));
                    assert!(std::ptr::eq(all.read().unwrap()[&1], first));
                });
            }
        });
        assert_eq!(all.read().unwrap().len(), SLOTS + 3);
    }

    #[test]
    fn only_the_enabled_path_keeps_other_contexts_on_the_worker() {
        let all = Contexts::default();
        for ctx in [1, 2, 1, 3, 2, 1] {
            assert!(std::ptr::eq(
                context(&all, ctx).unwrap(),
                registered(&all, ctx)
            ));
        }
        assert_eq!(NEXT.get(), if enabled() { 3 } else { 0 });
        assert_eq!(
            enabled(),
            crate::render::dlss_inputs::says("LARP_PC_LOCK_OPT_EH")
        );
    }

    fn group(kind: u32, count: usize, records: usize) -> Vec<u64> {
        let mut words = vec![0; block::GROUP_ROOM / 8 + 1];
        words[block::GROUPS / 8] = u64::from(kind) | ((count as u64) << 32);
        words[block::GROUPS / 8 + 1] = records as u64;
        words[block::GROUP_COUNT / 8..].copy_from_slice(&[0xabcd_0000_0001, 27, 98]);
        words
    }

    #[test]
    fn inline_flush_matches_recorder_and_declines_without_consuming() {
        let records: [u64; (INLINE + 1) * 8] =
            std::array::from_fn(|i| (i as u64 + 7) * 0x1234_5678_9abc);
        for kind in [1, 2, 3] {
            for count in 0..=INLINE + 1 {
                for at in [0, records.as_ptr() as usize] {
                    let mut words = group(kind, count, at);
                    let mut reference = words.clone();
                    let mut batch = [Said::Everything; INLINE];
                    // SAFETY: one aligned group, with space for either stride or a null pointer.
                    let got = unsafe { take_group(words.as_mut_ptr() as usize, &mut batch) };
                    assert_eq!(got.is_some(), kind <= 2 && count <= INLINE && at != 0);
                    if let Some(said) = got {
                        // SAFETY: identical fresh block pointing at the same immutable records.
                        let expected = unsafe { waiting(reference.as_mut_ptr() as usize) };
                        assert_eq!(said, expected);
                    }
                    assert_eq!(words, reference);
                }
            }
        }
    }

    // Exclude worker creation, first registration and warmup. Alternate order
    // and report medians, without asserting a timing on a shared test machine.
    fn compare<F: FnMut()>(
        name: &str,
        workers: usize,
        runs: usize,
        make: impl Fn(usize, bool) -> F + Sync,
    ) {
        let mut samples = [[0.0; 5]; 2];
        for i in 0..5 {
            for fast in [i % 2 != 0, i % 2 == 0] {
                let ready = Barrier::new(workers + 1);
                let go = Barrier::new(workers + 1);
                let done = Barrier::new(workers + 1);
                let elapsed = thread::scope(|scope| {
                    for worker in 0..workers {
                        let (ready, go, done, make) = (&ready, &go, &done, &make);
                        scope.spawn(move || {
                            let mut run = make(worker, fast);
                            run();
                            ready.wait();
                            go.wait();
                            for _ in 0..runs {
                                run();
                            }
                            done.wait();
                        });
                    }
                    ready.wait();
                    let start = Instant::now();
                    go.wait();
                    done.wait();
                    start.elapsed()
                });
                samples[fast as usize][i] = elapsed.as_secs_f64() * 1e9 / (workers * runs) as f64;
            }
        }
        let [old, new] = samples.map(|mut s| {
            s.sort_by(f64::total_cmp);
            s[2]
        });
        eprintln!(
            "{name}, {workers} workers: {old:.2} -> {new:.2} ns/op ({:.2}x)",
            old / new
        );
    }

    #[test]
    #[ignore = "CPU contention microbenchmark, run optimized with --nocapture"]
    fn context_contention() {
        assert!(enabled());
        let all = Contexts::default();
        for workers in [1, 8] {
            for (name, period, runs) in [
                ("same context", 0, 2_000_000),
                ("switch every 256", 256, 2_000_000),
                ("switch every 32", 32, 1_000_000),
                ("alternate", 1, 200_000),
            ] {
                compare(name, workers, runs, |worker, fast| {
                    let all = &all;
                    let keys = [2 * worker + 1, 2 * worker + 2];
                    for key in keys {
                        black_box(context(all, key));
                    }
                    let mut i = 0usize;
                    move || {
                        let ctx = black_box(keys[usize::from(i & period != 0)]);
                        i += 1;
                        // Select the variant only on a switch. Both runs execute
                        // exactly the same last-context check on a hit.
                        let c = lookup(all, ctx, || black_box(fast) && enabled());
                        black_box(c);
                    }
                });
            }
        }
    }

    #[test]
    #[ignore = "CPU barrier staging microbenchmark, run optimized with --nocapture"]
    fn barrier_staging() {
        assert!(enabled());
        for (kind, count) in [(1, 1), (2, 4), (1, INLINE)] {
            compare(&format!("kind {kind} x {count}"), 8, 40_000, |_, fast| {
                let records = Box::new([17u64; INLINE * 8]);
                let mut words = group(kind, count, records.as_ptr() as usize);
                // Model the reusable destination of Inbox::put, excluding its common lock.
                let mut inbox = Vec::with_capacity(INLINE);
                move || {
                    black_box(&records);
                    words[block::GROUP_COUNT / 8] = 1;
                    let b = black_box(words.as_mut_ptr() as usize);
                    // SAFETY: one initialized group with its records kept alive above.
                    unsafe {
                        if fast && enabled() {
                            let mut batch = [Said::Everything; INLINE];
                            inbox.extend(take_group(b, &mut batch).unwrap().iter().copied());
                        } else {
                            inbox.extend(waiting(b));
                        }
                    }
                    black_box(&inbox);
                    inbox.clear();
                }
            });
        }
    }
}
