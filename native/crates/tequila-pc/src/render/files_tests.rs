//! What the engine, the storage queue and the slots see of the files' textures, with the card's own bytes read back.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use super::super::files_tiles::tests::{described, painted};
use super::super::testgpu::Gpu;
use super::*;

/// A name the books give a texture.
pub(in super::super) const NAME: u64 = HANDLE | 5;

/// What slots were told: which, in which turn, the first level and number of levels it shows (`None`: nothing), and whether more is coming.
type Said = (u32, u32, Option<(u32, u32)>, bool);

#[derive(Default)]
struct Slots {
    turns: Mutex<HashMap<u32, u32>>,
    said: Mutex<Vec<Said>>,
    left: Mutex<Vec<(u32, u32)>>,
    awaited: Mutex<Vec<(u32, u32)>>,
}

impl Shows for Slots {
    fn there(&self, slot: u32, turn: u32) -> bool {
        lock(&self.turns).get(&slot).is_none_or(|t| *t == turn)
    }
    fn arrived(&self, slot: u32, turn: u32, now: &dyn Fn() -> Seen) {
        let (what, coming) = match now() {
            Seen::Here { what, coming } => (what, coming),
            Seen::Coming => (None, true),
            Seen::Nothing => (None, false),
        };
        lock(&self.said).push((slot, turn, what.map(|t| (t.words[4], t.words[5])), coming));
    }
    fn left(&self, slot: u32, turn: u32) {
        lock(&self.left).push((slot, turn));
    }
    fn awaited(&self, slot: u32, turn: u32, now: &dyn Fn() -> bool) {
        if now() {
            lock(&self.awaited).push((slot, turn));
        }
    }
}

/// A texture of the files as the engine knows it, and what is really in it.
struct File {
    key: Key,
    layout: Layout,
    tiled: Vec<u8>,
    pieces: BTreeMap<(u32, u32), Vec<u8>>,
}

impl File {
    fn new(key: Key, seed: u32) -> File {
        let layout = tiles::layout(&key).expect("a layout");
        let (tiled, pieces) = painted(&layout, seed);
        File { key, layout, tiled, pieces }
    }
    fn range(&self, kind: Kind, first: u32, content: Option<u32>) -> Range {
        Range {
            kind,
            desc: self.key,
            first,
            cpu_read: false,
            shifted: false,
            content: content.map(|index| Content { path: 7, index }),
        }
    }
    /// The bytes of the levels from `first` up to `end` of a slice: from, to.
    fn levels(&self, first: u32, end: u32, slice: u32) -> (u64, u64) {
        (tiles::place(&self.layout, end - 1, slice).0, tiles::place(&self.layout, first, slice).1)
    }
}

struct Bench {
    gpu: Gpu,
    port: Arc<Files>,
    slots: Arc<Slots>,
}

impl Bench {
    fn new() -> Option<Bench> {
        let gpu = Gpu::get()?;
        let port = Files::new(&gpu.device).expect("the books");
        let slots = Arc::new(Slots::default());
        let weak: Weak<Slots> = Arc::downgrade(&slots);
        port.shown_by(weak);
        Some(Bench { gpu, port, slots })
    }

    /// The storage queue's part of a read: the bytes from `offset` on come in pieces, the last ones first, and one of them twice.
    fn read(&self, handle: u64, offset: u64, bytes: &[u8], ok: bool) {
        let at = self.port.read_into(handle, offset, bytes.len() as u64) as usize;
        self.land(at, bytes, ok);
    }

    fn land(&self, at: usize, bytes: &[u8], ok: bool) {
        let step = (bytes.len() / 5).max(1);
        let mut cuts: Vec<(usize, usize)> = (0..bytes.len()).step_by(step).map(|a| (a, (a + step).min(bytes.len()))).collect();
        cuts.reverse();
        let (from, to) = cuts[0];
        cuts.insert(1, (from.saturating_sub(step / 2), to));
        for (n, (from, to)) in cuts.into_iter().enumerate() {
            let Landing::Texture(memory, begins) = self.port.landing(at + from, to - from) else { panic!("the bytes at {from} have no place") };
            assert_eq!(begins, from);
            // SAFETY: memory of the read, whose request this is.
            unsafe { std::ptr::copy_nonoverlapping(bytes[from..].as_ptr(), (at + from) as *mut u8, to - from) };
            self.port.bytes_landed(&memory, begins, to - from, ok || n != 2);
        }
    }

    fn texture(&self, handle: u64) -> Option<Arc<Tex>> {
        self.port.books().get(handle)?.shown.clone()
    }

    /// The handle shows the file's levels from `first` on, every byte of them.
    fn holds(&self, handle: u64, file: &File, first: u32) {
        let tex = self.texture(handle).expect("a texture");
        assert_eq!(tex.held, first);
        for level in first..file.layout.desc.mips {
            let want: Vec<u8> = (0..tiles::slices(&file.layout)).flat_map(|s| file.pieces[&(level, s)].clone()).collect();
            assert!(self.port.card.read(&tex, &file.layout, level).expect("read back") == want, "level {level}");
        }
    }

    /// What slots were told since the last time, by slot.
    fn said(&self) -> Vec<Said> {
        let mut said = std::mem::take(&mut *lock(&self.slots.said));
        said.sort_unstable();
        said
    }

    fn quiet(&self) {
        assert_eq!(self.gpu.complaints(), Vec::<String>::new());
    }
}

/// The words of a view of all levels from `first` on.
fn view_from(first: u32) -> [u32; 10] {
    [0, 4, 0x1688, 0, first, u32::MAX, 0, 0, 0, 0]
}

#[test]
fn handset_tracks_only_live_cpu_atlases() {
    use super::super::{objects::tests::call, resources::{handset_atlas, tests::plain}};
    let address = 0x164800000;
    let valid = described(3, 512, 1024, 1, 1, 28);
    assert_eq!(handset_atlas(0), None);
    assert_eq!(handset_atlas(usize::MAX), None);
    for (i, value) in [(0, 1), (4, 1), (6, 512), (7, 0x20001), (8, 98), (9, 4), (12, 1)] {
        let mut bad = valid;
        bad[i] = value;
        let api = plain(bad, address);
        assert_eq!(handset_atlas(api), None);
        assert_eq!(call!(api, 0x10), 0);
    }
    let api = plain(valid, address);
    assert_eq!(handset_atlas(api), Some((address, valid)));
    assert_eq!(call!(api, 0x10), 0);
    assert_eq!(handset_atlas(api), None);
}

#[test]
#[ignore = "requires D3D12 Device10 for readback"]
fn handset_publishes_final_bytes_at_a_reused_address() {
    let b = Bench::new().expect("D3D12 device required");
    let mut key = described(3, 512, 1024, 1, 1, 28);
    key[11] = 0x105;
    let files = &b.port;
    let old = File::new(key, 1);
    let new = File::new(key, 2);
    let mut memory = old.tiled.clone();
    let address = memory.as_ptr() as u64;
    let handle = files.plain(address, &key).unwrap();
    files.settle();
    b.holds(handle, &old, 0);
    // A check while work is pending may not call the existing image ready.
    memory.copy_from_slice(&new.tiled);
    let timeout = Duration::from_millis(2);
    assert_eq!(files.handset_frame(address, &key, timeout), -1);
    files.settle();
    b.holds(handle, &new, 0);
    let refresh = |fail_read: bool| {
        std::thread::scope(|s| {
            s.spawn(|| {
                let queue = lock(&files.loads.0);
                let (mut queue, _) = files.loads.1.wait_timeout_while(queue, Duration::from_secs(2), |q| q.is_empty()).unwrap();
                assert!(!queue.is_empty());
                if fail_read {
                    let load = queue.pop_front().unwrap();
                    drop(queue);
                    files.load_plain(&load, 0, None);
                } else {
                    drop(queue);
                    files.settle();
                }
            });
            files.handset_frame(address, &key, Duration::from_secs(3))
        })
    };
    // An unreadable replacement must not report the previous image as fresh.
    assert_eq!(refresh(true), -1);
    b.holds(handle, &new, 0);
    for image in [&old, &new, &old, &new] {
        // Object creation can trigger a read before the title fills it.
        files.memory_written(address);
        files.settle();
        memory.copy_from_slice(&image.tiled);
        assert_eq!(refresh(false), 1);
        b.holds(handle, image, 0);
    }
    b.quiet();
}

#[test]
#[ignore = "requires D3D12 Device10 for readback"]
fn handset_placed_view_only_refreshes_the_known_matching_atlas() {
    let b = Bench::new().expect("D3D12 device required");
    let files = &b.port;
    let mut key = described(3, 512, 1024, 1, 1, 28);
    key[11] = 0x105;
    let images = [File::new(key, 31), File::new(key, 32)];
    let mut memory = images[0].tiled.clone();
    let address = memory.as_ptr() as u64;
    let refresh = |key| files.placed_handset_frame(key, Duration::from_millis(2));
    for unregistered in [0, u64::MAX, address] {
        assert_eq!(refresh(unregistered), 0);
    }
    let unrelated = files.plain(address, &described(3, 64, 64, 1, 1, 28)).unwrap();
    files.settle();
    assert_eq!(refresh(address), 0);
    let alias = b.texture(unrelated).unwrap();
    let handle = files.plain(address, &key).unwrap();
    files.view(handle, 22, 1, None);
    files.settle();
    b.holds(handle, &images[0], 0);
    assert_eq!(refresh(address + 1), 0);
    assert_eq!(refresh(handle), 0);
    for i in 1..=8 {
        let image = &images[i % 2];
        memory.copy_from_slice(&image.tiled);
        // No worker yet. A delayed upload must leave the old sprite usable.
        assert_eq!(refresh(address), -1);
        assert_eq!(lock(&files.loads.0).len(), 1);
        files.settle();
        b.holds(handle, image, 0);
        assert!(Arc::ptr_eq(&alias, &b.texture(unrelated).unwrap()));
    }
    files.memory_left(address);
    assert_eq!(refresh(address), 0);
    assert!(lock(&files.loads.0).is_empty());
    // Two live eligible views are ambiguous. Neither should be refreshed.
    files.plain(address, &key).unwrap();
    let mut other = key;
    other[8] = 29;
    files.plain(address, &other).unwrap();
    files.settle();
    assert_eq!(refresh(address), 0);
    assert!(lock(&files.loads.0).is_empty());
    b.quiet();
}

#[test]
fn a_texture_is_shown_when_its_last_byte_is_there() {
    let Some(b) = Bench::new() else { return };
    let file = File::new(described(3, 512, 256, 1, 10, 98), 1);
    let (p, f) = (&b.port, &b.port);
    let handle = p.hand_out(&file.range(Kind::Whole, 2, None));
    assert!(is_handle(handle) && p.wants_reads(handle) && !p.reads_pending(handle));
    // Its view is written before anything is there.
    assert!(matches!(f.view(handle, 40, 3, Some(&view_from(2))), Seen::Nothing));
    let bytes = &file.tiled[..file.layout.bytes_from(2) as usize];
    let at = p.read_into(handle, 0, bytes.len() as u64) as usize;
    p.issued(handle);
    assert!(p.reads_pending(handle));
    // Requests elsewhere are none of ours, and one past the end goes nowhere.
    assert!(matches!(p.landing(at - 4096, 16), Landing::There) && matches!(p.landing(at + bytes.len() - 8, 16), Landing::Across));
    b.land(at, bytes, true);
    assert!(!p.reads_pending(handle) && matches!(p.landing(at, 16), Landing::There));
    assert!(matches!(f.view(handle, 41, 1, None), Seen::Coming));
    f.settle();
    // (The texture's first level is the file's third.)
    assert_eq!(b.said(), [(40, 3, Some((0, u32::MAX)), false), (41, 1, Some((0, u32::MAX)), false)]);
    b.holds(handle, &file, 2);
    let Seen::Here { what: Some(now), coming: false } = f.view(handle, 42, 1, Some(&[0, 4, 0x1688, 0, 3, 2, 0, 0, 0, 0])) else { panic!("it is there") };
    assert_eq!([0, 4, 5].map(|n| now.words[n]), [98, 1, 2]);
    println!("{}", f.line());
    b.quiet();
}

/// The engine asks for finer levels of a texture that lies in one place, and for fewer. What the card has already is not read again.
#[test]
fn a_texture_gets_finer_and_coarser_in_its_place() {
    let Some(b) = Bench::new() else { return };
    let file = File::new(described(3, 1024, 1024, 1, 11, 98), 2);
    let (p, f) = (&b.port, &b.port);
    let handle = p.hand_out(&file.range(Kind::InPlace, 4, Some(1)));
    b.read(handle, 0, &file.tiled[..file.layout.bytes_from(4) as usize], true);
    p.issued(handle);
    f.settle();
    b.holds(handle, &file, 4);
    // A view that asks for the finest has the finest there is.
    assert!(matches!(f.view(handle, 9, 1, Some(&view_from(1))), Seen::Here { what: Some(_), coming: false }));

    let (from, to) = file.levels(1, 4, 0);
    p.set_levels(handle, 1);
    assert!(p.wants_reads(handle));
    b.read(handle, from, &file.tiled[from as usize..to as usize], true);
    b.holds(handle, &file, 4);
    p.issued(handle);
    assert!(matches!(f.view(handle, 9, 1, Some(&view_from(1))), Seen::Here { what: Some(_), coming: true }));
    f.settle();
    b.holds(handle, &file, 1);
    let fine = b.texture(handle).expect("a texture");
    assert_eq!(b.said(), [(9, 1, Some((0, u32::MAX)), false)]);

    p.set_levels(handle, 5);
    p.issued(handle);
    f.settle();
    b.holds(handle, &file, 5);
    // The same levels again are on the card still, even for another handle.
    p.set_levels(handle, 1);
    assert!(!p.wants_reads(handle));
    p.not_read(to - from);
    p.issued(handle);
    f.settle();
    assert!(Arc::ptr_eq(&fine, &b.texture(handle).expect("a texture")));
    let other = p.hand_out(&file.range(Kind::Whole, 1, Some(1)));
    assert!(!p.wants_reads(other));
    p.issued(other);
    f.settle();
    assert!(Arc::ptr_eq(&fine, &b.texture(other).expect("a texture")));
    b.holds(other, &file, 1);

    // Given up, both: its last frames over, the slot is told, and the memory is free as soon as nobody keeps the texture for later.
    p.release(handle);
    p.release(other);
    assert!(matches!(f.view(handle, 9, 2, None), Seen::Nothing));
    (0..FRAMES).for_each(|_| f.frame());
    assert_eq!(*lock(&b.slots.left), [(9, 1)]);
    drop(fine);
    let kept = f.books().store.kept_bytes;
    assert!(kept > 0);
    assert!(f.books().store.trim(0) > 0);
    f.settle();
    let (all, free) = f.card.memory();
    assert_eq!(all, free);
    println!("{}", f.line());
    b.quiet();
}

/// The reads can finish and the handle go before the worker gets to its upload.
#[test]
fn a_texture_released_before_allocation_does_not_stay_cached_at_zero_bytes() {
    let Some(b) = Bench::new() else { return };
    let p = &b.port;
    let file = File::new(described(3, 512, 512, 1, 10, 71), 4);
    let range = file.range(Kind::InPlace, 2, Some(3));
    let request = || {
        let h = p.hand_out(&range);
        assert!(p.wants_reads(h));
        b.read(h, 0, &file.tiled[..file.layout.bytes_from(2) as usize], true);
        p.issued(h);
        assert!(!p.reads_pending(h));
        h
    };
    let first = request();
    assert_eq!(p.books().store.named.len(), 1);
    p.release(first);
    // The old job can finish after the same name is requested again.
    let next = request();
    p.settle();
    b.holds(next, &file, 2);
    p.release(next);
    {
        let mut books = p.books();
        assert!(books.store.kept_bytes > 0);
        assert_eq!(books.store.trim(0), 1);
        assert!(books.store.named.is_empty() && books.store.kept.is_empty());
    }
    p.settle();
    let (all, free) = p.card.memory();
    assert_eq!(all, free);
    b.quiet();
}

#[test]
fn reads_that_fail_leave_what_was_there() {
    let Some(b) = Bench::new() else { return };
    let file = File::new(described(3, 512, 512, 1, 10, 71), 3);
    let (p, f) = (&b.port, &b.port);
    let handle = p.hand_out(&file.range(Kind::InPlace, 3, None));
    b.read(handle, 0, &file.tiled[..file.layout.bytes_from(3) as usize], false);
    p.issued(handle);
    f.settle();
    assert!(b.texture(handle).is_none() && !p.reads_pending(handle));
    // The levels in front of those that never came are worth nothing by themselves ...
    let (from, to) = file.levels(2, 3, 0);
    p.set_levels(handle, 2);
    b.read(handle, from, &file.tiled[from as usize..to as usize], true);
    p.issued(handle);
    f.settle();
    assert!(b.texture(handle).is_none());
    // ... but a read of everything brings those too.
    p.set_levels(handle, 0);
    b.read(handle, 0, &file.tiled, true);
    p.issued(handle);
    f.settle();
    b.holds(handle, &file, 0);
    // And if one fails now, the picture stays.
    p.set_levels(handle, 2);
    p.issued(handle);
    p.set_levels(handle, 1);
    let (from, to) = file.levels(1, 2, 0);
    b.read(handle, from, &file.tiled[from as usize..to as usize], false);
    p.issued(handle);
    f.settle();
    b.holds(handle, &file, 2);
    b.quiet();
}

/// Slices of the textures below: so many reads each, of so many pieces.
const SLICES: u32 = 6;
const PIECES: usize = 3;

/// The title's ring of batches, as its program has it: a read there is no room for ends the open batch and lies in the next one (`+0x19_41B0`,
/// `+0x19_4110`), whatever else belongs to it, and batches count as over in their order (`+0x65C0`). Where a piece lands is asked when it is queued.
struct Ring<'a> {
    taken: usize,
    batches: Vec<(Vec<(Arc<Buffer>, usize, &'a [u8])>, bool)>,
}

impl<'a> Ring<'a> {
    const ROOM: usize = SLICES as usize * PIECES + 1;

    /// With an open batch that has room for so many reads more.
    fn for_reads(n: u32) -> Ring<'a> {
        Ring { taken: (SLICES - n) as usize * PIECES, batches: vec![Default::default()] }
    }

    /// The levels from `first` up to `end` of these slices.
    fn read(&mut self, b: &Bench, handle: u64, file: &'a File, (first, end): (u32, u32), slices: std::ops::Range<u32>) {
        for slice in slices {
            let (from, to) = file.levels(first, end, slice);
            let bytes = &file.tiled[from as usize..to as usize];
            let at = b.port.read_into(handle, from, to - from) as usize;
            if self.taken + PIECES >= Self::ROOM {
                self.taken = 0;
                self.batches.push(Default::default());
            }
            self.taken += PIECES;
            let step = bytes.len().div_ceil(PIECES);
            for (n, part) in bytes.chunks(step).enumerate() {
                let Landing::Texture(memory, begins) = b.port.landing(at + n * step, part.len()) else { panic!("piece {n} of slice {slice} has no place") };
                assert_eq!(begins, n * step);
                self.batches.last_mut().expect("the open one").0.push((memory, begins, part));
            }
        }
    }

    /// The storage threads are through with a batch. `ok`: with every piece of it, else with the first ones.
    fn land(&mut self, b: &Bench, batch: usize, ok: bool) {
        let (pieces, over) = &mut self.batches[batch];
        for (n, (memory, begins, bytes)) in std::mem::take(pieces).into_iter().enumerate() {
            Self::one(b, &memory, begins, bytes, ok || n == 0);
        }
        *over = true;
    }

    /// Two batches, each by a thread of its own.
    fn land_both(&mut self, b: &Bench) {
        std::thread::scope(|s| {
            for (pieces, over) in &mut self.batches {
                *over = true;
                let pieces = std::mem::take(pieces);
                s.spawn(move || pieces.iter().for_each(|&(ref memory, begins, bytes)| Self::one(b, memory, begins, bytes, true)));
            }
        });
    }

    fn one(b: &Bench, memory: &Arc<Buffer>, begins: usize, bytes: &[u8], ok: bool) {
        if ok {
            // SAFETY: memory of the read, whose piece this is.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), (memory.block.at + begins) as *mut u8, bytes.len()) };
        }
        b.port.bytes_landed(memory, begins, bytes.len(), ok);
    }

    /// The title goes on with what was stamped with the last batch.
    fn is_through(&self) -> bool {
        self.batches.iter().all(|(_, over)| *over)
    }
}

impl Bench {
    /// No read is left on its way.
    fn nothing_underway(&self) {
        assert!(self.port.buffers.read().unwrap().is_empty());
        assert_eq!(self.port.reading.load(Relaxed), 0);
    }
}

/// The reads for one texture lie in two of the title's batches if the open one has no room for all of them. EngineHook, which waits for a texture by its
/// batch, had to learn that (`dfd0ad8`, `dstorage/textures/capture.rs`). Here each read counts for its texture, wherever it lies: nothing is shown before
/// both batches are over, in whichever order and from whichever thread, and once they are the title waits for nothing.
#[test]
fn a_texture_whose_reads_lie_in_two_batches_is_shown_when_both_are_over() {
    let Some(b) = Bench::new() else { return };
    let p = &b.port;
    let file = File::new(described(3, 512, 512, SLICES, 10, 98), 70);
    let mut slot = 50;
    for cut in 1..SLICES {
        // The first batch is over before the rest is even asked for, before the second, after it, and at the same time.
        for order in 0..4 {
            let mut ring = Ring::for_reads(cut);
            let handle = p.hand_out(&file.range(Kind::InPlace, 3, None));
            slot += 1;
            assert!(matches!(p.view(handle, slot, 1, Some(&view_from(3))), Seen::Nothing));
            let nothing_yet = || {
                p.settle();
                assert!(b.texture(handle).is_none() && b.said().is_empty(), "shown after one batch of two ({cut}, {order})");
            };
            ring.read(&b, handle, &file, (3, 10), 0..cut);
            if order == 0 {
                ring.land(&b, 0, true);
                nothing_yet();
                assert!(p.wants_reads(handle));
            }
            ring.read(&b, handle, &file, (3, 10), cut..SLICES);
            assert_eq!(ring.batches.len(), 2);
            p.issued(handle);
            match order {
                0 => {}
                1 => ring.land(&b, 0, true),
                2 => ring.land(&b, 1, true),
                _ => ring.land_both(&b),
            }
            if order < 3 {
                assert!(p.reads_pending(handle) && !ring.is_through());
                nothing_yet();
                ring.land(&b, if order == 2 { 0 } else { 1 }, true);
            }
            assert!(ring.is_through() && !p.reads_pending(handle), "the title goes on, and its old memory is still waited for ({cut}, {order})");
            p.settle();
            assert_eq!(b.said(), [(slot, 1, Some((0, u32::MAX)), false)]);
            b.holds(handle, &file, 3);
            p.release(handle);
            b.nothing_underway();
        }
    }
    assert_eq!([&p.counts.refused, &p.counts.patched, &p.counts.failed, &p.counts.stale].map(|n| n.load(Relaxed)), [0; 4]);
    b.quiet();
}

/// And whatever becomes of the second batch, nobody stands still for it for good: it fails, it is late, or its texture is given up before it comes.
#[test]
fn a_second_batch_that_fails_is_late_or_comes_for_nobody_stops_nothing() {
    let Some(b) = Bench::new() else { return };
    let p = &b.port;
    let (file, other) = (File::new(described(3, 512, 512, SLICES, 10, 98), 71), File::new(described(3, 512, 512, SLICES, 10, 98), 72));
    let whole = |handle, file, levels| {
        let mut ring = Ring::for_reads(3);
        ring.read(&b, handle, file, levels, 0..SLICES);
        p.issued(handle);
        ring.land_both(&b);
        p.settle();
        b.holds(handle, file, levels.0);
    };

    // It fails: what was shown stays, the title waits for nothing, and the levels are there the next time they are asked for.
    let handle = p.hand_out(&file.range(Kind::InPlace, 3, Some(1)));
    whole(handle, &file, (3, 10));
    for broken in [1, 0] {
        p.set_levels(handle, 1);
        let mut ring = Ring::for_reads(3);
        ring.read(&b, handle, &file, (1, 3), 0..SLICES);
        p.issued(handle);
        ring.land(&b, 0, broken != 0);
        assert!(p.reads_pending(handle));
        ring.land(&b, 1, broken != 1);
        assert!(ring.is_through() && !p.reads_pending(handle));
        p.settle();
        b.holds(handle, &file, 3);
        p.set_levels(handle, 3);
        p.issued(handle);
    }
    p.set_levels(handle, 1);
    assert!(p.wants_reads(handle), "half a texture is kept as if it were whole");
    whole(handle, &file, (1, 3));
    b.holds(handle, &file, 1);
    assert_eq!(p.counts.refused.load(Relaxed), 2);

    // It is late: other textures come all the same, whoever needs this one waits no longer than he would, and finer levels that overtake it wait their turn.
    let late = p.hand_out(&other.range(Kind::InPlace, 3, Some(2)));
    let mut ring = Ring::for_reads(4);
    ring.read(&b, late, &other, (3, 10), 0..SLICES);
    p.issued(late);
    ring.land(&b, 0, true);
    let next = p.hand_out(&file.range(Kind::Whole, 3, None));
    whole(next, &file, (3, 10));
    let began = Instant::now();
    assert!(p.now(late, None, Duration::from_millis(20)).is_none());
    assert!(began.elapsed() < Duration::from_secs(2));
    p.set_levels(late, 1);
    let mut finer = Ring::for_reads(2);
    finer.read(&b, late, &other, (1, 3), 0..SLICES);
    p.issued(late);
    finer.land_both(&b);
    p.settle();
    assert!(p.reads_pending(late) && b.texture(late).is_none());
    ring.land(&b, 1, true);
    assert!(!p.reads_pending(late));
    p.settle();
    b.holds(late, &other, 1);

    // It comes for nobody: another texture has the handle's place by then, and gets none of it; and the name is not taken for one that is there.
    let gone = p.hand_out(&other.range(Kind::InPlace, 4, Some(3)));
    let mut ring = Ring::for_reads(2);
    ring.read(&b, gone, &other, (4, 10), 0..SLICES);
    p.issued(gone);
    ring.land(&b, 0, true);
    p.release(gone);
    let heir = p.hand_out(&file.range(Kind::InPlace, 4, Some(4)));
    assert_eq!(handles::parts(heir).map(|h| h.0), handles::parts(gone).map(|h| h.0));
    assert_ne!(heir, gone);
    let mut theirs = Ring::for_reads(5);
    theirs.read(&b, heir, &file, (4, 10), 0..SLICES);
    p.issued(heir);
    theirs.land(&b, 0, true);
    ring.land(&b, 1, true);
    assert!(p.reads_pending(heir));
    theirs.land(&b, 1, true);
    p.settle();
    b.holds(heir, &file, 4);
    let again = p.hand_out(&other.range(Kind::InPlace, 4, Some(3)));
    assert!(p.wants_reads(again));
    whole(again, &other, (4, 10));

    b.nothing_underway();
    assert_eq!(p.counts.stale.load(Relaxed), 0);
    println!("{}", p.line());
    b.quiet();
}

/// Slices are read one by one; some cubes are described as smaller ones when they have fewer levels; a volume's slices share their tiles.
#[test]
fn arrays_cubes_and_volumes_come_as_the_engine_reads_them() {
    let Some(b) = Bench::new() else { return };
    let (p, f) = (&b.port, &b.port);
    let array = File::new(described(3, 512, 512, 3, 10, 98), 4);
    let handle = p.hand_out(&array.range(Kind::InPlace, 3, None));
    let all = |first: u32, end: u32| {
        for slice in [2, 0, 1] {
            let (from, to) = array.levels(first, end, slice);
            b.read(handle, from, &array.tiled[from as usize..to as usize], true);
        }
    };
    all(3, 10);
    p.issued(handle);
    p.set_levels(handle, 1);
    all(1, 3);
    p.issued(handle);
    f.settle();
    b.holds(handle, &array, 1);

    let cube = File::new(described(3, 256, 256, 6, 9, 95), 5);
    let smaller = {
        let mut k = cube.key;
        (k[4], k[6], k[7]) = (64, 64, 6 | 7 << 16);
        File::new(k, 6)
    };
    let range = Range { shifted: true, ..cube.range(Kind::Whole, 2, None) };
    let handle = p.hand_out(&range);
    b.read(handle, 0, &smaller.tiled, true);
    p.issued(handle);
    f.settle();
    let tex = b.texture(handle).expect("a cube");
    for level in 0..7 {
        let want: Vec<u8> = (0..6).flat_map(|s| smaller.pieces[&(level, s)].clone()).collect();
        assert!(f.card.read(&tex, &cube.layout, level + 2).expect("read back") == want, "level {level} of the cube");
    }
    let Seen::Here { what: Some(t), .. } = f.view(handle, 5, 1, Some(&[0, 9, 0x1688, 0, 2, 7, 0, 0, 0, 0])) else { panic!("a cube's view") };
    assert_eq!([1, 4, 5].map(|n| t.words[n]), [9, 0, 7]);

    let volume = File::new(described(4, 64, 64, 32, 7, 28), 7);
    let handle = p.hand_out(&volume.range(Kind::Whole, 0, None));
    b.read(handle, 0, &volume.tiled, true);
    p.issued(handle);
    f.settle();
    b.holds(handle, &volume, 0);
    println!("{}", f.line());
    b.quiet();
}

/// Textures that come whole with their resource: the title's memory is free at once, its functions that look into the bytes are answered, and the
/// texture lives as long as something of the title's names it.
#[test]
fn a_loaded_texture_lives_as_long_as_something_names_it() {
    let Some(b) = Bench::new() else { return };
    let file = File::new(described(3, 256, 256, 1, 9, 99), 8);
    let (p, f) = (&b.port, &b.port);
    let load = || {
        let bytes = file.tiled.clone();
        let handle = p.hand_out_loaded(&Loaded { desc: file.key, memory: bytes.as_ptr() as usize, size: bytes.len() as u64, row_prefix_len: 4096 });
        drop(bytes);
        handle
    };
    let handle = load();
    assert!(p.is_loaded(handle) && matches!(f.view(handle, 70, 1, None), Seen::Coming));
    assert_eq!(p.memory_start(handle, 4096).as_deref(), Ok(&file.tiled[..4096]));
    f.settle();
    b.holds(handle, &file, 0);
    assert_eq!(b.said().len(), 1);
    let image = p.level_image(handle, 2).expect("an image");
    assert_eq!((image.width, image.height, image.row_bytes, image.rows), (64, 64, 256, 16));
    assert!(image.bytes[..] == file.pieces[&(2, 0)][..]);

    p.field_names(handle, true);
    let mut asked = file.key;
    asked[11] = 0;
    assert!(matches!(f.object_asked(handle, &asked), Asked::Given), "how it lies in memory may be left out");
    asked[8] = 98;
    assert!(matches!(f.object_asked(handle, &asked), Asked::Refused));
    assert!(p.level_image(handle, 2).is_none(), "the title may have written into its object");
    p.field_names(handle, false);
    assert!(p.is_loaded(handle));
    f.object_gone(handle);
    assert!(!p.is_loaded(handle) && f.now(handle, None, Duration::ZERO).is_none());
    // One that ends before the card has it comes to nothing, and nobody is told of it.
    let handle = load();
    assert!(matches!(f.view(handle, 71, 1, None), Seen::Coming));
    p.field_names(handle, false);
    f.settle();
    assert!(b.said().is_empty());
    assert_eq!(f.counts.stale.load(Relaxed), 0);
    println!("{}", f.line());
    b.quiet();
}

/// Work that reads a texture on its way waits for it, and nobody waits for one that is not.
/// A texture in the title's own memory: it is what lies there when somebody asks for it, and again whenever the title says that it wrote it.
#[test]
fn a_texture_in_the_titles_memory_follows_what_the_title_writes() {
    let Some(b) = Bench::new() else { return };
    let f = &b.port;
    let files: Vec<File> = (0..4).map(|n| File::new(described(3, 300, 200, 1, 9, 28), 70 + n)).collect();
    let mut memory = files[0].tiled.clone();
    let at = memory.as_ptr() as u64;
    let key = files[0].key;
    assert_eq!((f.known(at, &key), f.plain(0, &key)), (None, None));
    let handle = f.plain(at, &key).expect("a handle");
    assert_eq!((f.plain(at, &key), f.known(at, &key)), (Some(handle), Some(handle)), "one for all who ask");
    assert!(matches!(f.view(handle, 5, 1, Some(&view_from(0))), Seen::Coming));
    f.settle();
    b.holds(handle, &files[0], 0);
    assert_eq!(b.said(), [(5, 1, Some((0, u32::MAX)), false)]);
    // Written anew: whoever shows it is told to wait first, and the older one stays whole as long as somebody has it.
    let first = b.texture(handle).expect("the first");
    memory.copy_from_slice(&files[1].tiled);
    b.port.memory_written(at);
    assert_eq!(lock(&b.slots.awaited).drain(..).collect::<Vec<_>>(), [(5, 1)]);
    assert!(matches!(f.view(handle, 6, 1, None), Seen::Here { coming: true, .. }));
    // (And once more before that one is there.)
    memory.copy_from_slice(&files[2].tiled);
    b.port.memory_written(at);
    f.settle();
    b.holds(handle, &files[2], 0);
    let said = b.said();
    assert!(said.contains(&(5, 1, Some((0, u32::MAX)), false)) && said.iter().any(|s| s.0 == 6 && !s.3), "{said:?}");
    assert!(!Arc::ptr_eq(&first, &b.texture(handle).expect("another")));
    assert_eq!(f.counts.plain.load(Relaxed), 2, "nobody had begun to read the first of the two");
    // And once more while it is read already: that one comes behind it.
    memory.copy_from_slice(&files[1].tiled);
    b.port.memory_written(at);
    let load = lock(&f.loads.0).pop_front().expect("one on its way");
    f.lay(&load);
    memory.copy_from_slice(&files[2].tiled);
    b.port.memory_written(at);
    f.settle();
    b.holds(handle, &files[2], 0);
    assert_eq!(f.counts.plain.load(Relaxed), 4);
    b.said();
    // The same bytes again are no new texture, but whoever waits is told.
    let made = b.texture(handle).expect("the last");
    b.port.memory_written(at);
    f.settle();
    assert!(Arc::ptr_eq(&made, &b.texture(handle).expect("the same")) && b.said().iter().all(|s| !s.3 && s.0 >= 5));
    // A write nobody tells of is seen when it was there twice.
    memory.copy_from_slice(&files[3].tiled);
    f.look_over();
    f.settle();
    b.holds(handle, &files[2], 0);
    f.look_over();
    f.settle();
    b.holds(handle, &files[3], 0);
    assert_eq!(f.counts.unsaid.load(Relaxed), 1);
    // Its object goes: what is in the memory then is of no interest until somebody asks again.
    f.memory_left(at);
    memory.copy_from_slice(&files[0].tiled);
    for _ in 0..3 {
        f.look_over();
    }
    f.settle();
    b.holds(handle, &files[3], 0);
    assert_eq!(f.plain(at, &key), Some(handle));
    f.settle();
    b.holds(handle, &files[0], 0);
    // No slot shows it any more: it is forgotten after a while. Memory that cannot be read shows nothing, and nobody waits for it for ever.
    lock(&b.slots.turns).extend([(5, 2), (6, 2)]);
    f.look_over();
    f.frame.fetch_add(ALONE - 1, Relaxed);
    f.look_over();
    assert_eq!(f.known(at, &key), Some(handle));
    f.frame.fetch_add(1, Relaxed);
    f.look_over();
    assert_eq!(f.known(at, &key), None);
    b.said();
    let nowhere = f.plain(0x10000, &key).expect("a handle");
    assert!(matches!(f.view(nowhere, 9, 1, None), Seen::Coming));
    f.settle();
    assert_eq!(b.said(), [(9, 1, None, false)]);
    assert!(f.now(nowhere, None, Duration::from_millis(1)).is_none());
    assert!(b.gpu.complaints().is_empty());
}

#[test]
fn dynamic_picture_refreshes_recycled_pixels_on_a_new_view() {
    let Some(b) = Bench::new() else { return };
    let f = &b.port;
    let key = described(3, 1024, 2048, 1, 1, 28);
    let first = File::new(key, 1);
    let next = File::new(key, 2);
    let mut memory = first.tiled.clone();
    let at = memory.as_ptr() as u64;
    let handle = f.plain(at, &key).unwrap();
    f.view(handle, 19, 1, None);
    f.settle();
    b.holds(handle, &first, 0);

    // Reuse the same allocation. Creation is observed before the CPU copy;
    // the new SRV is the only notice after the new pixels have been written.
    f.memory_left(at);
    f.memory_written(at);
    f.settle();
    memory.copy_from_slice(&next.tiled);
    assert_eq!(f.plain(at, &key), Some(handle));
    b.holds(handle, &first, 0);
    assert!(matches!(f.view(handle, 19, 2, None), Seen::Here { coming: true, .. }));
    f.settle();
    b.holds(handle, &next, 0);
    let present = b.texture(handle).unwrap();
    for _ in 0..10 {
        assert!(matches!(f.view(handle, 19, 2, None), Seen::Here { coming: false, .. }));
    }
    assert_eq!(f.counts.rebound.load(Relaxed), 1);
    f.view(handle, 20, 1, None);
    f.settle();
    assert!(Arc::ptr_eq(&present, &b.texture(handle).unwrap()), "unchanged pixels reused");
    assert_eq!(f.counts.rebound.load(Relaxed), 2);
    b.quiet();
    println!("GPU readback verified two distinct 1024x2048 RGBA frames at one address");
}

#[test]
fn dynamic_picture_rebind_during_transfer_keeps_the_last_frame() {
    let Some(b) = Bench::new() else { return };
    let f = &b.port;
    let key = described(3, 128, 256, 1, 1, 28);
    let first = File::new(key, 3);
    let next = File::new(key, 4);
    let mut memory = first.tiled.clone();
    let handle = f.plain(memory.as_ptr() as u64, &key).unwrap();
    f.view(handle, 17, 1, None);
    let load = lock(&f.loads.0).pop_front().unwrap();
    f.lay(&load);
    memory.copy_from_slice(&next.tiled);
    for turn in 2..12 {
        f.view(handle, 17, turn, None);
    }
    f.settle();
    b.holds(handle, &next, 0);
    assert_eq!(f.counts.plain.load(Relaxed), 2);
    assert_eq!(f.counts.rebound.load(Relaxed), 1);
    // Bench::said sorts by tuple, including the pending flag. Keep arrival order here.
    let events = std::mem::take(&mut *lock(&b.slots.said));
    assert!(matches!(events.as_slice(), [(17, 11, Some(_), true), (17, 11, Some(_), false)]), "{events:?}");
    b.quiet();
    println!("GPU readback verified the final frame after ten in-flight publications");
}

/// A mod's menu writes views of the same picture again in every frame: it is looked at each time, and no list waits for that.
#[test]
fn a_picture_published_every_frame_is_looked_at_and_not_waited_for() {
    let Some(b) = Bench::new() else { return };
    let f = &b.port;
    let key = described(3, 128, 256, 1, 1, 28);
    let (first, next, last) = (File::new(key, 5), File::new(key, 6), File::new(key, 7));
    let mut memory = first.tiled.clone();
    let at = memory.as_ptr() as u64;
    let handle = f.plain(at, &key).unwrap();
    // The frame that first shows it waits, as does each view of that frame.
    f.view(handle, 11, 1, None);
    f.settle();
    for turn in 2..4 {
        assert!(matches!(f.view(handle, 11, turn, None), Seen::Here { coming: true, .. }));
        f.settle();
    }
    b.said();
    let looked = f.counts.plain.load(Relaxed);
    for turn in 4..14 {
        f.frame();
        assert!(matches!(f.view(handle, 11, turn, None), Seen::Here { coming: false, .. }));
        f.settle();
        assert!(b.said().is_empty(), "the slot is not written anew for the same bytes");
    }
    assert_eq!(f.counts.plain.load(Relaxed), looked + 10);
    // Written without a word: the look still finds it, and the slot is told.
    memory.copy_from_slice(&next.tiled);
    f.frame();
    assert!(matches!(f.view(handle, 11, 14, None), Seen::Here { coming: false, .. }));
    f.settle();
    b.holds(handle, &next, 0);
    assert!(matches!(b.said().as_slice(), [(11, 14, Some(_), false)]));
    // The title says that it wrote while such a look is on its way, before it has begun and after: that one is waited for.
    f.frame();
    f.view(handle, 11, 15, None);
    memory.copy_from_slice(&last.tiled);
    f.memory_written(at);
    assert!(matches!(f.seen(handle, None), Seen::Here { coming: true, .. }));
    f.settle();
    b.holds(handle, &last, 0);
    f.view(handle, 11, 16, None);
    let load = lock(&f.loads.0).pop_front().unwrap();
    f.books().get(handle).unwrap().own.as_mut().unwrap().begun = true;
    assert!(matches!(f.seen(handle, None), Seen::Here { coming: false, .. }));
    f.memory_written(at);
    assert!(matches!(f.seen(handle, None), Seen::Here { coming: true, .. }));
    b.said();
    f.lay(&load);
    assert!(matches!(b.said().as_slice(), [(11, 16, Some(_), true)]), "the slot goes on waiting for the read behind the look");
    f.settle();
    assert!(matches!(b.said().as_slice(), [(11, 16, Some(_), false)]));
    // Another object in its place: the frame of its first view waits again.
    f.memory_left(at);
    f.memory_written(at);
    f.settle();
    memory.copy_from_slice(&first.tiled);
    f.frame();
    assert!(matches!(f.view(handle, 11, 17, None), Seen::Here { coming: true, .. }));
    f.settle();
    b.holds(handle, &first, 0);
    b.quiet();
}

#[test]
fn dynamic_picture_filter_only_accepts_flat_color_images() {
    for format in [27, 28, 29, 87, 90, 91] {
        assert!(dynamic_picture(&described(3, 128, 256, 1, 1, format)));
    }
    for (dim, slices, mips, format) in [(4, 1, 1, 28), (3, 2, 1, 28), (3, 1, 4, 28), (3, 1, 1, 71), (3, 1, 1, 41)] {
        assert!(!dynamic_picture(&described(dim, 128, 256, slices, mips, format)));
    }
    for (index, value) in [(9, 4), (12, 1), (12, 2), (12, 4)] {
        let mut key = described(3, 128, 256, 1, 1, 28);
        key[index] = value;
        assert!(!dynamic_picture(&key));
    }
}

/// What each slot heard last: the texture it shows, and whether it waits for another.
#[derive(Default)]
struct Last(Mutex<[(Option<ID3D12Resource>, bool); 6]>, AtomicU64);

impl Last {
    /// Somebody else has the slot for a while, as a thread that writes a view into it does.
    fn held_up(&self) {
        let n = self.1.fetch_add(1, Relaxed).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 52;
        if n < 512 {
            (0..n * 32).for_each(|_| std::hint::spin_loop());
        }
    }
}

impl Shows for Last {
    fn there(&self, _: u32, _: u32) -> bool {
        true
    }
    fn arrived(&self, slot: u32, _: u32, now: &dyn Fn() -> Seen) {
        self.held_up();
        let its = &mut lock(&self.0)[slot as usize];
        match now() {
            Seen::Here { what, coming } => *its = (what.map(|t| t.resource().clone()), coming),
            Seen::Coming => its.1 = true,
            Seen::Nothing => *its = (None, false),
        }
    }
    fn left(&self, _: u32, _: u32) {}
    fn awaited(&self, slot: u32, _: u32, now: &dyn Fn() -> bool) {
        self.held_up();
        let its = &mut lock(&self.0)[slot as usize];
        if now() {
            its.1 = true;
        }
    }
}

/// The title writes a texture again and again while threads bring it. Whenever it pauses, every slot shows what was written last and waits for nothing.
#[test]
fn the_last_word_is_the_last_write() {
    const SLOTS: u32 = 6;
    let Some(gpu) = Gpu::get() else { return };
    let files = Files::new(&gpu.device).expect("the books");
    let last = Arc::new(Last::default());
    let weak: Weak<Last> = Arc::downgrade(&last);
    files.shown_by(weak);
    let port = files.clone();
    let pictures: Vec<File> = (0..2).map(|n| File::new(described(3, 16, 16, 1, 1, 28), 90 + n)).collect();
    let memory = pictures[0].tiled.clone();
    let at = memory.as_ptr() as u64;
    let handle = files.plain(at, &pictures[0].key).expect("a handle");
    for slot in 0..SLOTS {
        files.view(handle, slot, 1, None);
    }
    let stop = AtomicBool::new(false);
    let mut wrong = Vec::new();
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| {
                while !stop.load(Relaxed) {
                    let next = lock(&files.loads.0).pop_front();
                    match next {
                        Some(l) => files.lay(&l),
                        None => std::thread::yield_now(),
                    }
                }
            });
        }
        s.spawn(|| {
            let mut worker = Worker::default();
            while !stop.load(Relaxed) {
                worker.turn(&files.card, &mut |d| files.done(d));
                std::thread::yield_now();
            }
        });
        for n in 0..1500usize {
            for k in 0..1 + n % 4 {
                let new = &pictures[(n + k) % 2].tiled;
                // SAFETY: the test's own memory, which the threads only read through Windows.
                unsafe { std::ptr::copy_nonoverlapping(new.as_ptr(), at as *mut u8, new.len()) };
                port.memory_written(at);
                (0..(n * 7 + k * 13) % 40).for_each(|_| std::hint::spin_loop());
            }
            let right = || {
                let shown = files.books().get(handle).filter(|r| r.flying == 0).and_then(|r| r.shown.clone()).and_then(|t| t.there()).map(|t| t.resource.clone());
                shown.is_some() && lock(&last.0).iter().all(|(what, coming)| !coming && *what == shown)
            };
            let began = Instant::now();
            while !right() && began.elapsed() < Duration::from_millis(500) {
                std::thread::yield_now();
            }
            if !right() {
                wrong.push((n, lock(&last.0).iter().map(|l| l.1).collect::<Vec<_>>()));
                if wrong.len() == 8 {
                    break;
                }
            }
        }
        stop.store(true, Relaxed);
    });
    assert!(wrong.is_empty(), "rounds after which a slot still waited (true) or showed an older one: {wrong:?}");
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn whoever_needs_a_texture_on_its_way_waits_for_it() {
    let Some(b) = Bench::new() else { return };
    let file = File::new(described(3, 1024, 512, 1, 11, 98), 9);
    let (p, f) = (&b.port, &b.port);
    let handle = p.hand_out(&file.range(Kind::Whole, 0, None));
    let began = Instant::now();
    assert!(f.now(handle, None, Duration::from_secs(5)).is_none() && began.elapsed() < Duration::from_secs(1));
    b.read(handle, 0, &file.tiled, true);
    p.issued(handle);
    std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(20));
            f.settle();
        });
        assert!(f.now(handle, None, Duration::from_secs(5)).is_some());
    });
    assert!(f.now(handle, None, Duration::ZERO).is_some());
    b.quiet();
}

/// Slots are told that their handle is gone in the very frame they were before, and frames in which none leaves do not need the books.
#[test]
fn frames_with_nothing_to_tell_do_not_wait_for_the_books() {
    let Some(b) = Bench::new() else { return };
    let file = File::new(described(3, 64, 64, 1, 7, 98), 10);
    let (p, f) = (&b.port, &b.port);
    let left = || std::mem::take(&mut *lock(&b.slots.left));
    let show = |slot| {
        let handle = p.hand_out(&file.range(Kind::Whole, 0, None));
        f.view(handle, slot, 1, None);
        handle
    };
    let (first, second) = (show(1), show(2));
    f.frame();
    p.release(first);
    f.frame();
    f.frame();
    p.release(second);
    for n in 3..FRAMES {
        f.frame();
        assert!(left().is_empty(), "{n} frames after");
    }
    f.frame();
    assert_eq!(left(), [(1, 1)]);
    f.frame();
    assert!(left().is_empty());
    f.frame();
    assert_eq!(left(), [(2, 1)]);
    assert_eq!(f.first_left.load(Relaxed), u64::MAX);
    if files_opt2() {
        let books = f.books();
        std::thread::scope(|s| {
            s.spawn(|| f.frame()).join().expect("a frame");
        });
        drop(books);
    }
    b.quiet();
}

/// What the processor looks into is there as soon as no read is open, whichever thread brought the last slice.
#[test]
fn the_processors_image_is_there_when_the_reads_are_over() {
    let Some(b) = Bench::new() else { return };
    let (p, f) = (&b.port, &b.port);
    for (n, slices) in [1u32, 6].into_iter().cycle().take(12).enumerate() {
        let file = File::new(described(3, 256, 256, slices, 9, 98), 40 + n as u32);
        let want: Vec<u8> = (0..slices).flat_map(|s| file.pieces[&(0, s)].clone()).collect();
        let handle = p.hand_out(&Range { cpu_read: true, ..file.range(Kind::InPlace, 0, None) });
        let reads: Vec<_> = (0..slices)
            .map(|s| {
                let (from, to) = file.levels(0, 9, s);
                (p.read_into(handle, from, to - from) as usize, &file.tiled[from as usize..to as usize])
            })
            .collect();
        p.issued(handle);
        assert!(p.cpu_image(handle).is_none());
        std::thread::scope(|s| {
            for &(at, bytes) in &reads {
                let b = &b;
                s.spawn(move || {
                    let Landing::Texture(memory, 0) = b.port.landing(at, bytes.len()) else { panic!("no place") };
                    // SAFETY: memory of the read, whose only request this is.
                    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
                    b.port.bytes_landed(&memory, 0, bytes.len(), true);
                });
            }
            while p.reads_pending(handle) {
                std::hint::spin_loop();
            }
            let image = p.cpu_image(handle).expect("an image");
            assert_eq!((image.width, image.height, image.depth), (256, 256, slices));
            assert!(image.bytes[..] == want[..]);
        });
        f.settle();
        b.holds(handle, &file, 0);
        p.release(handle);
    }
    b.quiet();
}

/// A texture nobody sees yet is shown before megabytes of finer levels that were asked for earlier; both have every byte.
#[test]
fn a_first_view_is_shown_before_finer_levels_asked_for_earlier() {
    let Some(b) = Bench::new() else { return };
    let (p, f) = (&b.port, &b.port);
    let (road, building) = (File::new(described(3, 2048, 2048, 1, 12, 98), 60), File::new(described(3, 256, 256, 1, 9, 98), 61));
    let finer = p.hand_out(&road.range(Kind::InPlace, 1, Some(60)));
    b.read(finer, 0, &road.tiled[..road.layout.bytes_from(1) as usize], true);
    p.issued(finer);
    f.settle();
    f.view(finer, 1, 1, None);
    b.said();

    let (from, to) = road.levels(0, 1, 0);
    p.set_levels(finer, 0);
    b.read(finer, from, &road.tiled[from as usize..to as usize], true);
    p.issued(finer);
    let first = p.hand_out(&building.range(Kind::Whole, 0, Some(61)));
    f.view(first, 2, 1, None);
    b.read(first, 0, &building.tiled, true);
    p.issued(first);
    f.settle();
    let told: Vec<u32> = lock(&b.slots.said).iter().map(|s| s.0).collect();
    assert_eq!(told, if files_opt2() { [2, 1] } else { [1, 2] });
    b.holds(finer, &road, 0);
    b.holds(first, &building, 0);
    b.quiet();
}

/// What a handle had comes out of the books whole, so that nobody lets go of it while they are locked.
#[test]
fn a_texture_nothing_names_is_let_go_of_outside_the_books() {
    let Some(b) = Bench::new() else { return };
    let f = &b.port;
    let file = File::new(described(3, 128, 128, 1, 8, 98), 62);
    let l = Loaded { desc: file.key, memory: file.tiled.as_ptr() as usize, size: file.tiled.len() as u64, row_prefix_len: 64 };
    let handle = f.hand_out_loaded(&l);
    f.settle();
    let tex = b.texture(handle).expect("a texture");
    let mut books = f.books();
    assert!(f.unnamed(&mut books, handle).is_none(), "nobody has said anything of it yet");
    books.get(handle).and_then(|r| r.loaded.as_mut()).expect("a loaded one").told = true;
    let gone = f.unnamed(&mut books, handle).expect("what it had");
    assert!(books.get(handle).is_none());
    drop(books);
    assert!(gone.shown.as_ref().is_some_and(|t| Arc::ptr_eq(t, &tex)));
    let held = Arc::strong_count(&tex);
    drop(gone);
    assert!(Arc::strong_count(&tex) < held);
    assert!(f.unnamed(&mut f.books(), handle).is_none());
    b.quiet();
}

/// The engine's workers spin while they wait. With more of them than processors, whoever needs a texture is still not kept waiting for their turns.
#[test]
fn who_needs_a_texture_does_not_wait_for_threads_that_spin() {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadAffinityMask};
    const ALONE: &str = "TEQUILA_TEST_SPINS";
    if std::env::var_os(ALONE).is_none() {
        // (In a process of its own: the threads go on until it ends, as in the game, and would beside the other tests.)
        let of_this = ["--exact", "render::files::tests::who_needs_a_texture_does_not_wait_for_threads_that_spin", "--test-threads=1", "--nocapture"];
        let ended = std::process::Command::new(std::env::current_exe().unwrap()).args(of_this).env(ALONE, "1").output().unwrap();
        let said = String::from_utf8_lossy(&ended.stdout);
        assert!(ended.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&ended.stderr));
        return;
    }
    let Some(b) = Bench::new() else { return };
    // (One processor stands for all of them: the third one, or the first where there are fewer.)
    let one = if std::thread::available_parallelism().map_or(1, |n| n.get()) > 2 { 4 } else { 1 };
    // SAFETY: the calling thread's own.
    let there = move || assert_ne!(unsafe { SetThreadAffinityMask(GetCurrentThread(), one) }, 0);
    let file = File::new(described(3, 256, 256, 1, 9, 98), 70);
    let memory: Vec<Vec<u8>> = (0..8).map(|_| file.tiled.clone()).collect();
    let all: Vec<u64> = memory.iter().map(|m| b.port.plain(m.as_ptr() as u64, &file.key).expect("a handle")).collect();
    let there_all = || all.iter().all(|&handle| b.port.now(handle, None, Duration::from_secs(5)).is_some());
    for loads in [false, true] {
        let f = b.port.clone();
        std::thread::spawn(move || {
            there();
            if loads { f.work_loads() } else { f.work() }
        });
    }
    assert!(there_all());
    let over = AtomicBool::new(false);
    let mut took = Vec::new();
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| {
                there();
                while !over.load(Relaxed) {
                    std::hint::spin_loop();
                }
            });
        }
        for _ in 0..100 {
            memory.iter().for_each(|m| b.port.memory_written(m.as_ptr() as u64));
            let began = Instant::now();
            assert!(there_all());
            took.push(began.elapsed());
            std::thread::sleep(Duration::from_millis(3));
        }
        over.store(true, Relaxed);
    });
    took.sort_unstable();
    println!("half {:?}, 95 of 100 {:?}, the longest {:?}", took[50], took[94], took[99]);
    // (A few may stand behind another test's work.)
    assert!(took[94] < Duration::from_millis(20), "{took:?}");
    b.quiet();
}

#[test]
fn landed_pieces_are_counted_once() {
    let mut l = Landed::default();
    for (from, to, all) in [(10, 20, 10), (30, 40, 20), (15, 32, 30), (0, 10, 40), (0, 40, 40), (50, 60, 50), (40, 50, 60)] {
        l.add(from, to);
        assert_eq!(l.bytes, all, "after {from}..{to}");
    }
    assert_eq!(l.pieces, BTreeMap::from([(0, 60)]));
}

#[test]
fn blocks_of_memory_are_used_again() {
    let all = Arc::new(Blocks::default());
    let at = {
        let b = all.take(5000);
        // SAFETY: as many bytes as were asked for.
        unsafe { std::ptr::write_bytes(b.at as *mut u8, 7, 5000) };
        b.at
    };
    assert_eq!((all.take(8192).at, lock(&all.0).1), (at, 0));
    let other = all.take(1);
    assert_ne!(other.at, at);
    drop(other);
    assert_eq!(lock(&all.0).1, 8192 + 4096);
}

#[test]
fn kept_textures_are_capped_by_vram_tier_pressure_and_override() {
    const MIB: u64 = 1 << 20;
    const GIB: u64 = 1 << 30;
    // User's 16 GB RTX 4080 SUPER case: previously allowed 3,913 MiB kept; now capped at 768 MiB.
    assert_eq!(kept_most(Some((14_808 * MIB, 13_512 * MIB)), 73 * MIB, 3_612 * MIB, 0, None), 768 * MIB);
    // 8 GB card caps at 256 MiB.
    assert_eq!(kept_most(Some((7_200 * MIB, 4_000 * MIB)), 0, 500 * MIB, 0, None), 256 * MIB);
    // 24 GB card caps at 1,536 MiB when plenty of room exists.
    assert_eq!(kept_most(Some((22_000 * MIB, 10_000 * MIB)), 0, 2_000 * MIB, 0, None), 1_536 * MIB);
    // Tight VRAM pressure lowers the limit below the cap, down to 0 when over budget - reserve.
    assert_eq!(kept_most(Some((14_000 * MIB, 14_000 * MIB)), 0, 2_500 * MIB, 0, None), 500 * MIB);
    assert_eq!(kept_most(Some((14_000 * MIB, 14_000 * MIB)), 0, 1_500 * MIB, 0, None), 0);
    // Shared/beside spill reduces room below the cap.
    assert_eq!(kept_most(Some((14_808 * MIB, 13_512 * MIB)), 73 * MIB, 3_612 * MIB, 2_500 * MIB, None), 433 * MIB);
    // Manual LARP_KEPT_MIPS_MB overrides the tier cap while still respecting room.
    assert_eq!(kept_most(Some((14_808 * MIB, 13_512 * MIB)), 73 * MIB, 3_612 * MIB, 0, Some("0")), 0);
    assert_eq!(kept_most(Some((14_808 * MIB, 13_512 * MIB)), 73 * MIB, 3_612 * MIB, 0, Some("512")), 512 * MIB);
    assert_eq!(kept_most(Some((14_808 * MIB, 13_512 * MIB)), 73 * MIB, 3_612 * MIB, 0, Some("2048")), 2_048 * MIB);
    assert_eq!(kept_most(Some((14_808 * MIB, 14_500 * MIB)), 0, 1_000 * MIB, 0, Some("2048")), 0);
    // Unknown DXGI budget falls back to UNTOLD and honors manual override.
    assert_eq!(kept_most(None, 0, 0, 0, None), GIB);
    assert_eq!(kept_most(None, 0, 0, 0, Some("512")), 512 * MIB);
}

#[test]
fn the_threads_of_loading_go_first_unless_it_is_refused() {
    assert!([None, Some(""), Some("1"), Some("on")].into_iter().all(loads_go_first));
    assert!(!["0", " Off ", "false", "NO"].into_iter().any(|v| loads_go_first(Some(v))));
}
