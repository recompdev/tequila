use super::super::tests::{watch_release, words};
use super::super::{DEPTH, FRAMES, REST_START, Shape, TARGET, Tex, Textures, UNORDERED, description};
use super::*;
use crate::render::testgpu::{Gpu, committed};
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::mpsc::channel;
use std::thread::current;

const MIB: u64 = 1 << 20;
const ROOMY: Limit = Limit { bytes: 24 << 20, each: 2 };
const NOTHING: Limit = Limit { bytes: 0, each: 0 };

/// A lamp's shadow map as the log has them: 256x256, three slices, 16-bit depth that the title says shaders write.
fn lamp(size: u32, slices: u32) -> [u32; 14] {
    words(3, size, size, slices, 1, 53, 1, DEPTH | UNORDERED)
}

fn recipe(width: u32, height: u32, flags: u32) -> Recipe {
    let shape = Shape::of(&words(3, width, height, 1, 1, 53, 1, flags));
    Recipe::new(description(&shape, 53, flags), D3D12_BARRIER_LAYOUT_COMMON, Cow::Borrowed(&[]), None)
}

fn until(what: &str, done: impl Fn() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn depth_clear(depth: f32, stencil: u8) -> D3D12_CLEAR_VALUE {
    let value = D3D12_DEPTH_STENCIL_VALUE { Depth: depth, Stencil: stencil };
    D3D12_CLEAR_VALUE { Format: DXGI_FORMAT(20), Anonymous: D3D12_CLEAR_VALUE_0 { DepthStencil: value } }
}

fn colour_clear(colour: [f32; 4]) -> D3D12_CLEAR_VALUE {
    D3D12_CLEAR_VALUE { Format: DXGI_FORMAT(28), Anonymous: D3D12_CLEAR_VALUE_0 { Color: colour } }
}

#[test]
fn only_what_makes_the_very_same_texture_is_equal() {
    let of = |change: fn(&mut D3D12_RESOURCE_DESC1), casts: &'static [DXGI_FORMAT], clear| {
        let mut desc = recipe(256, 256, DEPTH).desc;
        change(&mut desc);
        Recipe::new(desc, D3D12_BARRIER_LAYOUT_COMMON, Cow::Borrowed(casts), clear)
    };
    let plain = of(|_| {}, &[], None);
    assert!(plain == of(|_| {}, &[], None) && plain == plain.clone());
    assert!(plain != Recipe { layout: D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COMMON, ..plain.clone() }, "one that begins in another layout");
    let changes: [fn(&mut D3D12_RESOURCE_DESC1); 10] = [
        |d| d.Dimension = D3D12_RESOURCE_DIMENSION_TEXTURE3D,
        |d| d.Alignment = 65536,
        |d| d.Width += 1,
        |d| d.Height += 1,
        |d| d.DepthOrArraySize += 1,
        |d| d.MipLevels += 1,
        |d| d.Format = DXGI_FORMAT(39),
        |d| d.SampleDesc.Count = 4,
        |d| d.Layout = D3D12_TEXTURE_LAYOUT_64KB_UNDEFINED_SWIZZLE,
        |d| d.Flags |= D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
    ];
    assert!(changes.iter().all(|&change| of(change, &[], None) != plain));
    // The formats it may be viewed in, and their order, which the card is told.
    let (one, other) = (&[DXGI_FORMAT(28), DXGI_FORMAT(29)], &[DXGI_FORMAT(29), DXGI_FORMAT(28)]);
    assert!(of(|_| {}, one, None) != plain && of(|_| {}, one, None) != of(|_| {}, other, None));
    // The clear, to the bit, and only the part that is meant.
    let depth = |d, s| of(|_| {}, &[], Some(depth_clear(d, s)));
    assert!(depth(0.0, 0) == depth(0.0, 0) && depth(0.0, 0) != plain);
    assert!(depth(0.0, 0) != depth(-0.0, 0) && depth(0.0, 0) != depth(1.0, 0) && depth(0.0, 0) != depth(0.0, 1));
    assert!(depth(0.0, 0) == of(|_| {}, &[], Some(D3D12_CLEAR_VALUE { Format: DXGI_FORMAT(20), ..Default::default() })), "all noughts");
    let colour = |c| Recipe::new(recipe(256, 256, TARGET).desc, D3D12_BARRIER_LAYOUT_COMMON, Cow::Borrowed(&[]), Some(colour_clear(c)));
    assert!(colour([0.0, 0.0, 0.0, 1.0]) == colour([0.0, 0.0, 0.0, 1.0]) && colour([0.0, 0.0, 0.0, 1.0]) != colour([0.0; 4]));
    assert!(colour([f32::NAN; 4]) == colour([f32::NAN; 4]), "a taker finds it again whatever the number is");
}

#[test]
fn a_small_card_keeps_little_and_a_full_one_nothing() {
    let all = [Pressure::Normal, Pressure::Small, Pressure::Tight].map(|p| Limit::of(p, false));
    assert_eq!(all.map(|l| l.bytes / MIB), [24, 6, 2]);
    assert_eq!(all.map(|l| l.count(384 << 10)), [2, 1, 1]);
    assert_eq!(all.map(|l| l.count(2 * MIB)), [1, 1, 0]);
    assert_eq!(all.map(|l| l.count(8 * MIB)), [1, 0, 0]);
    // No picture of the size of the screen: 1920x1080 in 32 bits.
    assert_eq!(all.map(|l| l.count(1920 * 1088 * 4 + 64 * 1024)), [0; 3]);
    for pressure in [Pressure::Normal, Pressure::Small, Pressure::Tight] {
        assert_eq!(Limit::of(pressure, true), NOTHING);
        assert_eq!(Limit::of(pressure, false).count(0), 0);
    }
    assert_eq!(NOTHING.count(1), 0);
}

#[test]
fn a_lamp_comes_again_after_one_and_the_rest_after_two() {
    let mut shelf = Shelf::<u32>::default();
    let now = Instant::now();
    for (r, after) in [
        (recipe(256, 256, DEPTH), 1),
        (recipe(1024, 1024, DEPTH), 1),
        (recipe(2048, 2048, DEPTH), 2),
        (recipe(1920, 1080, DEPTH), 2),
        (recipe(256, 256, TARGET), 2),
        (recipe(64, 64, UNORDERED), 2),
    ] {
        assert!(!shelf.make_room(&r, ROOMY, now).0, "never seen");
        for n in 1..=3 {
            assert!(shelf.ask(&r, MIB, now).is_empty());
            assert_eq!(shelf.make_room(&r, ROOMY, now).0, n >= after, "{after}: {n}");
        }
    }
}

#[test]
fn what_is_wanted_stays_and_what_is_old_makes_room() {
    let limit = Limit { bytes: 6 * MIB, each: 2 };
    let start = Instant::now();
    let at = |s| start + Duration::from_secs(s);
    let [a, b, c, big] = [128, 256, 512, 1024].map(|size| recipe(size, size, DEPTH));
    let mut shelf = Shelf::default();
    for (s, r, name) in [(0, &a, 'a'), (1, &b, 'b'), (2, &c, 'c')] {
        assert!(shelf.ask(r, MIB, at(s)).is_empty());
        for _ in 0..2 {
            assert_eq!(shelf.make_room(r, limit, at(s)), (true, vec![]));
            assert!(shelf.put(r, name, limit).is_none());
        }
        assert_eq!(shelf.make_room(r, limit, at(s)), (false, vec![]), "two of one, no more");
        assert_eq!(shelf.put(r, 'x', limit), Some('x'));
    }
    assert_eq!(shelf.held(), 6 * MIB);
    // All are wanted yet: the new one is made by who needs it.
    assert!(shelf.ask(&big, 2 * MIB, at(4)).is_empty());
    assert_eq!(shelf.make_room(&big, limit, at(4)), (false, vec![]));
    // The one that waits longest goes, and no more than has to.
    assert_eq!(shelf.make_room(&big, limit, at(7)), (true, vec!['a', 'a']));
    assert!(shelf.put(&big, 'd', limit).is_none());
    assert_eq!((shelf.held(), shelf.take(&a), shelf.take(&b)), (6 * MIB, None, Some(('b', MIB))));
    // A look does not count as a wish, a request does: `b` is the one asked for last.
    assert!(shelf.ask(&b, MIB, at(20)).is_empty());
    let mut wide = recipe(512, 512, DEPTH);
    wide.desc.DepthOrArraySize = 6;
    assert!(shelf.ask(&wide, 2 * MIB, at(20)).is_empty());
    assert_eq!(shelf.make_room(&wide, limit, at(20)), (true, vec!['c', 'c']), "one MiB was free, and `c` is the oldest");
    // If those that may go are not enough, none goes for nothing.
    let mut shelf = Shelf::default();
    for (s, r, bytes) in [(0, &a, MIB), (9, &b, 5 * MIB)] {
        assert!(shelf.ask(r, bytes, at(s)).is_empty());
        assert!(shelf.lines.iter_mut().find(|l| l.recipe == *r).map(|l| l.ready.push('y')).is_some());
    }
    assert!(shelf.ask(&c, 2 * MIB, at(10)).is_empty());
    assert_eq!(shelf.make_room(&c, limit, at(10)), (false, vec![]));
}

#[test]
fn nothing_outlives_a_minute_without_a_wish_or_a_card_that_became_small() {
    let start = Instant::now();
    let at = |s| start + Duration::from_secs(s);
    let [a, b] = [128, 256].map(|size| recipe(size, size, DEPTH));
    let mut shelf = Shelf::default();
    for (s, r, name) in [(0, &a, 'a'), (30, &b, 'b')] {
        assert!(shelf.ask(r, MIB, at(s)).is_empty() && shelf.put(r, name, ROOMY).is_none());
    }
    assert!(shelf.trim(ROOMY, at(59)).is_empty());
    assert_eq!(shelf.trim(Limit { bytes: MIB, each: 1 }, at(59)), ['a'], "the older one, and only it");
    assert!(shelf.put(&a, 'a', ROOMY).is_none());
    assert_eq!(shelf.trim(ROOMY, at(60)), ['a']);
    assert_eq!(shelf.trim(ROOMY, at(90)), ['b']);
    assert_eq!(shelf.held(), 0);
    // It is remembered all the same.
    assert_eq!(shelf.make_room(&a, ROOMY, at(100)), (true, vec![]));
    assert!(shelf.put(&a, 'a', ROOMY).is_none() && shelf.put(&b, 'b', ROOMY).is_none());
    assert_eq!(shelf.trim(NOTHING, at(100)), ['a', 'b']);
    assert!(shelf.put(&a, 'a', ROOMY).is_none());
    assert_eq!((shelf.empty(), shelf.held(), shelf.take(&a)), (vec!['a'], 0, None));
}

#[test]
fn the_oldest_description_is_forgotten_with_what_it_has() {
    let start = Instant::now();
    let mut shelf = Shelf::default();
    for n in 0..LINES as u32 {
        let r = recipe(n + 1, n + 1, DEPTH);
        assert!(shelf.ask(&r, 1, start + Duration::from_millis(n.into())).is_empty());
        assert!(shelf.put(&r, n, ROOMY).is_none());
    }
    // (The first was asked for again, so the second is the oldest.)
    assert!(shelf.ask(&recipe(1, 1, DEPTH), 1, start + Duration::from_secs(1)).is_empty());
    assert_eq!(shelf.ask(&recipe(500, 500, DEPTH), 1, start + Duration::from_secs(2)), [1]);
    assert_eq!(shelf.lines.len(), LINES);
    assert_eq!((shelf.take(&recipe(1, 1, DEPTH)), shelf.take(&recipe(2, 2, DEPTH))), (Some((0, 1)), None));
}

#[test]
fn a_taker_never_waits_for_the_lock() {
    let shelf = Mutex::new(Shelf::<u32>::default());
    let held = lock(&shelf);
    std::thread::scope(|s| {
        let began = Instant::now();
        assert!(s.spawn(|| glance(&shelf).is_none()).join().unwrap());
        assert!(began.elapsed() < Duration::from_secs(5));
    });
    drop(held);
    assert!(glance(&shelf).is_some());
    // A thread that died with it leaves it usable.
    let _ = std::thread::scope(|s| s.spawn(|| { let _held = lock(&shelf); panic!("on purpose") }).join());
    assert!(shelf.is_poisoned() && glance(&shelf).is_some());
}

/// Counts what is there of it.
struct One<'a>(&'a AtomicUsize);

impl<'a> One<'a> {
    fn new(there: &'a AtomicUsize) -> Self {
        there.fetch_add(1, Relaxed);
        One(there)
    }
}

impl Drop for One<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Relaxed);
    }
}

#[test]
fn the_thread_keeps_to_the_limit_survives_refusals_and_ends_with_the_last_asker() {
    let there = AtomicUsize::new(0);
    let (shelf, made, bytes, refuses, tried) =
        (Mutex::new(Shelf::<One>::default()), AtomicU64::new(0), AtomicU64::new(ROOMY.bytes), AtomicBool::new(false), AtomicU64::new(0));
    let (asks, asked) = sync_channel(WAITING);
    let limit = || Limit { bytes: bytes.load(Relaxed), each: 2 };
    let make = |_: &Recipe| {
        tried.fetch_add(1, Relaxed);
        (!refuses.load(Relaxed)).then(|| One::new(&there))
    };
    let (on, count) = (&shelf, &made);
    std::thread::scope(|s| {
        s.spawn(move || serve(asked, on, limit, make, count));
        let a = recipe(256, 256, DEPTH);
        let ask = |r: &Recipe, bytes| asks.send(Ask { recipe: r.clone(), bytes }).unwrap();
        ask(&a, MIB);
        until("two are made", || lock(&shelf).held() == 2 * MIB);
        // Taking one says nothing, asking makes up for it.
        let (one, size) = lock(&shelf).take(&a).unwrap();
        assert_eq!((size, there.load(Relaxed)), (MIB, 2));
        ask(&a, MIB);
        until("a third is made", || made.load(Relaxed) == 3 && lock(&shelf).held() == 2 * MIB);
        assert_eq!(there.load(Relaxed), 3);
        drop(one);
        // The card's memory is short: they go without anybody asking.
        bytes.store(0, Relaxed);
        until("all went", || there.load(Relaxed) == 0 && lock(&shelf).held() == 0);
        ask(&a, MIB);
        // The driver refuses: no more tries for this one request, and later ones are served again.
        refuses.store(true, Relaxed);
        bytes.store(ROOMY.bytes, Relaxed);
        let before = tried.load(Relaxed);
        ask(&a, MIB);
        until("it was tried", || tried.load(Relaxed) > before);
        ask(&recipe(8, 8, DEPTH), 0);
        until("the queue is empty", || lock(&shelf).lines.iter().any(|l| l.recipe.desc.Width == 8));
        assert_eq!((lock(&shelf).held(), there.load(Relaxed)), (0, 0));
        refuses.store(false, Relaxed);
        ask(&a, MIB);
        until("two again", || lock(&shelf).held() == 2 * MIB);
        drop(asks);
    });
    // (The scope waited for the thread. What it had made is the shelf's.)
    assert_eq!(there.load(Relaxed), 2);
    drop(shelf);
    assert_eq!(there.load(Relaxed), 0);
}

#[test]
fn memory_that_becomes_short_while_one_is_made_takes_it_back() {
    let there = AtomicUsize::new(0);
    let (shelf, made, short) = (Mutex::new(Shelf::<One>::default()), AtomicU64::new(0), AtomicBool::new(false));
    let (asks, asked) = sync_channel(WAITING);
    asks.send(Ask { recipe: recipe(256, 256, DEPTH), bytes: MIB }).unwrap();
    drop(asks);
    let make = |_: &Recipe| {
        short.store(true, Relaxed);
        Some(One::new(&there))
    };
    serve(asked, &shelf, || if short.load(Relaxed) { NOTHING } else { ROOMY }, make, &made);
    assert_eq!((there.load(Relaxed), made.load(Relaxed), lock(&shelf).held()), (0, 0, 0));
}

/// Takers, askers, refusals and a limit that moves, all at once: no more than the limit is ever kept, nothing is handed out twice, nothing is lost.
#[test]
fn many_threads_take_each_one_once() {
    let there = AtomicUsize::new(0);
    let (shelf, made, next) = (Mutex::new(Shelf::<(u64, One)>::default()), AtomicU64::new(0), AtomicU64::new(0));
    let (asks, asked) = sync_channel(WAITING);
    let step = AtomicU64::new(0);
    let limit = || [ROOMY, Limit { bytes: 3 * MIB, each: 1 }, ROOMY, NOTHING][(step.fetch_add(1, Relaxed) / 500 % 4) as usize];
    let all = Mutex::new(Vec::new());
    let make = |_: &Recipe| {
        let n = next.fetch_add(1, Relaxed);
        (n % 37 != 36).then(|| (n, One::new(&there)))
    };
    let (on, count) = (&shelf, &made);
    std::thread::scope(|s| {
        s.spawn(move || serve(asked, on, limit, make, count));
        for t in 0..4u32 {
            let (asks, shelf, all) = (asks.clone(), &shelf, &all);
            s.spawn(move || {
                let mut mine = Vec::new();
                for n in 0..4000u32 {
                    let r = recipe(1 << (4 + (n * 7 + t) % 6), 1 << (4 + (n * 7 + t) % 6), DEPTH);
                    let taken = glance(shelf).and_then(|mut shelf| {
                        assert!(shelf.held() <= ROOMY.bytes);
                        shelf.take(&r)
                    });
                    mine.extend(taken.map(|((n, _), _)| n));
                    let _ = asks.try_send(Ask { recipe: r, bytes: MIB / 2 });
                    if n % 64 == 0 {
                        std::thread::yield_now();
                    }
                }
                all.lock().unwrap().extend(mine);
            });
        }
        drop(asks);
    });
    let mut taken = all.into_inner().unwrap();
    let count = taken.len();
    taken.sort_unstable();
    taken.dedup();
    assert_eq!(taken.len(), count, "one was handed out twice");
    assert!(count > 0);
    assert_eq!(there.load(Relaxed), lock(&shelf).empty().len());
}

fn textures(gpu: &Gpu, limit: Limit) -> Textures {
    let mut all = Textures::new(&gpu.device).expect("textures");
    all.cards.spares = Spares::within(&all.cards.device, move || limit);
    assert!(all.cards.spares.is_some());
    all.frame.store(REST_START, Relaxed);
    all
}

fn spares(all: &Textures) -> &Spares {
    all.cards.spares.as_ref().unwrap()
}

fn ready(all: &Textures) -> usize {
    lock(&spares(all).shelf).lines.iter().map(|l| l.ready.len()).sum()
}

/// What tells one texture from another, but for its number.
fn told(t: &Tex) -> (D3D12_RESOURCE_DESC, Shape, u32, Vec<u32>, u32, u32, u64, bool) {
    // SAFETY: a live resource.
    (unsafe { t.resource.GetDesc() }, t.title, t.format, t.casts.to_vec(), t.flags, t.planes, t.bytes(), t.written())
}

#[test]
fn a_spare_is_the_texture_that_would_have_been_made() {
    let Some(gpu) = Gpu::get() else { return };
    let (with, mut without) = (textures(&gpu, ROOMY), Textures::new(&gpu.device).unwrap());
    without.cards.spares = None;
    without.frame.store(REST_START, Relaxed);
    let mut object = 0x1000;
    for shape in [
        lamp(128, 6),
        lamp(256, 3),
        lamp(512, 1),
        words(3, 256, 256, 1, 1, 24, 1, UNORDERED),
        words(3, 256, 256, 1, 1, 61, 1, TARGET | UNORDERED),
        words(3, 512, 256, 1, 1, 29, 1, TARGET),
        words(3, 107, 60, 1, 5, 54, 1, UNORDERED),
        words(3, 128, 128, 1, 0, 10, 1, TARGET),
        words(4, 33, 33, 33, 1, 10, 1, UNORDERED),
        words(3, 128, 128, 1, 1, 20, 1, DEPTH),
    ] {
        let first: Vec<_> = (0..2).map(|n| with.of(object + n, &shape).unwrap()).collect();
        until("spares", || {
            // SAFETY: a live resource.
            let same = |l: &Line<ID3D12Resource>| l.ready.len() == ROOMY.count(l.bytes) && unsafe { l.ready[0].GetDesc() } == told(&first[0]).0;
            lock(&spares(&with).shelf).lines.iter().any(same)
        });
        let before = spares(&with).used.load(Relaxed);
        let next = with.of(object + 2, &shape).unwrap();
        assert_eq!(spares(&with).used.load(Relaxed), before + 1, "{shape:?}");
        assert!(first.iter().all(|t| t.resource != next.resource && t.id != next.id));
        let plain = without.of(object, &shape).unwrap();
        assert_eq!(told(&next), told(&plain));
        assert_eq!(told(&next), told(&first[0]));
        object += 0x10;
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// What is in a spare, and that it takes a clear: with the clear value it was made for (`tracked`: noughts, which the debug layer holds it to), and with
/// any other where it was made for none.
#[test]
fn a_spare_begins_empty_and_takes_clears() {
    use crate::render::layouts::{Bound, Layout, Range, Tracker};
    let Some(gpu) = Gpu::get() else { return };
    let rows = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 64 * 256, D3D12_RESOURCE_FLAG_NONE);
    let read = |t: &Tex| {
        gpu.write_buffer(&rows, 0, &[0xa5; 64 * 256]);
        gpu.copy_rows(&t.resource, &rows, DXGI_FORMAT(41), [64, 64], 256, false);
        gpu.read_buffer(&rows, 0, 64 * 256)
    };
    for tracked in [false, true] {
        let mut all = textures(&gpu, ROOMY);
        all.trackers = tracked.then_some(0);
        let shape = words(3, 64, 64, 1, 1, 41, 1, TARGET);
        for object in 1..=12usize {
            let t = all.of(object, &shape).unwrap();
            // Whatever was drawn into those before, and though some of them were given up meanwhile: this one is new.
            assert_eq!(read(&t), [0; 64 * 256], "{object}");
            let (view, _) = t.target_view(None, false).unwrap();
            let colour = if tracked { 0.0 } else { object as f32 };
            gpu.run(|list| {
                let mut tracker = Tracker::recording(false);
                tracker.enter(true);
                tracker.bind(&[Bound { tex: t.clone(), range: Range::whole(&t), layout: Layout::Target }]);
                tracker.emit_transfer(list);
                // SAFETY: a view of the live texture in a heap that lives through the clear.
                unsafe {
                    let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 1, ..Default::default() };
                    let heap: ID3D12DescriptorHeap = gpu.device.CreateDescriptorHeap(&desc).unwrap();
                    let at = heap.GetCPUDescriptorHandleForHeapStart();
                    gpu.device.CreateRenderTargetView(&t.resource, Some(&super::super::as_desc::<D3D12_RENDER_TARGET_VIEW_DESC, 6>(&view)), at);
                    list.ClearRenderTargetView(at, &[colour; 4], None);
                }
                tracker.leave();
                tracker.emit_said(list);
            });
            assert_eq!(read(&t), colour.to_le_bytes().repeat(64 * 64));
            if object % 3 == 0 {
                all.let_go(object, 0);
                (0..=FRAMES).for_each(|_| all.frame());
            }
            if object >= 2 {
                until("spares", || ready(&all) == 2);
            }
        }
        assert_eq!(spares(&all).used.load(Relaxed), 10, "all but the first two");
        let mut complaints = gpu.complaints();
        // (It would be faster with a clear value, it says of those made for none.)
        complaints.retain(|c| tracked || !c.contains("did not pass any clear value"));
        assert_eq!(complaints, Vec::<String>::new());
    }
}

/// One that was handed out is a texture like any other: it goes when its frames have passed. One that was not goes without them, on the thread that made
/// it, and at the end none is left.
#[test]
fn a_taken_one_waits_for_its_frames_and_an_unused_one_does_not() {
    let Some(gpu) = Gpu::get() else { return };
    let all = textures(&gpu, ROOMY);
    let (send, seen) = channel();
    let first = all.of(1, &lamp(256, 3)).unwrap();
    until("spares", || ready(&all) == 2);
    let second = all.of(2, &lamp(256, 3)).unwrap();
    assert_eq!(spares(&all).used.load(Relaxed), 1);
    until("made up for", || ready(&all) == 2);
    watch_release(&second.resource, &send);
    drop(second);
    all.let_go(2, 0);
    for _ in 1..FRAMES {
        all.frame();
    }
    assert!(seen.try_recv().is_err(), "a list may use it yet");
    all.frame();
    assert!(seen.recv_timeout(Duration::from_secs(5)).is_ok());
    assert_eq!(ready(&all), 2, "what was given up does not come back as a spare");
    // Memory was refused: they go at once and here, before it is tried again.
    lock(&spares(&all).shelf).lines.iter().flat_map(|l| &l.ready).for_each(|r| watch_release(r, &send));
    all.give_back();
    assert_eq!((seen.try_iter().collect::<Vec<_>>(), ready(&all)), (vec![current().id(); 2], 0));
    // The next request has them made again; the end of the renderer takes them.
    let third = all.of(3, &lamp(256, 3)).unwrap();
    until("again", || ready(&all) == 2);
    lock(&spares(&all).shelf).lines.iter().flat_map(|l| &l.ready).for_each(|r| watch_release(r, &send));
    let (bytes, there) = (first.bytes(), all.bytes_there());
    assert_eq!(there, bytes + third.bytes(), "spares are nobody's textures");
    drop(all);
    assert_eq!(seen.try_iter().count(), 2);
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn nothing_is_made_ahead_while_the_game_starts_or_when_it_is_off() {
    let Some(gpu) = Gpu::get() else { return };
    let mut all = textures(&gpu, ROOMY);
    all.frame.store(REST_START - 1, Relaxed);
    (1..=8).for_each(|object| drop(all.of(object, &lamp(256, 3)).unwrap()));
    // A file's texture that is copied into is the other pool's.
    all.frame.store(REST_START, Relaxed);
    (9..=12).for_each(|object| drop(all.of(object, &words(3, 256, 256, 1, 9, 78, 1, 0)).unwrap()));
    // (Dropping the sender ends the thread behind all that was asked.)
    let pool = all.cards.spares.as_mut().unwrap();
    drop(pool.asks.take());
    pool.worker.take().unwrap().join().unwrap();
    assert_eq!((pool.made.load(Relaxed), lock(&pool.shelf).lines.len()), (0, 0));
    assert!(all.line().contains("; 0 targets made ahead, 0 used, 0 KiB ready"));
    all.cards.spares = None;
    assert!(all.of(20, &lamp(256, 3)).is_some() && !all.line().contains("made ahead"));
    assert_eq!(Textures::new(&gpu.device).unwrap().cards.spares.is_some(), super::super::super::dlss_inputs::says("LARP_PC_TARGET_SPARE"));
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// Lists are recorded on many threads: each object has one texture, no two have the same, and what lies ready stays under the limit.
#[test]
fn many_lists_make_their_targets_at_once() {
    let Some(gpu) = Gpu::get() else { return };
    let all = textures(&gpu, Limit { bytes: 3 * MIB, each: 2 });
    let kinds = [lamp(128, 6), lamp(256, 3), lamp(512, 1), lamp(256, 6)];
    std::thread::scope(|s| {
        for t in 0..4usize {
            let (all, kinds) = (&all, &kinds);
            s.spawn(move || {
                for n in 0..48usize {
                    // (Half of the objects are wanted by two lists.)
                    let object = 0x100 + n * 4 + t / (1 + n % 2) * (1 + n % 2);
                    let made = all.of(object, &kinds[n % 4]).unwrap();
                    assert!(made.fits(&Shape::of(&kinds[n % 4])));
                    assert!(lock(&spares(all).shelf).held() <= 3 * MIB);
                }
            });
        }
    });
    let live = all.all();
    let distinct: std::collections::HashSet<usize> = live.iter().map(|(_, t)| windows::core::Interface::as_raw(&t.resource) as usize).collect();
    assert_eq!((live.len(), distinct.len()), (48 * 3, 48 * 3));
    let on_shelf = lock(&spares(&all).shelf).lines.iter().flat_map(|l| &l.ready).any(|r| distinct.contains(&(windows::core::Interface::as_raw(r) as usize)));
    assert!(!on_shelf, "what lies ready is nobody's");
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// What the recording threads wait for the lamps' textures, with the reserve and without, in turns (off, on, on, off), on a quiet card and on one whose
/// memory others are busy with, as the files' heaps are in play. The sizes and how often each comes are those of the slow ones in 77 benchmark logs;
/// that they come in clusters is the logs' too (some 250 in a flight, 119 of them within two seconds at night).
///
/// `cargo test --release -p tequila-pc --lib what_a_lamp_costs -- --ignored --nocapture --test-threads=1`
#[test]
#[ignore = "measures"]
fn what_a_lamp_costs_the_thread_that_records() {
    let Some(gpu) = Gpu::get() else { return };
    let asked = |name, or| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let (many, each) = (asked("TEQUILA_TEST_FRAMES", 1500u64), asked("TEQUILA_TEST_EACH", 2));
    let kinds: Vec<[u32; 14]> = [(256, 3, 5), (512, 1, 5), (128, 6, 2), (512, 3, 1), (1024, 1, 2), (256, 6, 1), (1024, 3, 1)]
        .iter()
        .flat_map(|&(size, slices, often)| vec![lamp(size, slices); often])
        .collect();
    let device: ID3D12Device10 = windows::core::Interface::cast(&gpu.device).unwrap();
    for busy in [0, 2] {
        let mut sums = [(Vec::new(), 0u64, 0u64), (Vec::new(), 0, 0)];
        for on in [false, true, true, false] {
            let mut all = textures(&gpu, Limit { each: each as usize, ..ROOMY });
            if !on {
                all.cards.spares = None;
            }
            let stop = AtomicBool::new(false);
            std::thread::scope(|s| {
                for _ in 0..busy {
                    s.spawn(|| {
                        let mut heaps = std::collections::VecDeque::new();
                        while !stop.load(Relaxed) {
                            let desc = D3D12_HEAP_DESC {
                                SizeInBytes: 64 << 20,
                                Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                                Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES,
                                ..Default::default()
                            };
                            let mut heap: Option<ID3D12Heap> = None;
                            // SAFETY: a plain creation.
                            unsafe { device.CreateHeap(&desc, &mut heap) }.unwrap();
                            heaps.push_back(heap);
                            if heaps.len() > 8 {
                                heaps.pop_front();
                            }
                            std::thread::sleep(Duration::from_millis(3));
                        }
                    });
                }
                let mut random = 0x9e37_79b9_7f4a_7c15u64;
                let mut roll = |n: u64| {
                    random ^= random << 13;
                    random ^= random >> 7;
                    random ^= random << 17;
                    random % n
                };
                let (mut object, mut took, mut taken) = (0usize, Vec::new(), Vec::new());
                for _ in 0..many {
                    let frame = Instant::now();
                    let new = match roll(20) {
                        0..14 => 0,
                        14..19 => 1 + roll(2),
                        _ => 4 + roll(8),
                    };
                    for _ in 0..new {
                        object += 1;
                        let shape = kinds[roll(kinds.len() as u64) as usize];
                        let used = || all.cards.spares.as_ref().map_or(0, |s| s.used.load(Relaxed));
                        let (before, began) = (used(), Instant::now());
                        let t = all.of(object, &shape).unwrap();
                        let ms = began.elapsed().as_secs_f64() * 1e3;
                        took.push(ms);
                        // What lay ready must not have to wait for anything.
                        if used() != before {
                            taken.push(ms);
                        }
                        drop(t);
                        if object > 300 {
                            all.let_go(object - 300, 0);
                        }
                        // (Between two of them a list draws into the first.)
                        let draws = Instant::now();
                        while draws.elapsed() < Duration::from_micros(60) {
                            std::hint::spin_loop();
                        }
                    }
                    all.frame();
                    std::thread::sleep(Duration::from_millis(4).saturating_sub(frame.elapsed()));
                }
                stop.store(true, Relaxed);
                let sum = &mut sums[usize::from(on)];
                sum.0.extend(took);
                if let Some(s) = &all.cards.spares {
                    let mut ready: Vec<_> = lock(&s.shelf).lines.iter().map(|l| (l.recipe.desc.Width, l.recipe.desc.DepthOrArraySize, l.bytes >> 10, l.ready.len())).collect();
                    ready.sort_unstable();
                    taken.sort_unstable_by(f64::total_cmp);
                    if let (Some(most), Some(p99)) = (taken.last(), taken.get(taken.len() * 99 / 100)) {
                        println!("those from the reserve alone: median {:.4}, p99 {p99:.4}, most {most:.3} ms", taken[taken.len() / 2]);
                    }
                    println!("ready at the end (size, slices, KiB each, how many): {ready:?}{}", s.line());
                    sum.1 += s.used.load(Relaxed);
                    sum.2 += s.made.load(Relaxed);
                }
            });
        }
        for (on, (mut took, used, made)) in sums.into_iter().enumerate() {
            took.sort_unstable_by(f64::total_cmp);
            let at = |q: f64| took[((took.len() - 1) as f64 * q) as usize];
            let over = |ms: f64| took.iter().filter(|&&t| t >= ms).count();
            println!(
                "{} heap threads, spares {}: {} textures, {used} from the reserve ({made} made); ms: sum {:.1}, median {:.4}, p90 {:.4}, p99 {:.3}, p99.9 {:.3}, most {:.3}; {} of 1 ms and more, {} of 5",
                busy, ["off", "on "][on], took.len(), took.iter().sum::<f64>(), at(0.5), at(0.9), at(0.99), at(0.999), at(1.0), over(1.0), over(5.0)
            );
        }
    }
}
