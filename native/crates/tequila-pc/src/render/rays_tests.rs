//! The memory of structures and its books, sizes, and the programs that unpack geometry against what a processor makes of the same bytes.
//! (Builds and what rays hit: `structures_tests.rs`.)
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{ThreadId, current};

use windows::Win32::Graphics::Direct3D::ID3DDestructionNotifier;

use super::*;
use crate::render::testgpu::{Gpu, committed};

fn rays() -> Option<(Gpu, Rays)> {
    let gpu = Gpu::get()?;
    let rays = Rays::new(&gpu.device, &crate::render::mapper::Mapper::new(&gpu.device).unwrap()).expect("structures for rays");
    Some((gpu, rays))
}

#[test]
fn structures_compaction_and_retired_scratch_stay_bounded_for_a_long_session() {
    let Some((gpu, r)) = rays() else { return };
    let frames = super::super::field::FRAMES;
    let (structures, pool) = (r.structures.bytes(), r.pool.bytes());
    let scratch = own_buffer(&gpu.device, 4096).unwrap();
    let built = Built { flags: ALLOW_COMPACTION, sum: 1, small: false };
    // Model counted ends, including stretches with no allocations. The GPU build and
    // queue ordering themselves are exercised by the recorder and submission suites.
    for frame in 0..100_000 {
        if frame % 10 == 0 {
            let (a, b) = (r.take(4096).unwrap(), r.take(2048).unwrap());
            assert_ne!(r.built(a, built, 256, false), NOWHERE);
            r.made_small(a, b);
            assert!(r.given_back(a, "source") && r.given_back(b, "compacted"));
        }
        r.no_longer(scratch.clone());
        r.frame();
        let retired = r.old.lock().unwrap().len() as u64;
        assert_eq!(retired, (frame + 1).min(frames - 1));
        assert!(r.structures.bytes().0 <= structures.0 + 6144);
        assert!(r.pool.bytes().0 <= pool.0 + 256);
    }
    for _ in 0..frames {
        r.frame();
    }
    assert!(r.old.lock().unwrap().is_empty());
    assert_eq!((r.structures.bytes(), r.pool.bytes()), (structures, pool));
    assert_eq!(r.counts.taken.load(Relaxed), r.counts.given_back.load(Relaxed));
    assert!(gpu.complaints().is_empty());
}

type Old = Mutex<Vec<(u64, ID3D12Resource)>>;

/// Who is told when the card's object itself goes: on which thread, and whether the books of old buffers (if given) were free then.
struct Watch {
    send: Sender<(ThreadId, bool)>,
    old: Option<*const Old>,
}

/// A buffer as big as builds use, that the card has worked with, and whose end is told.
fn watched(gpu: &Gpu, send: &Sender<(ThreadId, bool)>, old: Option<&Old>) -> ID3D12Resource {
    unsafe extern "system" fn gone(data: *mut std::ffi::c_void) {
        // SAFETY: the one call owns the box; whoever gave the books keeps them in place until the buffer is gone.
        let (watch, free) = unsafe {
            let watch = Box::from_raw(data.cast::<Watch>());
            let free = watch.old.is_none_or(|old| (*old).try_lock().is_ok());
            (watch, free)
        };
        let _ = watch.send.send((current().id(), free));
    }
    let buffer = own_buffer(&gpu.device, 4 << 20).unwrap();
    gpu.write_buffer(&buffer, 0, &[7; 256]);
    let data = Box::into_raw(Box::new(Watch { send: send.clone(), old: old.map(std::ptr::from_ref) }));
    // SAFETY: the buffer is alive, and the box is the callback's from here on.
    unsafe { buffer.cast::<ID3DDestructionNotifier>().unwrap().RegisterDestructionCallback(Some(gone), data.cast()) }.expect("its end can be watched");
    buffer
}

fn rays_that_drop(async_drop: bool) -> Option<(Gpu, Rays)> {
    let gpu = Gpu::get()?;
    if std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1") {
        gpu.device.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer");
    }
    let mapper = Mapper::new(&gpu.device).unwrap();
    let r = Rays::on_a_card(&gpu.device, &mapper, crate::render::card::rays_of(&gpu.device), None, async_drop).expect("structures for rays");
    assert_eq!(drop_thread(&r).is_some(), async_drop);
    Some((gpu, r))
}

fn drop_thread(r: &Rays) -> Option<&std::thread::Thread> {
    r.reaper.as_ref().map(|reaper| reaper.thread()).or_else(|| r.drops.as_ref().map(|d| d.worker.thread()))
}

#[test]
fn old_buffers_go_on_a_thread_of_their_own_once_no_list_uses_them() {
    let Some((gpu, r)) = rays_that_drop(true) else { return };
    let worker = drop_thread(&r).unwrap();
    assert_eq!(worker.name(), Some(if Reaper::enabled() { "pc-d3d12-drop" } else { "pc-rays-drop" }));
    let worker = worker.id();
    let (send, seen) = channel();
    (0..4).for_each(|_| r.no_longer(watched(&gpu, &send, None)));
    (1..super::super::field::FRAMES).for_each(|_| r.frame());
    assert_eq!(r.old.lock().unwrap().len(), 4);
    assert!(seen.try_recv().is_err(), "lists may still use them");
    r.frame();
    assert!(r.old.lock().unwrap().is_empty());
    for _ in 0..4 {
        let (thread, _) = seen.recv_timeout(std::time::Duration::from_secs(30)).expect("freed without anybody waiting for it");
        assert_eq!(thread, worker);
    }
    assert_ne!(worker, current().id());
    drop(r);
    assert!(seen.try_recv().is_err());
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn reaper_retries_a_full_queue_without_releasing_scratch_on_the_frame() {
    let Some((gpu, mut r)) = rays_that_drop(false) else { return };
    let (reaper, open) = crate::render::reaper::tests::blocked();
    r.reaper = Some(reaper.clone());
    let (send, seen) = channel();
    r.no_longer(watched(&gpu, &send, None));
    drop(send);
    (0..=super::super::field::FRAMES).for_each(|_| r.frame());
    assert!(seen.try_recv().is_err());
    open.send(()).unwrap();
    reaper.flush();
    r.frame();
    drop(r);
    assert_eq!(seen.try_recv().unwrap(), (reaper.thread().id(), true));
    assert_eq!(seen.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected));
    assert!(gpu.complaints().is_empty());
}

#[test]
fn without_the_thread_old_buffers_go_at_the_frames_end_with_their_books_unlocked() {
    let Some((gpu, r)) = rays_that_drop(false) else { return };
    let (send, seen) = channel();
    (0..4).for_each(|_| r.no_longer(watched(&gpu, &send, Some(&r.old))));
    (1..super::super::field::FRAMES).for_each(|_| r.frame());
    assert!(seen.try_recv().is_err(), "lists may still use them");
    r.frame();
    assert_eq!(seen.try_iter().collect::<Vec<_>>(), [(current().id(), true); 4]);
    assert!(r.old.lock().unwrap().is_empty());
    drop(r);
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn the_variable_says_where_old_buffers_go() {
    let Some((_gpu, r)) = rays() else { return };
    assert_eq!(drop_thread(&r).is_some(), crate::render::dlss_inputs::says("LARP_PC_RAYS_ASYNC_DROP"));
}

/// What was handed to the thread and what still waits for its frame are both gone when the books are.
#[test]
fn no_old_buffer_outlives_the_books() {
    for async_drop in [true, false] {
        let Some((gpu, r)) = rays_that_drop(async_drop) else { return };
        let here = current().id();
        let there = drop_thread(&r).map_or(here, |worker| worker.id());
        let (send, seen) = channel();
        // Three batches that are done with, in frames behind each other, and two buffers that are not.
        for _ in 0..3 {
            (0..2).for_each(|_| r.no_longer(watched(&gpu, &send, None)));
            r.frame();
        }
        (1..super::super::field::FRAMES).for_each(|_| r.frame());
        (0..2).for_each(|_| r.no_longer(watched(&gpu, &send, None)));
        drop(r);
        // (Every buffer alive holds a sender: the channel is closed only when all are gone.)
        drop(send);
        let all: Vec<_> = seen.try_iter().map(|(thread, _)| thread).collect();
        assert_eq!(all, [there, there, there, there, there, there, here, here]);
        assert_eq!(seen.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected), "a buffer is still alive");
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
}

#[test]
fn what_the_thread_has_no_room_for_is_freed_at_once() {
    struct Thing {
        number: usize,
        gone: Sender<(usize, ThreadId)>,
        /// Goes no further until this says so.
        gate: Option<Receiver<()>>,
    }
    impl Drop for Thing {
        fn drop(&mut self) {
            let _ = self.gone.send((self.number, current().id()));
            if let Some(gate) = self.gate.take() {
                let _ = gate.recv();
            }
        }
    }
    let (gone, seen) = channel();
    let (open, gate) = channel();
    let drops = Drops::new().expect("a thread");
    let (worker, here) = (drops.worker.thread().id(), current().id());
    drops.release(vec![Thing { number: 0, gone: gone.clone(), gate: Some(gate) }]);
    // The thread stands in the first one's end; the queue behind it is empty.
    assert_eq!(seen.recv().unwrap(), (0, worker));
    for number in 1..=DROPS_WAITING + 2 {
        drops.release(vec![Thing { number, gone: gone.clone(), gate: None }]);
    }
    assert_eq!(seen.try_iter().collect::<Vec<_>>(), [(DROPS_WAITING + 1, here), (DROPS_WAITING + 2, here)]);
    open.send(()).unwrap();
    drops.finish();
    assert_eq!(seen.try_iter().collect::<Vec<_>>(), (1..=DROPS_WAITING).map(|n| (n, worker)).collect::<Vec<_>>());
}

#[test]
fn memory_goes_to_who_gives_it_back() {
    let Some((gpu, r)) = rays() else { return };
    let quiet = r.structures.bytes().0;
    let a = r.take(1000).unwrap();
    let b = r.take(300).unwrap();
    assert!(r.holds(a) && r.holds(b) && !r.holds(0) && !r.holds(a.wrapping_sub(1 << 40)));
    assert_eq!((a % ALIGN, b % ALIGN, r.at(a), r.at(b), r.at(a + 256)), (0, 0, Some((1000, None)), Some((300, None)), None));
    // It is dealt out again only when no list can use it any more.
    assert!(r.given_back(a, "") && !r.given_back(0x1234_5600, ""));
    assert_eq!(r.at(a), None);
    assert_ne!(r.take(1000).unwrap(), a);
    (0..=super::super::field::FRAMES).for_each(|_| r.frame());
    assert_eq!(r.take(1000).unwrap(), a);

    // A stretch the engine deals out: pieces are its own to give back, the whole is ours.
    let stretch = r.take_stretch(1 << 20).unwrap();
    assert_eq!(r.at(stretch), None);
    assert!(r.piece(stretch, 4096) && r.piece(stretch + 8192, 256) && !r.piece(0x7000, 16));
    assert_eq!(r.at(stretch + 8192), Some((256, None)));
    assert!(r.whereabouts(stretch + 8192 + 128).ends_with("128 bytes into one of 256") && r.whereabouts(stretch + 65536 - 256).contains("dealt out to nobody"));
    assert!(!r.given_back(stretch + 8192, ""), "the engine's books have to hear of it");
    assert!(r.whereabouts(stretch + 8192).contains("dealt out to nobody"));
    assert_eq!(r.at(stretch + 8192), None);
    assert!(r.piece(stretch + 8192, 512));
    assert!(!r.given_back(stretch, ""), "its first piece");
    assert!(r.given_back(stretch, ""), "all of it");
    assert_eq!(r.at(stretch + 8192), None);

    for at in [b, a] {
        r.given_back(at, "");
    }
    (0..=super::super::field::FRAMES).for_each(|_| r.frame());
    // (The second thousand is still taken.)
    assert_eq!(r.structures.bytes().0, quiet + 1024, "{}", r.line());
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// The engine's cubes and quads take their memory through a function that ends the game if it gets no address.
#[test]
fn with_ray_tracing_off_only_who_can_go_on_without_memory_gets_none() {
    let Some((_gpu, mut r)) = rays() else { return };
    assert_eq!([r.room_for(1000, true), r.room_for(1000, false), r.room_for(0, true)], [Some(1000), Some(1000), Some(0)]);
    r.on = false;
    // A quad as the engine describes it: two triangles.
    let quad = triangles([NUMBERS_16, FLOATS_3], [6, 4], 0x1000, 0x2000, 12);
    let of = Inputs { kind: BOTTOM, flags: FAST_TRACE, count: 1, layout: 0, at: std::ptr::from_ref(&quad) as u64 };
    // SAFETY: descriptions of the test's own.
    let bytes = unsafe { r.sizes_of(std::ptr::from_ref(&of) as usize) }[0];
    assert_eq!((bytes, r.room_for(bytes, false)), (0, None), "a piece of the stretch: the engine goes on without");
    let least = r.room_for(bytes, true).expect("the heap for everything");
    let at = r.take(least).unwrap();
    assert!(least > 0 && at != 0 && r.at(at) == Some((least, None)));
    assert!(r.given_back(at, ""), "the engine's own heap does not hear of it");
    assert_eq!([r.room_for(1000, true), r.room_for(1000, false)], [Some(1000); 2], "structures of instances have a size");
}

/// Recorders and the engine's other threads change the books at once: every place in the pool has one owner, and all of it comes back.
#[test]
fn places_beside_a_structure_are_not_lost_between_threads() {
    let Some((gpu, r)) = rays() else { return };
    let quiet = r.pool.bytes().0;
    let is = Built { flags: ALLOW_UPDATE, sum: 7, small: false };
    let shared = r.take(4096).unwrap();
    std::thread::scope(|scope| {
        for n in 0..4u64 {
            let r = &r;
            scope.spawn(move || {
                for i in 0..200 {
                    // One structure for all of them, that needs another size each time; and one of its own that comes and goes.
                    r.built(shared, is, 1000 << ((i + n) % 5), false);
                    let own = r.take(512).unwrap();
                    let place = r.built(own, is, 5000, i % 2 == 0);
                    assert_eq!(r.beside(own), Some(u64::from(place)));
                    assert!(r.given_back(own, ""));
                    assert_eq!(r.built(own, is, 5000, false), NOWHERE, "nobody's: nothing is kept for it");
                }
            });
        }
    });
    assert!(r.given_back(shared, ""));
    (0..=super::super::field::FRAMES).for_each(|_| r.frame());
    assert_eq!(r.pool.bytes().0, quiet);
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn lent_lists_come_back_empty_and_bounded() {
    thread_local!(static LIST: Cell<Vec<u32>> = const { Cell::new(Vec::new()) });
    let first = lend(&LIST, true, |v| {
        v.extend([1, 2, 3]);
        v.as_ptr()
    });
    lend(&LIST, true, |v| assert!(v.is_empty() && v.as_ptr() == first));
    lend(&LIST, false, |v| assert_eq!(v.capacity(), 0));
    lend(&LIST, true, |v| v.reserve(4 * LENT));
    lend(&LIST, true, |v| assert_eq!(v.capacity(), 0, "a big one is not kept"));
}

/// The API's description of a geometry of triangles with the engine's formats in it.
pub(super) fn triangles(formats: [u32; 2], counts: [u32; 2], numbers_at: u64, corners_at: u64, stride: u64) -> Geometry {
    let both = |a: [u32; 2]| u64::from(a[0]) | u64::from(a[1]) << 32;
    Geometry([1 << 32, 0, both(formats), both(counts), numbers_at, corners_at, stride])
}

#[test]
fn what_is_kept_beside_a_structure_follows_it() {
    let Some((_gpu, r)) = rays() else { return };
    let is = Built { flags: ALLOW_COMPACTION, sum: 7, small: false };
    let (a, b) = (r.take(4096).unwrap(), r.take(4096).unwrap());
    // SAFETY: the mapping of the test's own.
    let place = |at: u64| unsafe { ((r.places.cpu + ((at - r.structures.va) / ALIGN * 4) as usize) as *const u32).read() };
    assert_eq!((place(a), r.beside(a)), (NOWHERE, None));
    let first = r.built(a, is, 5000, false);
    assert!(first != 0 && first != NOWHERE);
    assert_eq!((place(a), r.beside(a)), (first, Some(first.into())));
    assert_eq!(r.built(a, is, 4900, false), first, "the same place as long as it serves");
    let more = r.built(a, is, 6000, false);
    assert_ne!(more, first);
    r.made_small(a, b);
    assert_eq!((place(b), r.beside(b), r.beside(a), r.at(b)), (more, Some(more.into()), None, Some((4096, Some(Built { small: true, ..is })))));
    // Built, with nothing kept: the list says so, for those who only ask whether there is a structure. Given back, it says there is none.
    assert_eq!((r.built(b, is, 0, false), place(b)), (NOWHERE, UNKEPT));
    r.given_back(b, "");
    assert_eq!(place(b), NOWHERE);
    assert_eq!(r.built(0x1230_0000, is, 100, false), NOWHERE, "memory of somebody else");
}

#[test]
fn cached_unpacked_ibs_reuse_and_follow_compaction() {
    let Some((gpu, r)) = rays() else { return };
    let (a, b) = (r.take(4096).unwrap(), r.take(4096).unwrap());
    let key = (0x1000, 32, 64, false);
    let list_a = super::super::listing::number();
    let list_b = super::super::listing::number();
    let list_c = super::super::listing::number();

    // Initial build on list_a: allocates and reports cache miss.
    let (va0, hit0) = r.cached_ib(a, 0, key, 256, false, list_a).unwrap();
    assert!(!hit0);
    // Same open list_a sees its own earlier unpack as a hit.
    assert_eq!(r.cached_ib(a, 0, key, 256, true, list_a), Some((va0, true)));
    // A different list_b before list_a has been handed over must miss (list_a may never run or run later).
    let (va_b, hit_b) = r.cached_ib(a, 0, key, 256, true, list_b).unwrap();
    assert!(!hit_b && va_b != va0);

    // Once list_b is handed over, a subsequent list_c hits without re-allocating.
    ran(list_b);
    assert_eq!(r.cached_ib(a, 0, key, 256, true, list_c), Some((va_b, true)));

    // Changed key: misses and allocates a fresh slot on list_c.
    let key2 = (0x2000, 32, 64, true);
    let (va2, hit2) = r.cached_ib(a, 0, key2, 256, true, list_c).unwrap();
    assert!(!hit2 && va2 != va_b);

    // Compaction moves cached entries to the compacted destination, keeping readiness tied to list_c.
    let is = Built { flags: ALLOW_UPDATE | ALLOW_COMPACTION, sum: 9, small: false };
    r.built(a, is, 0, false);
    r.set_update_scratch(a, 512);
    r.made_small(a, b);
    assert_eq!(r.update_scratch(b), 512);
    ran(list_c);
    let list_d = super::super::listing::number();
    assert_eq!(r.cached_ib(b, 0, key2, 256, true, list_d), Some((va2, true)));

    // Clearing drops the cached entry; a subsequent lookup misses.
    r.clear_cached_ibs(b);
    let (_, hit_after_clear) = r.cached_ib(b, 0, key2, 256, true, list_d).unwrap();
    assert!(!hit_after_clear);

    // Giving back releases cached memory after the frame delay.
    assert!(r.given_back(a, "") && r.given_back(b, ""));
    (0..=super::super::field::FRAMES).for_each(|_| r.frame());
    assert_eq!(r.ib_cache.bytes().0, 0);

    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

#[test]
fn a_structure_is_as_big_as_what_the_card_takes_for_it() {
    let Some((gpu, r)) = rays() else { return };
    let size = |g: &[Geometry], flags| {
        let of = Inputs::new(BOTTOM, flags, g.len() as u32, g.as_ptr() as u64);
        // SAFETY: a description and geometries of the test's.
        unsafe { r.sizes_of(std::ptr::from_ref(&of) as usize) }
    };
    let plain = triangles([NUMBERS_16, FLOATS_3], [300, 200], 0x10, 0x20, 12);
    let own = triangles([PACKED, SMALL], [300, 200], 0x10, 0x20, 0x8008);
    assert!(own.packed() && own.small() && own.turned() && own.stride() == 8 && own.triangles() == 100);
    let [result, notes, _] = size(&[plain], FAST_TRACE);
    assert!(result > 4096 && notes > 0 && result % ALIGN == 0, "{result} {notes}");
    assert_eq!(size(&[own], FAST_TRACE), size(&[plain], FAST_TRACE), "the engine's formats are a PC's when it is built");
    assert!(size(&[plain, plain], FAST_TRACE)[0] > result);
    assert_eq!(size(&[plain], FAST_TRACE | 0x100), size(&[plain], FAST_TRACE), "flags a PC does not have");
    // Descriptions behind a list of addresses.
    let list = [&raw const plain as u64, &raw const own as u64];
    let of = Inputs { layout: 1, ..Inputs::new(BOTTOM, 0, 2, list.as_ptr() as u64) };
    // SAFETY: as above.
    assert_eq!(unsafe { of.geometries() }, [plain, own]);
    let tops = Inputs::new(TOP, FAST_BUILD, 500, 0x1000);
    assert_eq!(tops.wanted(), FAST_TRACE);
    assert!(r.sizes(&tops, &[])[0] >= 64 * 500);
    // Numbers change from frame to frame, what it is made of does not.
    let sum = |g: Geometry, flags| Inputs::new(BOTTOM, flags, 1, 0).sum(&[g]);
    let mut moved = plain;
    moved.0[5] += 512;
    assert_eq!(sum(plain, 1), sum(moved, 1));
    moved.0[3] += 3;
    assert!(sum(plain, 1) != sum(moved, 1) && sum(plain, 1) != sum(plain, 5));
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

#[test]
fn hook_and_recorder_share_only_the_devices_exact_prebuild_answers() {
    let Some((gpu, r)) = rays() else { return };
    if !r.on() {
        return;
    }
    let tri = triangles([PACKED, SMALL], [300, 200], 0x10, 0x20, 8);
    for count in [1, 32, 40, 256, 257] {
        let geometry = vec![tri; count];
        let of = Inputs::new(BOTTOM, ALLOW_UPDATE | FAST_TRACE, count as u32, geometry.as_ptr() as u64);
        let want = r.raw_sizes(&of, &geometry);
        let before = r.counts.asked.load(Relaxed);
        // SAFETY: the local description and array stay alive for the hook.
        assert_eq!(unsafe { r.sizes_of(std::ptr::from_ref(&of) as usize) }, want);
        std::thread::scope(|scope| {
            scope.spawn(|| assert_eq!(r.sizes(&of, &geometry), want));
        });
        let cached = rt_v2() && structures_opt() && count <= 256;
        assert_eq!(r.counts.asked.load(Relaxed) - before, if cached { 1 } else { 2 });
    }
    assert!(gpu.complaints().is_empty());
}

/// Numbers that look like chance and are the same every time.
fn chance(seed: &mut u64) -> u32 {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (*seed >> 33) as u32
}

/// Runs one of the programs over bytes: its constants, how many groups, how many words it writes.
fn run(gpu: &Gpu, r: &Rays, which: Program, source: &[u8], words: &[u32], groups: u32, out: usize) -> Vec<u32> {
    let from = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, source.len() as u64 + 16, D3D12_RESOURCE_FLAG_NONE);
    let to = own_buffer(&gpu.device, 4 * out as u64 + 256).unwrap();
    gpu.write_buffer(&from, 0, source);
    // SAFETY: buffers of the test's; a program of ours, with its parameters.
    gpu.run(|l| unsafe {
        l.SetComputeRootSignature(&r.signature);
        l.SetPipelineState(r.program(which));
        l.SetComputeRoot32BitConstants(0, words.len() as u32, words.as_ptr().cast(), 0);
        l.SetComputeRootShaderResourceView(1, from.GetGPUVirtualAddress());
        l.SetComputeRootShaderResourceView(2, from.GetGPUVirtualAddress());
        l.SetComputeRootUnorderedAccessView(3, to.GetGPUVirtualAddress());
        l.Dispatch(groups, 1, 1);
    });
    gpu.read_buffer(&to, 0, 4 * out as u64).chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}

/// A packed buffer as the processor reads it, from what the console's format is: three corners a triangle.
fn unpacked(bytes: &[u8], count: u32, most: u32, turned: bool) -> Vec<u16> {
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let (blocks, described) = ((word(0) & 0x1ffff) as usize, word(4));
    let (list, numbers) = (12 + 16 * blocks, 12 + 16 * blocks + 4 * described as usize);
    (0..count)
        .flat_map(|t| {
            if t >= described {
                return [0; 3];
            }
            let w = word(list + 4 * t as usize);
            let block = (w >> 21) as usize;
            if block >= blocks {
                return [0; 3];
            }
            let record = 12 + 16 * block;
            let first = ((word(record) >> 14 & 1) << 16 | word(record + 4) & 0xffff) as usize;
            let mut c = [0, 7, 14].map(|shift| {
                let at = numbers + 2 * (first + (w >> shift & 0x7f) as usize);
                u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
            });
            if turned {
                c.swap(0, 2);
            }
            if c.iter().any(|&c| u32::from(c) >= most) { [0; 3] } else { c }
        })
        .collect()
}

#[test]
fn packed_triangles_come_out_as_they_were_put_in() {
    let Some((gpu, r)) = rays() else { return };
    let mut seed = 7;
    for (blocks, described, count, turned, shift) in [(3u32, 77u32, 77u32, false, 0usize), (9, 1001, 1001, true, 12), (2, 20, 31, false, 4), (300, 5000, 5000, false, 8), (0, 0, 5, true, 0)] {
        // Each block has places for 128 numbers; one of them lies past 65,536.
        let numbers = if blocks == 300 { 70_000 } else { 128 * blocks.max(1) };
        let mut bytes = vec![0u8; shift];
        let mut words = vec![blocks | 0xabc << 17, described, chance(&mut seed)];
        for b in 0..blocks {
            let first = if b == 299 { 66_000 } else { 128 * b };
            words.extend([(first >> 16) << 14 | 0x3fff, first & 0xffff | 0x7777 << 16, chance(&mut seed), chance(&mut seed)]);
        }
        for t in 0..described {
            // (One triangle names a block that is not there.)
            let block = if t == 3 { 2047 } else { chance(&mut seed) % blocks };
            words.push((0..3).fold(block << 21, |w, i| w | (chance(&mut seed) & 0x7f) << (7 * i)));
        }
        bytes.extend(words.iter().flat_map(|w| w.to_le_bytes()));
        bytes.extend((0..numbers).flat_map(|_| ((chance(&mut seed) % 2000) as u16).to_le_bytes()));
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        let most = 1990;
        let want = unpacked(&bytes[shift..], count, most, turned);
        let out = 3 * count.div_ceil(2) as usize;
        let constants = [count, shift as u32, bytes.len() as u32, most, u32::from(turned)];
        let got: Vec<u16> = run(&gpu, &r, Program::Triangles, &bytes, &constants, count.div_ceil(128), out).iter().flat_map(|w| [*w as u16, (*w >> 16) as u16]).collect();
        assert!(got[..want.len()] == want, "{blocks} blocks, {described} triangles");
        // The bytes end early: nothing is read behind them, and what is missing is nothing.
        let end = (shift + 12 + 16 * blocks as usize + 4 * described as usize) as u32;
        let none = run(&gpu, &r, Program::Triangles, &bytes, &[count, shift as u32, end, most, 0], count.div_ceil(128), out);
        assert!(none.iter().all(|&w| w == 0));
    }
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

#[test]
fn small_corners_come_out_where_they_were() {
    let Some((gpu, r)) = rays() else { return };
    let mut seed = 11;
    for (order, stride, shift) in [(0u32, 8usize, 0usize), (1, 8, 4), (2, 12, 8), (77, 20, 12)] {
        let (begin, step) = ([-100.5f32, 20.25, 3.0], [1.0f32 / 1024.0, 0.5, 0.125]);
        let count = 150;
        let mut bytes = vec![0u8; shift];
        let head = [begin[0].to_bits(), begin[1].to_bits(), begin[2].to_bits(), order, step[0].to_bits(), step[1].to_bits(), step[2].to_bits(), 9];
        bytes.extend(head.iter().flat_map(|w| w.to_le_bytes()));
        let mut want = Vec::new();
        for _ in 0..count {
            let n = [chance(&mut seed) >> 8 & 0xff_ffff, chance(&mut seed) & 0xff_ffff, chance(&mut seed) & 0xffff];
            let at = bytes.len();
            bytes.extend((n[0] << 8 | n[1] & 0xff).to_le_bytes());
            bytes.extend((n[2] << 16 | n[1] >> 8).to_le_bytes());
            bytes.resize(at + stride, 0xcc);
            let p: [f32; 3] = std::array::from_fn(|i| n[i] as f32 * step[i] + begin[i]);
            want.extend(match order {
                0 => [p[2], p[1], p[0]],
                1 => [p[1], p[2], p[0]],
                _ => p,
            });
        }
        let got = run(&gpu, &r, Program::Corners, &bytes, &[count, shift as u32, bytes.len() as u32, stride as u32, 0], count.div_ceil(64), want.len());
        for (i, (got, want)) in got.iter().map(|&w| f32::from_bits(w)).zip(&want).enumerate() {
            assert!((got - want).abs() <= want.abs() * 1e-6, "number {i} of order {order}: {got} is not {want}");
        }
    }
    // What is no number, or nowhere near a world, is none, whole.
    let head = [0f32.to_bits(), f32::NAN.to_bits(), 0, 2, 1f32.to_bits(), 1f32.to_bits(), 1f32.to_bits(), 0];
    let bytes: Vec<u8> = head.iter().chain(&[0u32, 0]).flat_map(|w| w.to_le_bytes()).collect();
    let got = run(&gpu, &r, Program::Corners, &bytes, &[1, 0, bytes.len() as u32, 8, 0], 1, 3);
    assert!(got.iter().all(|&w| f32::from_bits(w).is_nan()), "{got:x?}");
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// A card that builds structures but traces from no ordinary program (DXR 1.0), and one with no ray tracing at all: the engine gets memory for the
/// structures it insists on, nothing is built, and there is an address for "no scene".
#[test]
fn a_card_without_rays_has_room_for_what_nobody_builds() {
    let Some(gpu) = Gpu::get() else { return };
    for tier in [0, D3D12_RAYTRACING_TIER_1_0.0] {
        let r = Rays::on_a_card(&gpu.device, &crate::render::mapper::Mapper::new(&gpu.device).unwrap(), tier, None, false).expect("the books of it");
        assert!(!r.on(), "tier {tier}");
        assert!(r.nothing % ALIGN == 0 && r.least > 0 && r.nothing != 0);
        let at = r.take(1000).unwrap();
        assert!(r.holds(at) && at != r.nothing && r.at(at) == Some((1000, None)));
        let all = [triangles([0, 6], [0, 3], 0, 0x1000, 12)];
        let sizes = r.sizes(&Inputs::new(BOTTOM, 0, 1, 0), &all);
        assert!(sizes[0] > 0 && (tier != 0 || sizes == [NOBODY; 3]), "tier {tier}: {sizes:?}");
        assert!(r.given_back(at, ""));
    }
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}
