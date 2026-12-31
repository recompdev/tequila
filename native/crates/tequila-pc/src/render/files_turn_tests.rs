//! Camera-reveal bursts on the software copy queue. Advance frames explicitly so
//! additional worker wakes and fence completions cannot grant another allowance.
//! Below them: drives that bring more than those allowances for seconds on end.

use super::super::files::{Files, Landing};
use super::super::files_tiles::tests::{described, painted};
use super::super::handles::{Content, Kind, Range};
use super::super::testgpu::Gpu;
use super::*;

/// (The budgets alone: however long the software device takes, nothing is let go for having waited. An upgrade goes into its first view's own list.)
fn card_for(gpu: &Gpu, smooth: bool, budget: Duration) -> Arc<Card> {
    card_apart(gpu, smooth, budget, false)
}

fn card_apart(gpu: &Gpu, smooth: bool, budget: Duration, apart: bool) -> Arc<Card> {
    Card::with(&gpu.device, Options {
        apart,
        turn_smooth: smooth, held_most: None, new_budget: Some(budget), in_world_override: Some(true),
        queue: true, opt2: true, skip_empty: true, batch: true, stutter_guard: true,
        ..Options::new()
    }).unwrap()
}

/// First view, then a new top mip retaining the old mip. The worker must see both
/// in that order, even when one list is cut short between the two.
fn pairs(card: &Arc<Card>, count: u64) -> Vec<Arc<Tex>> {
    let key = described(3, 64, 64, 1, 2, 28);
    let layout = tiles::layout(&key).unwrap();
    let (bytes, _) = painted(&layout, 71);
    let read = Read { bytes: &bytes, offset: 0, image: &layout, shift: 0 };
    (1..=count).map(|handle| {
        let old = Tex::new(card, &key, &layout, 1);
        let new = Tex::new(card, &key, &layout, 0);
        let kept = Card::common(&old, &new, 1, 0).unwrap();
        let send = |into: &Arc<Tex>, level, kept| {
            let upload = card.lay(into, &read, &[(level, 0)]).unwrap().0;
            card.send(Job { handle, into: into.clone(), uploads: vec![upload], kept, since: Instant::now() });
        };
        send(&old, 1, None);
        send(&new, 0, Some((old, vec![kept])));
        new
    }).collect()
}

fn check_image(card: &Card, tex: &Tex) {
    let layout = tiles::layout(&described(3, 64, 64, 1, 2, 28)).unwrap();
    let (_, expected) = painted(&layout, 71);
    for level in [0, 1] {
        assert_eq!(card.read(tex, &layout, level).unwrap(), expected[&(level, 0)]);
    }
}

fn drain_frame(worker: &mut Worker, card: &Card, order: &mut Vec<(u64, bool)>) {
    let mut record = |d| {
        let Done::Filled(j) = d else { panic!("unexpected upload result") };
        order.push((j.handle, j.kept.is_some()));
    };
    worker.turn(card, &mut record);
    worker.land(card, u64::MAX, &mut record);
}

#[test]
fn mixed_burst_shares_the_count_across_lists_and_wakes_and_rolls_back() {
    let Some(gpu) = upload_test_gpu() else { return };
    const PAIRS: usize = 384;
    // The long budget isolates the count limit from the speed of the host.
    let long = Duration::from_secs(60);
    let normal = Duration::from_millis(NEW_A_FRAME_MS);
    for (smooth, budget) in [(false, long), (true, long), (true, normal), (false, normal)] {
        let card = card_for(&gpu, smooth, budget);
        let textures = pairs(&card, PAIRS as u64);
        let (mut worker, mut order) = (Worker::default(), Vec::new());
        let mut counts = Vec::new();
        let mut times = Vec::new();
        while !worker.idle(&card) {
            card.begins();
            let before = order.len();
            let began = Instant::now();
            drain_frame(&mut worker, &card, &mut order);
            times.push(began.elapsed());
            let count = order.len() - before;
            assert!(count > 0 && (!smooth || count <= UPLOADS_A_FRAME));
            counts.push(count);
            drain_frame(&mut worker, &card, &mut order);
            assert_eq!(order.len(), before + count, "a wake refilled the same frame");
        }
        let lists = card.counts.lists.load(Relaxed);
        println!("smooth={smooth}, budget={budget:?}, uploads per frame {counts:?}, {lists} lists, WARP turns including fence {times:?}");
        let limit = if smooth { UPLOADS_A_FRAME } else { 2 * PAIRS };
        if budget == long {
            assert_eq!(counts, vec![limit; 2 * PAIRS / limit]);
            assert_eq!(lists as usize, (2 * PAIRS).div_ceil(UPLOADS_PER_LIST));
        }
        assert_eq!(card.counts.made.load(Relaxed), 2 * PAIRS as u64);
        assert_eq!(card.counts.parts_kept.load(Relaxed), PAIRS as u64);
        let mut seen = vec![0; PAIRS];
        for (handle, upgrade) in order {
            let n = &mut seen[handle as usize - 1];
            assert_eq!(*n, usize::from(upgrade));
            *n += 1;
        }
        assert_eq!(seen, vec![2; PAIRS]);
        for i in [0, UPLOADS_PER_LIST - 1, UPLOADS_A_FRAME, PAIRS - 1] {
            check_image(&card, &textures[i]);
        }
    }
    assert!(gpu.complaints().is_empty());
}

#[test]
fn small_mips_with_no_new_rows_still_cost_creations_and_cache_hits_do_not() {
    let mut pace = Pace { smooth: true, new_budget: Some(Duration::from_millis(4)), ..Pace::default() };
    let now = Instant::now();
    pace.turn(1, now);
    for n in 0..UPLOADS_A_FRAME {
        let mut batch = Batch::default();
        assert!(batch.pick_job(&mut pace, n as u64, true, false, 0));
        pace.record_new(Duration::from_micros(5), 1);
    }
    for i in 0..4096 {
        let mut batch = Batch::default();
        pace.turn(1, now + Duration::from_millis(10));
        assert!(!batch.pick_job(&mut pace, i, i % 2 == 0, false, 0));
        assert!(!batch.pick_job(&mut pace, i, false, true, 0), "hit overtook its handle");
        assert!(batch.pick_job(&mut pace, i + 1, false, true, 0));
    }
    pace.turn(1, now + FRAME_MOST);
    assert_eq!(pace.room(), UPLOADS_PER_LIST);
    pace.record_new(Duration::from_millis(4), 1);
    assert!(pace.new_full());
    pace.turn(2, now + FRAME_MOST);
    assert!(!pace.new_full());
}

#[test]
fn first_views_ahead_of_tiny_mips_and_list_top_ups_share_the_remaining_count() {
    let Some(gpu) = upload_test_gpu() else { return };
    let card = card_for(&gpu, true, Duration::from_millis(4));
    let n = UPLOADS_PER_LIST as u64;
    let _textures = pairs(&card, n + 2);
    // Selection only. Model the first n coarse views already sent, leaving just
    // one MiB of upgrades in front of two first views, below the byte threshold.
    lock(&card.pending).jobs.retain(|j| j.handle > n || j.kept.is_some());
    let mut pace = Pace::default();
    pace.turn(0, Instant::now());
    pace.record_new(Duration::ZERO, UPLOADS_A_FRAME - 1);
    let first = card.ahead(&mut pace);
    assert_eq!(first.iter().map(|j| j.handle).collect::<Vec<_>>(), [n + 1]);
    pace.record_new(Duration::ZERO, 1);
    assert!(card.ahead(&mut pace).is_empty() && card.next(&mut pace).is_empty());

    card.begins();
    assert!(card.ahead(&mut pace).is_empty(), "first views took two consecutive turns");
    // Account for the first upgrade as already recorded, as top_up sees it.
    let mut upgrades = vec![lock(&card.pending).jobs.pop_front().unwrap()];
    pace.spent = upgrades[0].bytes();
    pace.record_new(Duration::ZERO, UPLOADS_A_FRAME - 1);
    // An upgrade list with room for eight jobs but only one slot left this frame.
    card.top_up(&mut pace, &mut upgrades);
    assert_eq!(upgrades.iter().map(|j| j.handle).collect::<Vec<_>>(), [1, 2]);
    pace.record_new(Duration::ZERO, 1);
    card.top_up(&mut pace, &mut upgrades);
    assert_eq!(upgrades.len(), 2);
    lock(&card.pending).jobs.clear();
}

#[test]
fn a_hit_with_empty_list_skipping_off_never_creates_its_own_destination() {
    let Some(gpu) = upload_test_gpu() else { return };
    let card = Card::with(&gpu.device, Options {
        turn_smooth: true, held_most: None, new_budget: Some(Duration::from_millis(4)), in_world_override: Some(true),
        skip_empty: false, queue: false, ..Options::new()
    }).unwrap();
    let textures = pairs(&card, 2);
    card.send(Job { handle: 3, into: textures[1].clone(), uploads: Vec::new(), kept: None, since: Instant::now() });
    let (mut worker, mut order) = (Worker::default(), Vec::new());
    worker.pace.turn(0, Instant::now());
    worker.pace.record_new(Duration::ZERO, UPLOADS_A_FRAME);
    drain_frame(&mut worker, &card, &mut order);
    assert!(order.is_empty() && textures[1].allocated().is_none());
    let _hurry = card.hurry(3);
    drain_frame(&mut worker, &card, &mut order);
    assert_eq!(order, [(2, false), (2, true), (3, false)]);
    assert_eq!(card.counts.made.load(Relaxed), 2);
    check_image(&card, &textures[1]);
    lock(&card.pending).jobs.clear();
}

#[test]
fn a_frame_start_during_selection_requeues_the_entire_unrecorded_prefix() {
    let Some(gpu) = upload_test_gpu() else { return };
    let card = card_for(&gpu, true, Duration::from_secs(60));
    let textures = pairs(&card, 3);
    let mut worker = Worker::default();
    let list = card.next(&mut worker.pace);
    assert_eq!(list.len(), 6);
    card.begins();
    worker.upload(&card, list, &mut |_| panic!("unrecorded upload published"));
    assert_eq!(card.counts.made.load(Relaxed), 0);
    assert_eq!(worker.pace.spent, 0);
    let mut order = Vec::new();
    drain_frame(&mut worker, &card, &mut order);
    assert_eq!(order, [(1, false), (1, true), (2, false), (2, true), (3, false), (3, true)]);
    check_image(&card, &textures[2]);
}

#[test]
fn deadline_stops_inside_a_list_and_refunds_only_the_unrecorded_mips() {
    let Some(gpu) = upload_test_gpu() else { return };
    // One WARP creation takes longer than a nanosecond, even for a tiny texture.
    let card = card_for(&gpu, true, Duration::from_nanos(1));
    let textures = pairs(&card, 3);
    let (mut worker, mut order) = (Worker::default(), Vec::new());
    for n in 0..6 {
        card.begins();
        drain_frame(&mut worker, &card, &mut order);
        assert_eq!(order.len(), n + 1);
        assert_eq!(order[n], (1 + n as u64 / 2, n % 2 == 1));
        assert_eq!(worker.pace.new_made, 1);
        assert_eq!(worker.pace.spent, if n % 2 == 0 { 0 } else { 64 * 64 * 4 });
        assert_eq!(lock(&card.pending).jobs.len(), 5 - n);
        assert_eq!(card.counts.made.load(Relaxed), n as u64 + 1);
    }
    assert!(worker.idle(&card));
    for t in textures {
        check_image(&card, &t);
    }
}

/// With lists apart an upgrade is in the list after its first view's. A list the budget ends must not let the next one overtake what went back.
#[test]
fn a_list_cut_short_keeps_the_lists_after_it_behind_what_went_back() {
    let Some(gpu) = upload_test_gpu() else { return };
    for frame_begins in [false, true] {
        let card = card_apart(&gpu, true, if frame_begins { Duration::from_secs(60) } else { Duration::from_nanos(1) }, true);
        let textures = pairs(&card, 3);
        let (mut worker, mut order) = (Worker::default(), Vec::new());
        if frame_begins {
            let list = card.next(&mut worker.pace);
            assert_eq!(list.len(), 6);
            card.begins();
            worker.upload(&card, list, &mut |_| panic!("unrecorded upload published"));
            assert_eq!((card.counts.made.load(Relaxed), worker.pace.spent, lock(&card.pending).jobs.len()), (0, 0, 6));
            drain_frame(&mut worker, &card, &mut order);
        } else {
            for n in 0..6 {
                card.begins();
                drain_frame(&mut worker, &card, &mut order);
                assert_eq!((order.len(), lock(&card.pending).jobs.len()), (n + 1, 5 - n));
                assert_eq!(worker.pace.spent, if order[n].1 { 64 * 64 * 4 } else { 0 });
            }
        }
        assert_eq!(order, [(1, false), (2, false), (3, false), (1, true), (2, true), (3, true)]);
        assert!(worker.idle(&card));
        for t in textures {
            check_image(&card, &t);
        }
    }
    assert!(gpu.complaints().is_empty());
}

#[test]
fn a_waiter_behind_a_burst_brings_its_producer_and_cached_mip_immediately() {
    let Some(gpu) = upload_test_gpu() else { return };
    // The late waiter follows LarpSandwich Native's burst test (MochaMishu, GPL-3.0-or-later).
    for spent in [false, true] {
        let card = card_for(&gpu, true, Duration::from_millis(4));
        let textures = pairs(&card, 512);
        let hit = |handle, n: usize| Job {
            handle, into: textures[n - 1].clone(), uploads: Vec::new(), kept: None, since: Instant::now(),
        };
        card.send(hit(513, 512));
        card.send(hit(514, 511));
        let mut worker = Worker::default();
        worker.pace.turn(0, Instant::now());
        if spent {
            worker.pace.spent = FINER_A_FRAME;
            worker.pace.record_new(Duration::from_millis(4), UPLOADS_A_FRAME);
        }
        let start = Instant::now();
        let hurry = card.hurry(513);
        assert!(card.ahead(&mut worker.pace).is_empty());
        let urgent = card.next(&mut worker.pace);
        assert_eq!(urgent.iter().map(|j| j.handle).collect::<Vec<_>>(), [512, 512, 513]);
        let mut order = Vec::new();
        let mut publish = |d| {
            let Done::Filled(j) = d else { panic!("unexpected upload result") };
            order.push(j.handle);
        };
        worker.upload(&card, urgent, &mut publish);
        worker.land(&card, u64::MAX, &mut publish);
        drop(hurry);
        println!("spent={spent}, waiter through fence {:?}, creations {}", start.elapsed(), card.counts.made.load(Relaxed));
        assert_eq!(order, [512, 512, 513]);
        assert_eq!(card.counts.made.load(Relaxed), 2);
        assert_eq!(lock(&card.pending).jobs.len(), 1023);
        check_image(&card, &textures[511]);
        if spent {
            assert!(card.next(&mut worker.pace).is_empty(), "unfilled cache hit escaped");
            card.send(hit(515, 512));
            assert_eq!(card.next(&mut worker.pace).iter().map(|j| j.handle).collect::<Vec<_>>(), [515]);
        }
        lock(&card.pending).jobs.clear();
    }
}

// ---- Drives.

/// What a player's `launcher.log` says of v1.0.0 while driving fast (RTX 4070 SUPER, 5800X3D): a texture takes 20 us to make and has 68 KiB of rows,
/// a frame takes 28 to 35 ms, and once the room for rows is taken a frame waits for up to seven textures in vain, 50 ms each.
const ROWS: u64 = 68 << 10;
const POOL: u64 = CHUNKS as u64 * CHUNK;
const VIEWS_WAIT: Duration = Duration::from_millis(250);
const SLICE: Duration = Duration::from_millis(5);

struct Pc {
    frame: Duration,
    make: Duration,
}
const FAST: Pc = Pc { frame: Duration::from_millis(28), make: Duration::from_micros(20) };
const SLOW: Pc = Pc { frame: Duration::from_millis(50), make: Duration::from_micros(60) };
/// Barriers and copies of one, beside its making.
const COPIES: Duration = Duration::from_micros(10);

/// Textures a second: a stretch of city goes by, then less for a while. 2,900 on average, as in the log's worst parts.
fn demand(since: Duration) -> f64 {
    if since.as_millis() % 8000 < 2000 { 7000.0 } else { 1500.0 }
}

#[derive(Debug, Default)]
struct Drive {
    frames: usize,
    sent: usize,
    /// The most jobs that were left when the worker had nothing to do any more, and in how many frames there were more than 32.
    deepest: usize,
    behind: usize,
    /// Frames in which whoever brings textures found no room for rows, and the longest frame.
    starved: usize,
    longest: Duration,
    /// The longest from a job's coming to its recording, and how many that a frame waited for were not in the next lists.
    held: Duration,
    waiters_held: usize,
}

/// As [`fill`] records a list, by the clock of the test: whole jobs, and what is one too many goes back to where it was.
fn recorded(card: &Card, pace: &mut Pace, mut list: Vec<Job>, make: Duration, clock: &Mutex<Instant>, mut each: impl FnMut(&Job, Instant)) {
    let (mut spent, mut made, mut took, mut through) = (Duration::ZERO, 0, Duration::ZERO, list.len());
    for (i, j) in list.iter().enumerate().filter(|(_, j)| !j.cache_hit()) {
        if pace.smooth && pace.relief.is_none() && !pace.hurried.contains(&j.handle) && made > 0 && pace.full_after(spent, made) {
            through = i;
            break;
        }
        took += make + COPIES;
        if pace.smooth {
            (spent, made) = (took, made + 1);
        } else if j.kept.is_none() {
            (spent, made) = (spent + make, made + 1);
        }
        if j.kept.is_some() {
            pace.mip_due = false;
        }
    }
    pace.record_new(spent, made);
    for j in list.drain(through..).rev() {
        pace.spent = pace.spent.saturating_sub(if j.kept.is_some() { j.bytes() } else { 0 });
        lock(&card.pending).jobs.push_front(j);
    }
    *lock(clock) += took;
    let now = *lock(clock);
    list.iter().for_each(|j| each(j, now));
}

/// Drives for so long with the real queue, budgets and selection. The card, the frames and the threads that bring textures are the log's figures.
fn drive(gpu: &Gpu, (turn_smooth, held_most): (bool, Option<Duration>), pc: &Pc, long: Duration) -> Drive {
    let clock = Arc::new(Mutex::new(Instant::now()));
    let card = Card::with(&gpu.device, Options {
        turn_smooth, held_most, clock: Some(clock.clone()), new_budget: Some(Duration::from_millis(NEW_A_FRAME_MS)), in_world_override: Some(true),
        queue: true, opt2: true, skip_empty: true, batch: true, stutter_guard: true,
        ..Options::new()
    }).unwrap();
    let key = described(3, 64, 64, 1, 1, 28);
    let layout = tiles::layout(&key).unwrap();
    let into_tex = Tex::new(&card, &key, &layout, 0);
    let hit_tex = Tex::new(&card, &key, &layout, 0);
    let kept_tex = Tex::new(&card, &key, &layout, 0);
    let chunk = card.room(16, true).unwrap().0;
    let now = || *lock(&clock);
    let (start, mut d, mut pace) = (now(), Drive::default(), Pace::default());
    let (mut due, mut rows, mut last, mut ahead) = (0.0, 0u64, 0u64, true);
    while now() - start < long {
        card.begins();
        let (frame, mut waited, mut starved) = (now(), Duration::ZERO, false);
        while now() - frame < pc.frame + waited {
            let slice = now();
            due = f64::min(due + demand(slice - start) * SLICE.as_secs_f64(), 4000.0);
            while due >= 1.0 && rows < POOL {
                last += 1;
                // (As in the log: a quarter are answered from the card, and of the others one in six is a change of levels.)
                let (hit, finer) = (last % 4 == 0, last % 6 == 1);
                let uploads = if hit { Vec::new() } else { vec![Upload { chunk: chunk.clone(), parts: Vec::new(), bytes: ROWS }] };
                rows += if hit { 0 } else { ROWS };
                due -= if hit { 0.0 } else { 1.0 };
                let kept = (finer && !hit).then(|| (kept_tex.clone(), Vec::new()));
                card.send(Job { handle: last, into: if hit { hit_tex.clone() } else { into_tex.clone() }, uploads, kept, since: slice });
            }
            // Whoever brings the next one sleeps in `Card::room`, and with it what a view waits for: nothing of that is in the queue yet.
            let full = (rows >= POOL).then(|| card.starves());
            // One that came just now, behind all the others, is waited for.
            let waiter = (full.is_none() && last > 0).then(|| (last, card.hurry(last)));
            let mut lists = 0;
            while now() < slice + SLICE {
                let mut list = if ahead { card.ahead(&mut pace) } else { Vec::new() };
                ahead = list.is_empty();
                if ahead {
                    list = card.next(&mut pace);
                }
                if list.is_empty() {
                    break;
                }
                recorded(&card, &mut pace, list, pc.make, &clock, |j, at| {
                    rows -= j.bytes();
                    d.sent += 1;
                    d.held = d.held.max(at - j.since);
                });
                lists += 1;
                if lists == 2 && let Some((handle, _)) = &waiter {
                    d.waiters_held += lock(&card.pending).jobs.iter().filter(|j| j.handle == *handle).count();
                }
            }
            drop(waiter);
            if full.is_some() {
                starved = true;
                waited = (waited + SLICE).min(VIEWS_WAIT);
            }
            let mut clock = lock(&clock);
            *clock = (*clock).max(slice + SLICE);
        }
        let left = lock(&card.pending).jobs.len();
        d.frames += 1;
        d.deepest = d.deepest.max(left);
        d.behind += usize::from(left > 32);
        d.starved += usize::from(starved);
        d.longest = d.longest.max(now() - frame);
    }
    lock(&card.pending).jobs.clear();
    d
}

#[test]
fn turn_smooth_has_three_states() {
    for unset in [None, Some(""), Some("  ")] {
        assert_eq!(parse_turn_smooth(unset), (false, Some(HELD_MOST)));
    }
    for off in ["0", "off", " OFF ", "false", "no"] {
        assert_eq!(parse_turn_smooth(Some(off)), (false, None), "{off}");
    }
    for on in ["1", "on", "yes"] {
        assert_eq!(parse_turn_smooth(Some(on)), (true, Some(HELD_MOST)), "{on}");
    }
}

/// v1.0.0 as it was shipped: with these figures alone the queue grows to what the room for rows holds (3,802 in the log), and frames take a quarter of
/// a second. Without this the next test would show nothing.
#[test]
fn a_drive_overruns_budgets_that_only_frames_renew() {
    let Some(gpu) = upload_test_gpu() else { return };
    let long = Duration::from_secs(24);
    let card = |pc: &Pc, smooth: bool| {
        // (`1` without the end to waiting is what v1.0.0 did by itself.)
        let shipped = drive(&gpu, (smooth, None), pc, long);
        println!("smooth={smooth}, held for as long as it takes, {:?} a frame: {shipped:?}", pc.frame);
        shipped
    };
    let shipped = card(&FAST, true);
    assert!(shipped.deepest > 3000 && shipped.starved > 20 && shipped.longest >= Duration::from_millis(250), "{shipped:?}");
    // RC2's own budget is enough on this PC. It has the same end on one that is slower.
    let rc2 = card(&FAST, false);
    assert_eq!(rc2.starved, 0, "{rc2:?}");
    let slow = card(&SLOW, false);
    assert!(slow.deepest > 3000 && slow.starved > 20, "{slow:?}");
}

#[test]
fn a_drive_never_builds_a_queue_or_takes_the_room_for_rows() {
    let Some(gpu) = upload_test_gpu() else { return };
    for (pc, turn_smooth) in [(&FAST, None), (&FAST, Some("1")), (&SLOW, None), (&SLOW, Some("1"))] {
        let d = drive(&gpu, parse_turn_smooth(turn_smooth), pc, Duration::from_secs(60));
        println!("LARP_PC_TURN_SMOOTH={turn_smooth:?}, {:?} a frame: {d:?}", pc.frame);
        assert!(d.sent > 150_000 && d.frames > 1000);
        assert_eq!((d.starved, d.waiters_held), (0, 0), "{d:?}");
        assert!(d.longest <= pc.frame + 2 * SLICE, "{d:?}");
        // What comes at the most until nothing is held any longer, and in the frame it takes to see that.
        let most = 7000.0 * 4.0 / 3.0 * (HELD_MOST + pc.frame).as_secs_f64();
        assert!((d.deepest as f64) < most && most * (ROWS as f64) < (POOL / 2) as f64, "{} of {most}", d.deepest);
        assert!(d.held <= HELD_MOST + pc.frame + 2 * SLICE, "{d:?}");
        // Only the beginning of such a stretch waits, not all of it.
        assert!(d.behind * 20 < d.frames, "{d:?}");
    }
}

/// Sends so many first views. (Of their rows nothing is ever copied.)
fn first_views(card: &Arc<Card>, handles: std::ops::Range<u64>, chunk: &Arc<Chunk>) {
    let key = described(3, 64, 64, 1, 1, 28);
    let tex = Tex::new(card, &key, &tiles::layout(&key).unwrap(), 0);
    for handle in handles {
        let uploads = vec![Upload { chunk: chunk.clone(), parts: Vec::new(), bytes: ROWS }];
        card.send(Job { handle, into: tex.clone(), uploads, kept: None, since: Instant::now() });
    }
}

/// A turn of the camera is still spread as RC2 spread it. What is held goes by the clock, also when no frame begins, for as long as more keeps coming
/// than frames have room for. After a while without that the next turn is spread again.
#[test]
fn what_is_held_goes_by_the_clock_and_the_next_burst_is_paced_again() {
    let Some(gpu) = upload_test_gpu() else { return };
    for (setting, a_frame) in [(None, 200), (Some("1"), UPLOADS_A_FRAME)] {
        let clock = Arc::new(Mutex::new(Instant::now()));
        let (turn_smooth, held_most) = parse_turn_smooth(setting);
        let card = Card::with(&gpu.device, Options {
            turn_smooth, held_most, clock: Some(clock.clone()), new_budget: Some(Duration::from_millis(4)), in_world_override: Some(true),
            queue: true, opt2: true, skip_empty: true, ..Options::new()
        }).unwrap();
        let (mut pace, chunk) = (Pace::default(), card.chunk(PLACEMENT).unwrap());
        let sent = |pace: &mut Pace| {
            let mut count = 0;
            loop {
                let list = card.next(pace);
                if list.is_empty() {
                    return count;
                }
                assert!(list.len() <= UPLOADS_PER_LIST);
                count += list.len();
                pace.record_new(Duration::from_micros(20) * list.len() as u32, list.len());
            }
        };
        let later = |ms| *lock(&clock) += Duration::from_millis(ms);
        let paced = |n: usize| (a_frame..a_frame + UPLOADS_PER_LIST).contains(&n);

        // 60 frames a second and 600 textures: three or five frames, as before.
        first_views(&card, 0..600, &chunk);
        card.begins();
        assert!(paced(sent(&mut pace)));
        assert_eq!(sent(&mut pace), 0, "a wake is no frame");
        later(16);
        card.begins();
        assert!(paced(sent(&mut pace)));
        assert_eq!((pace.relief, card.counts.relieved.load(Relaxed)), (None, 0));
        // Then a frame that does not end, as one that waits for something.
        later(83);
        assert_eq!(sent(&mut pace), 0);
        assert!(!lock(&card.pending).jobs.is_empty());
        first_views(&card, 600..1000, &chunk);
        assert_eq!(sent(&mut pace), 0);
        later(1);
        assert!(sent(&mut pace) > 400);
        assert!(lock(&card.pending).jobs.is_empty() && pace.held.is_none());
        assert_eq!(card.counts.relieved.load(Relaxed), 1);

        // It goes on: nothing waits, frame after frame, for longer than a pause has to be.
        for n in 0..60 {
            later(33);
            card.begins();
            first_views(&card, 1000 * (n + 1)..1000 * (n + 1) + 300, &chunk);
            assert_eq!(sent(&mut pace), 300);
        }
        // A second later the next turn of the camera is one again.
        assert_eq!(card.counts.relieved.load(Relaxed), 1);
        later(1000);
        card.begins();
        first_views(&card, 100_000..100_600, &chunk);
        assert!(paced(sent(&mut pace)));
        assert!(!lock(&card.pending).jobs.is_empty());
        lock(&card.pending).jobs.clear();
    }
}

/// The room for rows is full of what waits for the next frame, and the next frame waits for something that has no room yet: as shipped only
/// [`FRAME_MOST`] got it going again, one budget at a time.
#[test]
fn whoever_waits_for_room_gets_it_while_no_frame_begins() {
    let Some(gpu) = upload_test_gpu() else { return };
    const WAITED: u64 = 1000;
    let key = described(3, 1024, 1024, 1, 1, 28);
    let layout = tiles::layout(&key).unwrap();
    let (bytes, expected) = painted(&layout, 5);
    let read = Read { bytes: &bytes, offset: 0, image: &layout, shift: 0 };
    let run = |held_most: Option<Duration>| {
        let card = Card::with(&gpu.device, Options {
            // (One upload has a frame's budget. Nothing is held for so long that the clock alone would let it go.)
            turn_smooth: true, held_most, new_budget: Some(Duration::from_nanos(1)), in_world_override: Some(true),
            queue: true, opt2: true, skip_empty: true, ..Options::new()
        }).unwrap();
        // All room but one buffer is taken by others.
        let taken: Vec<_> = (1..CHUNKS).map(|_| card.chunk(PLACEMENT).unwrap()).collect();
        lock(&card.room).all.extend(taken.iter().cloned());
        let send = |handle| {
            let into = Tex::new(&card, &key, &layout, 0);
            let uploads = vec![card.lay(&into, &read, &[(0, 0)]).unwrap().0];
            card.send(Job { handle, into: into.clone(), uploads, kept: None, since: Instant::now() });
            into
        };
        // Four of 4 MiB fill that one. The first is this frame's; as shipped each of the others takes a FRAME_MOST. A long queue is behind them.
        (1..=4).map(send).for_each(drop);
        first_views(&card, 5..WAITED, &taken[0]);
        let (shown, over) = (AtomicBool::new(false), AtomicBool::new(false));
        let (tex, took) = std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut worker = Worker::default();
                while !over.load(Acquire) {
                    worker.turn(&card, &mut |d| match d {
                        Done::Filled(j) => shown.store(shown.load(Relaxed) || j.handle == WAITED, Release),
                        _ => panic!("unexpected upload result"),
                    });
                    worker.wait(&card);
                }
                worker.land(&card, u64::MAX, &mut |_| {});
            });
            // What a frame waits for is still on its way through the threads that lay textures out.
            let began = Instant::now();
            let hurry = card.hurry(WAITED);
            let tex = send(WAITED);
            while !shown.load(Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
            let took = began.elapsed();
            drop(hurry);
            over.store(true, Release);
            (tex, took)
        });
        lock(&card.pending).jobs.clear();
        assert_eq!(card.read(&tex, &layout, 0).unwrap(), expected[&(0, 0)]);
        assert_eq!((card.frames.load(Relaxed), card.counts.waits.load(Relaxed), card.starved.load(Relaxed)), (0, 1, 0));
        println!("nothing held for more than {held_most:?}: shown after {took:?}");
        took
    };
    assert!(run(None) >= 3 * FRAME_MOST);
    assert!(run(Some(Duration::from_secs(3600))) < 3 * FRAME_MOST);
    assert!(gpu.complaints().is_empty());
}

/// Finer levels have a budget of bytes, and their rows lie in the same room.
#[test]
fn a_wait_for_room_lifts_the_bytes_of_finer_levels_too() {
    let now = Instant::now();
    let mut pace = Pace { spent: FINER_A_FRAME, new_budget: Some(Duration::from_millis(4)), ..Pace::default() };
    let finer = |pace: &mut Pace| Batch::default().pick_job(pace, 1, true, false, 1 << 20);
    assert!(!finer(&mut pace));
    assert!(pace.relieve(now, HELD_MOST, true));
    assert!(finer(&mut pace));
    // Only while somebody waits. What a frame may make stays lifted for a while.
    assert!(!pace.relieve(now, HELD_MOST, false));
    assert!(!finer(&mut pace));
    pace.record_new(Duration::from_secs(1), 1000);
    assert!(!pace.new_full());
}

/// Nobody sends anything more and no frame begins: the worker looks again by itself when what it holds has waited long enough.
#[test]
fn the_worker_sleeps_no_longer_than_it_may_hold_something() {
    let Some(gpu) = upload_test_gpu() else { return };
    let card = Card::with(&gpu.device, Options {
        held_most: Some(Duration::from_millis(10)), clock: Some(Arc::new(Mutex::new(Instant::now()))),
        new_budget: Some(Duration::from_nanos(1)), in_world_override: Some(true), queue: true, ..Options::new()
    }).unwrap();
    first_views(&card, 0..2 * UPLOADS_PER_LIST as u64, &card.chunk(PLACEMENT).unwrap());
    let mut worker = Worker::default();
    worker.turn(&card, &mut |_| {});
    worker.land(&card, u64::MAX, &mut |_| {});
    assert!(worker.pace.held.is_some() && !worker.idle(&card));
    // (The first two find the events of what was sent and copied.)
    let naps = [(); 4].map(|()| {
        let began = Instant::now();
        worker.wait(&card);
        began.elapsed()
    });
    assert!(naps[3] < NAP * 3 / 4, "{naps:?}");
    lock(&card.pending).jobs.clear();
}

/// The whole way of a texture, from the engine's asking to its being shown, more in every frame than budgets let go. Half of them are given up before
/// the card has them and the others soon after, and in every frame one that came last is waited for.
#[test]
fn a_drive_that_gives_textures_up_leaves_none_behind() {
    let Some(gpu) = upload_test_gpu() else { return };
    const TICKS: u64 = 100;
    const A_TICK: u64 = 96;
    let key = described(3, 16, 16, 1, 1, 28);
    let layout = tiles::layout(&key).unwrap();
    let bytes = painted(&layout, 9).0;
    let run = |setting: (bool, Option<Duration>), new_budget: Duration| {
        let clock = Arc::new(Mutex::new(Instant::now()));
        let card = Card::with(&gpu.device, Options {
            turn_smooth: setting.0, held_most: setting.1, clock: Some(clock.clone()),
            new_budget: Some(new_budget), in_world_override: Some(true),
            queue: true, opt2: true, skip_empty: true, batch: true, stutter_guard: true,
            ..Options::new()
        }).unwrap();
        let files = Files::over(card.clone());
        let mut worker = Worker::default();
        let turn = |worker: &mut Worker| {
            worker.turn(&card, &mut |d| files.done(d));
            worker.land(&card, u64::MAX, &mut |d| files.done(d));
        };
        let (mut alive, mut deepest) = (VecDeque::new(), 0);
        for tick in 0..TICKS {
            *lock(&clock) += Duration::from_millis(16);
            files.frame();
            for n in 0..A_TICK {
                let content = Some(Content { path: tick as u32, index: n as u32 });
                let h = files.hand_out(&Range { kind: Kind::Whole, desc: key, first: 0, cpu_read: false, shifted: false, content });
                let at = files.read_into(h, 0, bytes.len() as u64);
                files.issued(h);
                let Landing::Texture(b, 0) = files.landing(at as usize, bytes.len()) else { panic!("no read") };
                // SAFETY: the whole buffer that read was given.
                unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len()) };
                files.bytes_landed(&b, 0, bytes.len(), true);
                if n % 2 == 0 { files.release(h) } else { alive.push_back(h) }
            }
            // The last one that came is waited for, behind all that is held.
            let waited = *alive.back().unwrap();
            let hurry = files.hurry(waited);
            turn(&mut worker);
            drop(hurry);
            let shown = files.now(waited, None, Duration::ZERO);
            assert!(shown.is_some(), "tick {tick}: what a view waits for is held");
            deepest = deepest.max(lock(&card.pending).jobs.len());
            while alive.len() > 100 {
                files.release(alive.pop_front().unwrap());
            }
        }
        let left = lock(&card.pending).jobs.len();
        while !worker.idle(&card) {
            files.frame();
            turn(&mut worker);
        }
        assert!(files.line().contains(" 0 on their way;"), "{}", files.line());
        for &h in &alive {
            assert!(files.now(h, None, Duration::ZERO).is_some());
        }
        println!("{setting:?}: {deepest} at the most, {left} left at the end, let go {} times", card.counts.relieved.load(Relaxed));
        (deepest, left)
    };
    // As shipped, where one is a frame's budget here, and as RC2, where it is a list.
    for (smooth, a_frame) in [(true, 1), (false, UPLOADS_PER_LIST as u64)] {
        let (deepest, left) = run((smooth, None), Duration::from_nanos(1));
        assert!(deepest == left && left as u64 >= TICKS * (A_TICK - a_frame - 1), "{left}");
    }
    for setting in [None, Some("1")] {
        let (deepest, left) = run(parse_turn_smooth(setting), Duration::from_nanos(1));
        // (100 ms are seven of these frames.)
        assert!(deepest as u64 <= 8 * A_TICK, "{deepest}");
        assert_eq!(left, 0);
    }
    assert!(gpu.complaints().is_empty());
}
