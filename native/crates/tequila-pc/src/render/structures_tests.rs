//! Structures from the engine's records to what rays hit in them: built, brought up to date, made smaller, traced, and the corners of what was
//! hit looked up.
use super::super::super::card::{Radeon, TEST_RADEON};
use super::super::super::rays::{ALLOW_COMPACTION, ALLOW_UPDATE, Inputs, TOP};
use super::super::super::records;
use super::*;

#[test]
fn missing_build_scratch_warns_without_returning_a_gpu_address() {
    use super::super::structures::{build_scratch, reset_build_scratch};

    let mut bench = None;
    assert_warns("missing scratch for a ray structure build", || {
        assert!(build_scratch(&mut bench).is_err());
    });
    assert_warns("missing scratch after inline ray structure builds", || reset_build_scratch(&mut bench));
    assert!(bench.is_none());
}

const TRACES: u64 = 0x7ace;
/// A ray for each of eight places along x, two apart. For each: how far away it hit and what (a hundred numbers of instances, geometries and
/// triangles), and the hit triangle's corners as they are kept in the pool.
const RAYS: &str = "
    RaytracingAccelerationStructure scene : register(t248, space1);
    RWByteAddressBuffer places : register(u248, space1);
    RWByteAddressBuffer pool : register(u254, space1);
    RWByteAddressBuffer o : register(u4, space1);
    [numthreads(8, 1, 1)] void main(uint n : SV_DispatchThreadID) {
        RayDesc ray;
        ray.Origin = float3(2 * n + 0.25, 0.25, -10);
        ray.Direction = float3(0, 0, 1);
        ray.TMin = 0;
        ray.TMax = 1000;
        RayQuery<RAY_FLAG_FORCE_OPAQUE> q;
        q.TraceRayInline(scene, 0, 0xff, ray);
        q.Proceed();
        uint2 hit = 0;
        float3 corner[3] = { float3(0, 0, 0), float3(0, 0, 0), float3(0, 0, 0) };
        uint all = 0;
        if (q.CommittedStatus() == COMMITTED_TRIANGLE_HIT) {
            uint g = q.CommittedGeometryIndex(), t = q.CommittedPrimitiveIndex();
            hit = uint2(asuint(q.CommittedRayT()), q.CommittedInstanceID() * 10000 + g * 100 + t);
            uint at = places.Load(4 * q.CommittedInstanceIndex());
            if (at == 0xffffffff) all = 0xffffffff;
            else {
                uint count = pool.Load(at), first = pool.Load(at + 4 + 4 * g);
                all = pool.Load(at + 4 + 4 * count);
                for (uint c = 0; c < 3; ++c) corner[c] = asfloat(pool.Load3(at + 4 * (count + 2) + 36 * (first + t) + 12 * c));
            }
        }
        o.Store2(48 * n, hit);
        o.Store(48 * n + 8, all);
        for (uint c = 0; c < 3; ++c) o.Store3(48 * n + 12 + 12 * c, asuint(corner[c]));
    }";

#[derive(Debug, PartialEq, Clone, Copy)]
struct Hit {
    far: f32,
    what: u32,
    all: u32,
    corners: [[f32; 3]; 3],
}
const MISS: Hit = Hit { far: 0.0, what: 0, all: 0, corners: [[0.0; 3]; 3] };

/// Where the test has its things, behind [`HIGH`].
const INSTANCES: u64 = HIGH + 0x4000;
const SIZES: u64 = RESULTS + 0x4000;

struct Scene {
    d: Desk,
    program: usize,
}

impl Scene {
    // Parallel scenes must not overwrite one another's memory-mapped test packs.
    fn new(pack_name: &str) -> Option<Scene> {
        let code = compiled("cs_6_6", RAYS)?;
        let data = Data {
            stage: COMPUTE,
            roots: [vec![], vec![248], vec![ROOT_UAV, 248, 254]],
            raw_srvs: vec![[248, u32::from(TABLE_A), 1, 1]],
            ..Data::default()
        };
        let object = Object { programs: vec![(5, TRACES)], parts: vec![] };
        let mut d = Desk::new(pack_name, &[(TRACES, 3, 0, data.written(), code)], &[object])?;
        let table = d.layout(2, &[(3, 1)], &[], &[]);
        let program = d.m.take(0x130);
        put(program + 0x108, [0xffu8, 0xff, TABLE_A, 0xff]);
        put(program + 0xe8 + 16, table);
        put(program + 0x10e, [CONSTANTS, 1]);
        put(program + 0x112, [ROOT_UAV, 1]);
        put(program + 0x120, 1usize);
        d.set(at::PROGRAM, program);
        let (_, _, _, unordered) = Pipe::Compute.values();
        d.set(unordered, RESULTS);
        Some(Scene { d, program })
    }

    /// A geometry of triangles in the engine's own words.
    fn geometry(&self, formats: [u32; 2], counts: [u32; 2], transform: u64, numbers_at: u64, corners_at: u64, stride: u64) -> [u64; 7] {
        let both = |a: [u32; 2]| u64::from(a[0]) | u64::from(a[1]) << 32;
        [1 << 32, transform, both(formats), both(counts), numbers_at, corners_at, stride]
    }

    /// The engine's record of a structure, and memory for it as the engine takes it.
    fn record(&mut self, flags: u32, geometries: &[[u64; 7]], size_to: usize) -> (usize, u64) {
        let list = self.d.m.take(56 * geometries.len());
        geometries.iter().enumerate().for_each(|(i, g)| put(list + 56 * i, *g));
        self.record_of(Inputs::new(1, flags, geometries.len() as u32, list as u64), size_to)
    }

    fn record_of(&mut self, of: Inputs, size_to: usize) -> (usize, u64) {
        let record = self.d.m.take(0x40);
        put(record + 0x20, size_to);
        put(record + 0x28, of);
        // SAFETY: what was just written.
        let sizes = unsafe { self.d.r.rays.sizes_of(record + 0x28) };
        put(record, sizes);
        (record, self.d.r.rays.take(sizes[0]).expect("memory for a structure"))
    }

    /// A buffer of the engine's that takes a size.
    fn size_object(&mut self, at: u64) -> usize {
        let object = self.d.m.take(0x40);
        put(object + 0x38, at);
        object
    }

    /// Instances (an identity moved along x, its number, its structure) and a structure of them, bound to the program.
    fn top(&mut self, instances: &[(f32, u32, u64)]) {
        for (i, &(x, number, of)) in instances.iter().enumerate() {
            let rows = [1.0, 0.0, 0.0, x, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0].map(f32::to_bits);
            let mut words = rows.to_vec();
            words.extend([number | 0xff << 24, 0, of as u32, (of >> 32) as u32]);
            self.d.write(INSTANCES + 64 * i as u64, &words);
        }
        let (record, to) = self.record_of(Inputs::new(TOP, 8, instances.len() as u32, INSTANCES), 0);
        // SAFETY: records of the test's.
        unsafe { self.d.rec.build(&[record], &[to], &[]) };
        self.show(to);
    }

    /// The view of a structure, bound to the program.
    fn show(&mut self, at: u64) {
        let mut desc = [0u32; 10];
        (desc[1], desc[4], desc[5]) = (11, at as u32, (at >> 32) as u32);
        let words = records::of_object(false, Name::default(), Some(&desc), records::NOWHERE).expect("a view of a structure");
        assert_eq!(records::structure_of(&words), Some(at));
        let record = self.d.m.of(words);
        self.d.bind(0, 3, record);
        self.d.raise(engine::DISPATCH_MASK);
    }

    fn hits(&mut self) -> Vec<Hit> {
        // SAFETY: the context is as the engine leaves it before a dispatch, and this is its thread.
        unsafe { self.d.rec.dispatch([1, 1, 1], None) };
        let float = |w: &u32| f32::from_bits(*w);
        let hit = |w: &[u32]| Hit { far: float(&w[0]), what: w[1], all: w[2], corners: std::array::from_fn(|c| std::array::from_fn(|i| float(&w[3 + 3 * c + i]))) };
        self.d.results(96).chunks(12).map(hit).collect()
    }
}

/// A triangle over the first ray's place, `x` to the right, `z` away, with its corners in this order.
fn corners(x: f32, z: f32) -> [[f32; 3]; 3] {
    [[x, 0.0, z], [x + 1.0, 0.0, z], [x, 1.0, z]]
}
fn hit(what: u32, z: f32, all: u32, x: f32) -> Hit {
    Hit { far: z + 10.0, what, all, corners: corners(x, z) }
}

/// Builds that end with their list run beside the ones that follow. By then the card may have other corners where they were, and the instances may
/// be others: they are of what was there when the engine asked for them.
#[test]
fn builds_beside_the_graphics_queue_are_of_what_was_there() {
    let Some(mut s) = Scene::new("rays-beside") else { return };
    let floats = |c: [[f32; 3]; 3]| c.iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>();
    let counts = |s: &Scene| {
        let c = &s.d.r.rays.counts;
        [&c.apart, &c.in_line, &c.copied].map(|c| c.load(Relaxed))
    };
    let (plain, numbers) = (HIGH + 0x100, HIGH + 0x400);
    s.d.write(plain, &floats(corners(0.0, 5.0)));
    s.d.write(numbers, &[1 << 16, 2]);
    let one = s.geometry([57, 6], [3, 3], 0, numbers, plain, 12);
    let size = s.size_object(SIZES);
    let (a, a_at) = s.record(ALLOW_UPDATE | ALLOW_COMPACTION | 4, &[one], size);
    let space = s.d.r.clone();
    let spoils = move |words: Vec<u32>, at: u64| -> Option<Box<dyn FnOnce() + Send>> {
        let r = space.clone();
        // SAFETY: the test's own words, in memory it holds.
        Some(Box::new(move || unsafe { r.space.write(at, words.as_ptr().cast(), 4 * words.len() as u64) }.expect("written")))
    };

    // Of geometry: the corners are elsewhere before the builds run.
    s.d.ran.lock().unwrap().meanwhile = spoils(floats(corners(2.0, 9.0)), plain);
    // SAFETY: records of the test's.
    unsafe { s.d.rec.build(&[a], &[a_at], &[0]) };
    s.d.rec.end();
    assert!(s.d.ran.lock().unwrap().meanwhile.is_none(), "the builds ran in the list itself");
    // (Three numbers of two bytes, and three corners.)
    assert_eq!(counts(&s), [1, 0, 6 + 36]);
    // Of instances, in another list; and one that is used in the list it is asked for in is built there.
    let away: Vec<u32> = [1.0f32, 0.0, 0.0, 6.0].map(f32::to_bits).to_vec();
    s.d.ran.lock().unwrap().meanwhile = spoils(away, INSTANCES);
    s.top(&[(0.0, 1, a_at)]);
    s.d.rec.end();
    assert_eq!(counts(&s)[..2], [2, 0]);
    let of = |got: Vec<Hit>| [(got[0].far, got[0].what), (got[1].far, got[1].what)];
    assert_eq!(of(s.hits()), [(15.0, 10000), (0.0, 0)]);
    assert!(s.d.memory(SIZES, 1)[0] > 0x40, "its smaller size");
    // What lies there by now, built where it is used.
    // SAFETY: as above.
    unsafe { s.d.rec.build(&[a], &[a_at], &[1]) };
    s.top(&[(0.0, 2, a_at)]);
    assert_eq!(of(s.hits()), [(0.0, 0), (19.0, 20000)]);
    assert_eq!(counts(&s)[..2], [2, 1]);
    // Without a list to run beside the others they stay in their own.
    // SAFETY: as above.
    unsafe { s.d.rec.build(&[a], &[a_at], &[1]) };
    s.d.ran.lock().unwrap().refuse_next = true;
    s.d.rec.end();
    assert_eq!(counts(&s)[..2], [2, 2]);
    s.d.r.whys.lock().unwrap().clear();
    s.d.rec.segment();
    s.d.quiet();
}

/// What is built twice is built one after the other, whether the first waits for its list's end or stands in the same call; and builds that went
/// with a list that was never sent are in nobody's way.
#[test]
fn a_structure_asked_for_twice_is_built_in_order() {
    let Some(mut s) = Scene::new("rays-twice") else { return };
    let floats = |c: [[f32; 3]; 3]| c.iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>();
    // (With `LARP_PC_RT_ASYNC_BUILD=0`, as players have it, nothing waits: then only what rays hit is looked at.)
    let counts = |s: &Scene, want: [u64; 2]| {
        let c = &s.d.r.rays.counts;
        let got = [&c.apart, &c.in_line].map(|c| c.load(Relaxed));
        assert!(!crate::render::recorder::structures::beside_on() || got == want, "{got:?} is not {want:?}");
    };
    let (near, far) = (HIGH + 0x100, HIGH + 0x200);
    s.d.write(near, &floats(corners(0.0, 5.0)));
    s.d.write(far, &floats(corners(0.0, 9.0)));
    let [near, far] = [near, far].map(|at| s.geometry([0, 6], [0, 3], 0, 0, at, 12));
    let (a, at) = s.record(ALLOW_UPDATE | 4, &[near], 0);
    let (b, other) = s.record(ALLOW_UPDATE | 4, &[far], 0);
    // SAFETY: records of the test's, here and below.
    unsafe { s.d.rec.build(&[a, b, b], &[at, other, at], &[0, 0, 0]) };
    counts(&s, [0, 1]); // The first two make room for the third.
    s.d.rec.end();
    counts(&s, [1, 1]);
    // Across calls: the one that waits is built where the next is asked for.
    unsafe { s.d.rec.build(&[b], &[at], &[1]) };
    unsafe { s.d.rec.build(&[b], &[other], &[1]) };
    counts(&s, [1, 1]); // Different ones wait together.
    unsafe { s.d.rec.build(&[a], &[at], &[1]) };
    counts(&s, [1, 2]);
    s.top(&[(0.0, 1, at), (2.0, 2, other)]);
    let got = s.hits();
    assert_eq!(got[..2], [hit(10000, 5.0, 1, 0.0), hit(20000, 9.0, 1, 0.0)]);
    // As the recorder does with builds whose list does not close.
    s.d.rec.end();
    unsafe { s.d.rec.build(&[b], &[at], &[1]) };
    s.d.rec.apart.clear();
    unsafe { s.d.rec.build(&[b], &[at], &[1]) };
    counts(&s, [1, 3]);
    s.top(&[(0.0, 3, at)]);
    assert_eq!(s.hits()[0], hit(30000, 9.0, 1, 0.0));
    s.d.rec.segment();
    s.d.quiet();
}

#[test]
fn shared_packed_inputs_follow_refits_and_same_address_rebuilds() {
    let Some(mut s) = Scene::new("rays-shared-packed") else { return };
    let (plain, packed) = (HIGH + 0x100, HIGH + 0x404);
    let g = s.geometry([53, 6], [3, 6], 0, packed, plain, 12);
    let [(a, left), (b, right)] = std::array::from_fn(|_| s.record(ALLOW_UPDATE | 4, &[g], 0));
    for frame in 0..4 {
        // Refit moving vertices, then rebuild from different indices at the same
        // address and refit again. Both the ray hit and the pool must follow.
        let z = 3.0 + frame as f32;
        let vertices = [corners(0.0, z), corners(0.0, z + 8.0)].concat();
        s.d.write(plain, &vertices.iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>());
        let first = if frame < 2 { 0 } else { 3 };
        s.d.write(packed, &[1, 1, 0, 0, 0, 0, 0, 1 << 7 | 2 << 14, first | (first + 1) << 16, first + 2]);
        // SAFETY: two distinct destinations, sharing the test's input ranges.
        unsafe {
            if frame % 2 == 0 {
                s.d.rec.unpack(&[left, right], &[a, b]);
            } else {
                s.d.rec.build(&[a, b], &[left, right], &[1, 1]);
            }
        }
        s.top(&[(0.0, 1, left), (2.0, 2, right)]);
        let expected = if frame < 2 { z } else { z + 8.0 };
        assert_eq!(s.hits()[..3], [hit(10000, expected, 1, 0.0), hit(20000, expected, 1, 0.0), MISS]);
        s.d.rec.end();
    }
    let c = &s.d.r.rays.counts;
    let sharing = crate::render::rays::rt_opt();
    // Refits keep their unpacked numbers. A build that shared another's output has none of its own, and unpacks them at its first refit.
    assert_eq!(c.unpacked.load(Relaxed), 4);
    assert_eq!(c.indices_reused.each_ref().map(|n| n.load(Relaxed)), if sharing { [2, 0] } else { [0, 0] });
    assert_eq!(c.repeated_files.load(Relaxed), 2);
    assert_eq!(c.updated.load(Relaxed), 4);
    if crate::render::recorder::structures::beside_on() {
        assert_eq!(c.copied.load(Relaxed), 72 * if sharing { 4 } else { 8 });
    }
    s.d.rec.segment();
    s.d.quiet();
}

/// A burst: hundreds of structures in a call, some brought up to date and some new, with room for all of them kept from the frame before.
#[test]
fn a_burst_of_builds_is_what_was_asked_for_every_frame() {
    let Some(mut s) = Scene::new("rays-burst") else { return };
    const MANY: usize = 300;
    let plain = HIGH + 0x100;
    let mut all = Vec::new();
    for _ in 0..MANY {
        let g = s.geometry([0, 6], [0, 3], 0, 0, plain, 12);
        all.push(s.record(ALLOW_UPDATE | 4, &[g], 0));
    }
    let (records, to): (Vec<usize>, Vec<u64>) = all.into_iter().unzip();
    let mut beside = None;
    for frame in 0..4u32 {
        let z = 3.0 + frame as f32;
        s.d.write(plain, &corners(0.0, z).iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>());
        // SAFETY: records of the test's.
        unsafe { s.d.rec.build(&records, &to, &vec![u8::from(frame != 0); MANY]) };
        s.top(&[(0.0, 1, to[0]), (2.0, 2, to[MANY / 2]), (4.0, 3, to[MANY - 1])]);
        assert_eq!(s.hits()[..4], [hit(10000, z, 1, 0.0), hit(20000, z, 1, 0.0), hit(30000, z, 1, 0.0), MISS]);
        let places: Vec<_> = to.iter().map(|&at| s.d.r.rays.beside(at)).collect();
        assert_eq!(*beside.get_or_insert_with(|| places.clone()), places, "what is kept beside them stays where it is");
        s.d.rec.end();
    }
    let c = &s.d.r.rays.counts;
    assert_eq!([&c.built, &c.updated, &c.anew].map(|c| c.load(Relaxed)), [MANY as u64, 3 * MANY as u64, 0]);
    s.d.rec.segment();
    s.d.quiet();
}

/// The lists a frame's builds are described in serve the next frame, with and without `LARP_PC_STRUCTURES_OPT2`, and rays hit the same.
#[test]
fn staging_is_reused_from_frame_to_frame() {
    use crate::render::recorder::structures::Opt2;
    for (opt2, name) in [(true, "rays-reuse"), (false, "rays-reuse-off")] {
        let Some(mut s) = Scene::new(name) else { return };
        s.d.rec.spare.opt2 = Opt2(opt2);
        // Of one geometry, of 20, and of 40, which is more than was ever kept. The first of each is the nearest.
        const COUNTS: [usize; 3] = [1, 20, 40];
        let place = |i: usize| HIGH + 0x1000 + 48 * i as u64;
        let mut all = Vec::new();
        for count in COUNTS {
            let of: Vec<_> = (0..count).map(|i| s.geometry([0, 6], [0, 3], 0, 0, place(i), 12)).collect();
            all.push(s.record(ALLOW_UPDATE | 4, &of, 0));
        }
        let (records, to): (Vec<usize>, Vec<u64>) = all.into_iter().unzip();
        let mut before = None;
        for frame in 0..5u32 {
            let z = 3.0 + frame as f32;
            for i in 0..COUNTS[2] {
                s.d.write(place(i), &corners(0.0, z + i as f32).iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>());
            }
            // SAFETY: records of the test's.
            unsafe { s.d.rec.build(&records, &to, &[u8::from(frame != 0); 3]) };
            // One that has no memory is refused, and is in nobody's way.
            // SAFETY: as above.
            unsafe { s.d.rec.build(&records[..1], &[HIGH], &[0]) };
            s.top(&[(0.0, 1, to[0]), (2.0, 2, to[1]), (4.0, 3, to[2])]);
            assert_eq!(s.hits()[..4], [hit(10000, z, 1, 0.0), hit(20000, z, 20, 0.0), hit(30000, z, 40, 0.0), MISS]);
            s.d.rec.end();
            let now = s.d.rec.spare.kept();
            if frame > 1 && opt2 {
                assert_eq!(before.as_ref(), Some(&now), "no list is new, and the driver is not asked again but for the 40");
            }
            assert_eq!(now.1.len(), if opt2 { 3 } else { 2 });
            before = Some(now);
        }
        assert_eq!(s.d.r.rays.counts.updated.load(Relaxed), 4 * 3);
        s.d.r.whys.lock().unwrap().retain(|why, _| !why.contains("without memory of ours"));
        s.d.rec.segment();
        s.d.quiet();
    }
}

#[test]
fn rays_hit_what_the_engine_described() {
    rays_hit_what_was_described("rays");
}

/// The same with the care AMD's driver wants, which changes nothing of what is hit.
#[test]
fn rays_hit_what_the_engine_described_on_a_card_of_amds() {
    for (kind, pack_name) in [(Radeon::Rdna2, "rays-rdna2"), (Radeon::Rdna3, "rays-rdna3"), (Radeon::Later, "rays-rdna4")] {
        let _card = OnCard::new(Some(kind));
        rays_hit_what_was_described(pack_name);
    }
}

/// The renderers made on this thread meanwhile think they draw with this card.
struct OnCard(Option<Radeon>);

impl OnCard {
    fn new(kind: Option<Radeon>) -> OnCard {
        OnCard(TEST_RADEON.replace(kind))
    }
}

impl Drop for OnCard {
    fn drop(&mut self) {
        TEST_RADEON.set(self.0);
    }
}

/// VK's #4149 and #4322: making the structures of the game's files smaller of its own accord lost RTX 50 cards. Here nobody does. They are built out of
/// their geometry, even if their record allows a smaller copy no size of one is asked for, and without a size the engine makes none.
#[test]
fn structures_of_the_games_files_are_never_made_smaller() {
    let Some(mut s) = Scene::new("rays-files") else { return };
    let plain = HIGH + 0x100;
    s.d.write(plain, &corners(0.0, 5.0).iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>());
    s.d.write(SIZES, &[77, 78, 77, 78]);
    let one = s.geometry([0, 6], [0, 3], 0, 0, plain, 12);
    let (of_file, own) = (s.size_object(SIZES), s.size_object(SIZES + 8));
    let (a, a_at) = s.record(ALLOW_COMPACTION | 4, &[one], of_file);
    let (b, b_at) = s.record(ALLOW_COMPACTION | 4, &[one], own);
    // SAFETY: records of the test's.
    unsafe {
        s.d.rec.unpack(&[a_at], &[a]);
        s.d.rec.build(&[b], &[b_at], &[0]);
    }
    s.top(&[(0.0, 1, a_at), (2.0, 2, b_at)]);
    assert_eq!(s.hits()[..3], [hit(10000, 5.0, 1, 0.0), hit(20000, 5.0, 1, 0.0), MISS]);
    let sizes = s.d.memory(SIZES, 4);
    assert_eq!(sizes[..2], [77, 78], "nobody wrote a size for the file's");
    assert!(sizes[2] > 0x40 && sizes[3] == 0, "the engine's own has one: {sizes:?}");
    let c = &s.d.r.rays.counts;
    assert_eq!([&c.of_files, &c.built, &c.made_small].map(|c| c.load(Relaxed)), [1, 2, 0]);
    assert!([a_at, b_at].iter().all(|&at| s.d.r.rays.at(at).is_some_and(|(_, built)| built.is_some_and(|b| !b.small))));
    s.d.rec.segment();
    s.d.quiet();
}

/// VK's #3699: on every Radeon a structure of instances is built anew even if an update is asked for, and what it is made of is built before it although
/// nothing was sent in between: the last instance is there as the first is. (Others may update; that is what the first case is for.)
#[test]
fn instances_are_built_anew_on_a_radeon_and_behind_what_they_name() {
    for (kind, pack_name) in [(None, "rays-tops"), (Some(Radeon::Rdna2), "rays-tops2"), (Some(Radeon::Rdna3), "rays-tops3"), (Some(Radeon::Later), "rays-tops4")] {
        let _card = OnCard::new(kind);
        let Some(mut s) = Scene::new(pack_name) else { return };
        assert_eq!(s.d.r.rays.at_once().is_some(), kind == Some(Radeon::Rdna2), "{kind:?}: only RX 6000 cards take few builds at a time");
        // More than one group of builds where they are counted off by four.
        const MANY: usize = 7;
        let place = |i: usize| HIGH + 0x1000 + 48 * i as u64;
        let mut all = Vec::new();
        for i in 0..MANY {
            let g = s.geometry([0, 6], [0, 3], 0, 0, place(i), 12);
            all.push(s.record(ALLOW_UPDATE | 4, &[g], 0));
        }
        let (records, to): (Vec<usize>, Vec<u64>) = all.into_iter().unzip();
        for (i, &at) in to.iter().enumerate() {
            let mut words = [1.0, 0.0, 0.0, 2.0 * i as f32, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0].map(f32::to_bits).to_vec();
            words.extend([i as u32 | 0xff << 24, 0, at as u32, (at >> 32) as u32]);
            s.d.write(INSTANCES + 64 * i as u64, &words);
        }
        let (tops, top) = s.record_of(Inputs::new(TOP, ALLOW_UPDATE | 8, MANY as u32, INSTANCES), 0);
        for frame in 0..3u32 {
            let z = 3.0 + frame as f32;
            for i in 0..MANY {
                s.d.write(place(i), &corners(0.0, z + i as f32).iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>());
            }
            let again = u8::from(frame != 0);
            // SAFETY: records of the test's.
            unsafe {
                s.d.rec.build(&records, &to, &[again; MANY]);
                s.d.rec.build(&[tops], &[top], &[again]);
            }
            if crate::render::recorder::structures::beside_on() {
                let waits: Vec<Vec<bool>> = s.d.rec.apart.iter().map(|group| group.iter().map(|b| b.updates()).collect()).collect();
                assert_eq!(waits, [vec![frame != 0; MANY], vec![frame != 0 && kind.is_none()]], "{kind:?}, frame {frame}");
            }
            s.show(top);
            let mut want: Vec<Hit> = (0..MANY).map(|i| hit(10000 * i as u32, z + i as f32, 1, 0.0)).collect();
            want.push(MISS);
            assert_eq!(s.hits(), want, "{kind:?}, frame {frame}");
            s.d.rec.end();
        }
        s.d.rec.segment();
        s.d.quiet();
    }
}

fn rays_hit_what_was_described(pack_name: &str) {
    let Some(mut s) = Scene::new(pack_name) else { return };
    // Nothing is shown, and then something nobody built: rays hit nothing.
    assert_eq!(s.hits(), [MISS; 8]);
    let unbuilt = s.d.r.rays.take(4096).expect("memory for a structure");
    s.show(unbuilt);
    assert_eq!((s.hits(), s.d.r.rays.counts.early.load(Relaxed)), (vec![MISS; 8], 1));
    s.d.quiet();
    let floats = |c: &[[f32; 3]]| c.iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>();

    // Plain: two triangles in one geometry, and one in another, moved by a transform of the record's (3 to the right and 1 away).
    let (plain, numbers) = (HIGH + 0x100, HIGH + 0x400);
    s.d.write(plain, &floats(&[corners(0.0, 5.0), corners(2.0, 6.0)].concat()));
    s.d.write(numbers, &[1 << 16, 2 | 3 << 16, 4 | 5 << 16]);
    let moved = s.d.m.of([1.0f32, 0.0, 0.0, 4.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0]);
    let first = s.geometry([57, 6], [6, 6], 0, numbers, plain, 12);
    let second = s.geometry([0, 6], [0, 3], moved as u64, 0, plain, 12);
    let flags = ALLOW_UPDATE | ALLOW_COMPACTION | 4;
    let size = s.size_object(SIZES);
    s.d.write(SIZES, &[77, 77]);
    let (a, a_at) = s.record(flags, &[first, second], size);
    // The console's: small corners behind their head (z, y, x in steps), triangles packed in two blocks.
    let small = HIGH + 0x800;
    let head = [1.0f32.to_bits(), 0, (-1f32).to_bits(), 0, 0.5f32.to_bits(), 0.25f32.to_bits(), 1f32.to_bits(), 0];
    let one = |[x, y, z]: [f32; 3]| {
        let n = [((z - 1.0) / 0.5) as u32, (y / 0.25) as u32, (x + 1.0) as u32];
        [n[0] << 8 | n[1] & 0xff, n[2] << 16 | n[1] >> 8]
    };
    s.d.write(small, &head);
    let own: Vec<u32> = [corners(0.0, 3.0), corners(1.0, 4.0)].concat().into_iter().flat_map(one).collect();
    s.d.write(small + 32, &own);
    let packed = HIGH + 0xc04;
    // Two blocks: the numbers of the first begin at 1, those of the second at 4. Triangle 0 from the second, 1 from the first.
    let blocks = [2, 2, 9, 0, 1, 0, 0, 0, 4, 0, 0, 1 << 21 | 1 << 7 | 2 << 14, 1 << 7 | 2 << 14];
    s.d.write(packed, &blocks);
    s.d.write(packed + 52, &[7, 1 | 2 << 16, 3 | 4 << 16, 5]);
    let own = s.geometry([53, 16], [6, 6], 0, packed, small + 32, 8);
    let (b, b_at) = s.record(4, &[own], 0);
    // SAFETY: records of the test's.
    unsafe { s.d.rec.build(&[a, b], &[a_at, b_at], &[0, 0]) };
    s.top(&[(0.0, 1, a_at), (8.0, 2, b_at), (12.0, 3, 0)]);
    let want = [
        hit(10000, 5.0, 3, 0.0),
        hit(10001, 6.0, 3, 2.0),
        // (What is kept is where it lies in its structure: moved by the geometry's transform, not by the instance's.)
        hit(10100, 6.0, 3, 4.0),
        MISS,
        Hit { corners: corners(0.0, 3.0), ..hit(20001, 3.0, 2, 0.0) },
        MISS,
        MISS,
        MISS,
    ];
    // Numbers of the packed ones: block 0 from 1 on: 1, 2, 3 (of 0-based corners 1, 2, 3); block 1 from 4 on.
    let got = s.hits();
    assert_eq!(got[..4], want[..4]);
    assert!(got[4].what / 10000 == 2 && got[4].all == 2, "{:?}", got[4]);
    assert_eq!(got[5..], want[5..]);
    // SAFETY: a program of the test's.
    assert_eq!(unsafe { get::<usize>(s.program + 0x120) }, 1);

    // Its smaller size is where the engine reads it, for the one that can be.
    let size = s.d.memory(SIZES, 2);
    // SAFETY: the record of the test's.
    let whole = unsafe { get::<u64>(a) };
    assert!(size[1] == 0 && size[0] > 0x40 && u64::from(size[0]) <= whole, "{size:?} of {whole}");

    // Moved corners: brought up to date.
    s.d.write(plain, &floats(&corners(0.0, 7.5)));
    // SAFETY: as above.
    unsafe { s.d.rec.build(&[a], &[a_at], &[1]) };
    s.top(&[(0.0, 1, a_at)]);
    let got = s.hits();
    assert_eq!((got[0], got[1], got[2]), (hit(10000, 7.5, 3, 0.0), want[1], hit(10100, 8.5, 3, 4.0)));

    // Made smaller; the first one goes. It can still be brought up to date.
    let small = s.d.r.rays.take(size[0].into()).unwrap();
    // SAFETY: as above.
    unsafe { s.d.rec.make_small(&[a_at], &[small]) };
    s.top(&[(0.0, 4, small)]);
    let got = s.hits();
    assert_eq!((got[0], got[1]), (hit(40000, 7.5, 3, 0.0), Hit { what: 40001, ..want[1] }));
    assert!(s.d.r.rays.given_back(a_at, ""));
    (0..8).for_each(|_| s.d.r.frame());
    s.d.write(plain, &floats(&corners(0.0, 2.0)));
    // SAFETY: as above.
    unsafe { s.d.rec.build(&[a], &[small], &[1]) };
    s.top(&[(2.0, 5, small)]);
    let got = s.hits();
    assert_eq!((got[0], got[1]), (MISS, hit(50000, 2.0, 3, 0.0)));
    s.d.rec.tell();
    let line = s.d.r.rays.line();
    assert!(line.contains("2 built (0 of the game's files, 0 in place of an update), 2 brought up to date, 4 of instances (6 instances), 1 made smaller; 2 buffers unpacked"), "{line}");

    // Instances the card's builder must not see (it may never come back from them): of a structure that was given back, of memory nothing was
    // built in, of an address that is not ours or in the middle of ours, and one that lies nowhere. The good one behind them is hit.
    let unbuilt = s.d.r.rays.take(0x1000).unwrap();
    s.top(&[(0.0, 1, a_at), (0.0, 2, unbuilt), (0.0, 3, HIGH), (0.0, 4, small + 8), (f32::NAN, 5, small), (2.0, 6, small)]);
    let got = s.hits();
    assert_eq!((got[0], got[1]), (MISS, hit(60000, 2.0, 3, 0.0)));
    s.d.rec.segment();
    s.d.quiet();
}

#[test]
fn dynamic_packed_blas_reuses_unpacked_indices_and_update_scratch() {
    let Some(mut s) = Scene::new("rays-dynamic") else { return };
    let floats = |c: &[[f32; 3]]| c.iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>();
    let verts = HIGH + 0x100;
    s.d.write(verts, &floats(&[corners(0.0, 5.0), corners(2.0, 6.0)].concat()));

    // Two packed blocks: block 0 starts at index offset 0 (corners 0, 1, 2), block 1 at 3 (corners 3, 4, 5).
    let packed = HIGH + 0x504;
    let blocks = [2, 2, 0, 0, 0, 0, 0, 0, 3, 0, 0, 1 << 7 | 2 << 14, 1 << 21 | 1 << 7 | 2 << 14];
    s.d.write(packed, &blocks);
    s.d.write(packed + 52, &[1 << 16, 2 | 3 << 16, 4 | 5 << 16]);

    let geom = s.geometry([53, 6], [6, 6], 0, packed, verts, 12);
    let size = s.size_object(SIZES);
    s.d.write(SIZES, &[0, 0]);
    let (rec, at) = s.record(ALLOW_UPDATE | ALLOW_COMPACTION | 4, &[geom], size);

    // Initial build unpacks the packed index buffer once and queries prebuild sizes once.
    // SAFETY: record of the test's.
    unsafe { s.d.rec.build(&[rec], &[at], &[0]) };
    let unpacked_after_build = s.d.r.rays.counts.unpacked.load(Relaxed);
    let asked_after_build = s.d.r.rays.counts.asked.load(Relaxed);
    assert_eq!(unpacked_after_build, 1);

    s.top(&[(0.0, 1, at)]);
    let got = s.hits();
    assert_eq!((got[0], got[1]), (hit(10000, 5.0, 2, 0.0), hit(10001, 6.0, 2, 2.0)));

    // Refit: moved corners, the same indices.
    s.d.write(verts, &floats(&[corners(0.0, 7.5), corners(2.0, 8.5)].concat()));
    let asked_before_refit = s.d.r.rays.counts.asked.load(Relaxed);
    // SAFETY: as above.
    unsafe { s.d.rec.build(&[rec], &[at], &[1]) };
    assert_eq!(s.d.r.rays.counts.unpacked.load(Relaxed), unpacked_after_build, "packed IB should not be unpacked again on refit");
    assert_eq!(s.d.r.rays.counts.asked.load(Relaxed), asked_before_refit, "update scratch size should be cached across refits");
    s.top(&[(0.0, 2, at)]);
    let got = s.hits();
    assert_eq!((got[0], got[1]), (hit(20000, 7.5, 2, 0.0), hit(20001, 8.5, 2, 2.0)));

    // A full rebuild unpacks and asks again.
    let unpacked_before_rebuild = s.d.r.rays.counts.unpacked.load(Relaxed);
    let asked_before_rebuild = s.d.r.rays.counts.asked.load(Relaxed);
    // SAFETY: as above.
    unsafe { s.d.rec.build(&[rec], &[at], &[0]) };
    let unpacked_after_rebuild = s.d.r.rays.counts.unpacked.load(Relaxed);
    assert_eq!(unpacked_after_rebuild, unpacked_before_rebuild + 1, "full rebuild should clear IB cache and re-unpack");
    // Sizes remembered for the same inputs are not asked for again.
    let asks_again = u64::from(!crate::render::recorder::structures::structures_opt());
    assert_eq!(s.d.r.rays.counts.asked.load(Relaxed), asked_before_rebuild + asks_again, "full rebuild should size itself again");
    s.d.rec.segment();

    // Made smaller, what is kept follows it.
    let compact_size = s.d.memory(SIZES, 2)[0];
    assert!(compact_size > 0x40);
    let small = s.d.r.rays.take(compact_size.into()).unwrap();
    // SAFETY: as above.
    unsafe { s.d.rec.make_small(&[at], &[small]) };
    assert!(s.d.r.rays.given_back(at, ""));
    (0..8).for_each(|_| s.d.r.frame());
    s.d.write(verts, &floats(&[corners(0.0, 3.0), corners(2.0, 4.0)].concat()));
    let asked_before_compact_refit = s.d.r.rays.counts.asked.load(Relaxed);
    // SAFETY: as above.
    unsafe { s.d.rec.build(&[rec], &[small], &[1]) };
    assert_eq!(s.d.r.rays.counts.unpacked.load(Relaxed), unpacked_after_rebuild, "cached IB should follow compaction");
    assert_eq!(s.d.r.rays.counts.asked.load(Relaxed), asked_before_compact_refit, "cached update scratch should follow compaction");
    s.top(&[(0.0, 3, small)]);
    let got = s.hits();
    assert_eq!((got[0], got[1]), (hit(30000, 3.0, 2, 0.0), hit(30001, 4.0, 2, 2.0)));
    assert!(s.d.r.rays.counts.asked.load(Relaxed) > asked_after_build);

    // If a full rebuild is recorded into a list that is never handed over (wasted), the next list's refit must re-unpack instead of reusing the
    // unfilled buffer.
    let (rec2, at2) = s.record(ALLOW_UPDATE | 4, &[geom], 0);
    // SAFETY: as above.
    unsafe { s.d.rec.build(&[rec2], &[at2], &[0]) };
    s.d.rec.segment();
    let unpacked_before_wasted = s.d.r.rays.counts.unpacked.load(Relaxed);
    // SAFETY: as above.
    unsafe { s.d.rec.build(&[rec2], &[at2], &[0]) };
    assert_eq!(s.d.r.rays.counts.unpacked.load(Relaxed), unpacked_before_wasted + 1);
    if let Some(open) = s.d.rec.open.take() {
        // SAFETY: test-owned list closed before wasting.
        let _ = unsafe { open.list.Close() };
        s.d.r.lists.waste(open);
    }
    s.d.rec.worked = false;
    s.d.write(verts, &floats(&[corners(0.0, 9.0), corners(2.0, 10.0)].concat()));
    // SAFETY: as above.
    unsafe { s.d.rec.build(&[rec2], &[at2], &[1]) };
    assert_eq!(s.d.r.rays.counts.unpacked.load(Relaxed), unpacked_before_wasted + 2, "refit after an unsubmitted rebuild list must re-unpack");
    s.top(&[(0.0, 4, at2)]);
    let got = s.hits();
    assert_eq!((got[0], got[1]), (hit(40000, 9.0, 2, 0.0), hit(40001, 10.0, 2, 2.0)));

    s.d.rec.segment();
    s.d.quiet();
}
