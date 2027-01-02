// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! What a written ray query answers: a small scene on the software adapter,
//! against the triangles met on paper. Never on the card.
#![cfg(windows)]

#[allow(dead_code, reason = "shared with the unit tests")]
#[path = "common/build.rs"]
mod build;
#[path = "common/compute.rs"]
mod compute;
#[allow(dead_code, reason = "shared with the unit tests")]
#[path = "common/host.rs"]
mod host;
#[path = "common/queries.rs"]
mod queries;
#[allow(dead_code, reason = "shared with the tests that draw")]
#[path = "common/run.rs"]
mod run;
#[path = "common/scene.rs"]
mod scene;
#[allow(dead_code, reason = "shared with the tests that draw")]
#[path = "common/warp.rs"]
mod warp;

use tequila_ssa_decompiler::write::dxil::Writer;
use queries::{ANSWER, RAY};
use run::Memory;
use scene::INSTANCES;
use std::sync::{Mutex, MutexGuard};

/// One device, one dispatch at a time: the adapter fails where two threads
/// build a scene together.
static ALONE: Mutex<()> = Mutex::new(());

fn with_scene() -> (MutexGuard<'static, ()>, warp::Warp, scene::Scene) {
    let alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut warp = warp::Warp::new();
    let Some(scene) = scene::build(&warp) else { panic!("the software adapter has no ray queries") };
    warp.scene = Some(scene.place);
    (alone, warp, scene)
}

#[derive(Clone, Copy)]
struct Ray {
    from: [f32; 3],
    least: f32,
    along: [f32; 3],
    most: f32,
    mask: u32,
    slot: u32,
}

impl Ray {
    fn words(&self) -> Vec<u32> {
        let floats = [&self.from[..], &[self.least], &self.along, &[self.most]].concat();
        let mut words: Vec<u32> = floats.iter().map(|x| x.to_bits()).chain([self.mask, self.slot]).collect();
        words.resize(RAY as usize, 0);
        words
    }

    /// Whether the console hits anything with it.
    fn good(&self) -> bool {
        self.from.iter().chain(&self.along).all(|x| x.is_finite()) && !self.least.is_nan() && self.least.max(0.0) < self.most
    }
}

/// Rays on both instances, from both sides, some of them none.
fn rays() -> Vec<Ray> {
    let mut all = Vec::new();
    for (x, scale, high) in [(0.0, 1.0, 0.0), (8.0, 1.0, 0.0), (100.0, 2.0, 0.5), (50.0, 1.0, 0.0)] {
        for (u, v) in [(0.2, 0.3), (0.6, 0.2), (0.1, 0.7), (0.7, 0.6)] {
            for (z, along) in [(-2.0, 1.0), (40.0, -0.5)] {
                let from = [x + 4.0 * u * scale, high + 4.0 * v * scale, z];
                let ray = Ray { from, least: 0.0, along: [0.0, 0.0, along], most: 1000.0, mask: 0xFF, slot: 0 };
                all.push(ray);
                all.push(Ray { least: 8.0, along: [0.01, -0.02, along], ..ray });
            }
        }
    }
    let ray = all[0];
    all.extend([0, 1, 2, 0xFFFF_FF01].map(|mask| Ray { mask, ..ray }));
    all.extend([-5.0, f32::NAN, 6.0, 2000.0].map(|least| Ray { least, ..ray }));
    all.extend([-1.0, 0.0, f32::NAN, 9.0].map(|most| Ray { most, ..ray }));
    for strange in [f32::NAN, f32::INFINITY] {
        all.extend((0..3).map(|n| Ray { from: std::array::from_fn(|k| if k == n { strange } else { ray.from[k] }), ..ray }));
        all.extend((0..3).map(|n| Ray { along: std::array::from_fn(|k| if k == n { strange } else { ray.along[k] }), ..ray }));
    }
    // The null view at the end, a slot past it, one that holds no scene.
    all.extend([63, u32::MAX, 9].map(|slot| Ray { slot, ..ray }));
    all
}

#[test]
fn a_query_answers_what_the_ray_hits() {
    let (_alone, warp, _scene) = with_scene();
    let rays = rays();
    let mut wrong = Vec::new();
    for (chosen, limit) in [(false, None), (true, None), (true, Some(3)), (false, Some(0))] {
        let p = queries::program(chosen, limit, false);
        let shader = Writer::default().write(&p, &warp::HOST, &host::OPTIONS).unwrap();
        let input = rays.iter().flat_map(Ray::words).collect();
        let empty = vec![0; rays.len().next_multiple_of(8) * ANSWER as usize];
        let mut memory = Memory { buffers: vec![vec![], input, empty], ..Memory::default() };
        warp.run(&p, &shader, [(rays.len() as u32).div_ceil(8), 1, 1], &mut memory);
        for (n, (ray, got)) in rays.iter().zip(memory.buffers[2].chunks(ANSWER as usize)).enumerate() {
            let meets = ray.good() && (!chosen || ray.slot == 0);
            let wide = |a: [f32; 3]| a.map(f64::from);
            // With no candidate looked at, none is taken.
            let takes = |h: &scene::Hit| limit != Some(0) && h.u < 0.5;
            let limits = [f64::from(ray.least.max(0.0)), f64::from(ray.most)];
            let hit = if meets { scene::nearest(wide(ray.from), wide(ray.along), limits, ray.mask, takes) } else { None };
            let stopped = u32::from(limit == Some(0));
            let mut say = |what: &str| wrong.push(format!("{chosen} {limit:?} ray {n}: {what}, {hit:?}, {got:x?}"));
            if got[0] != u32::from(hit.is_some()) || got[2] != stopped {
                say("another answer");
                continue;
            }
            let Some(h) = hit else { continue };
            let i = &INSTANCES[h.instance];
            let near = |word: u32, x: f64| (f64::from(f32::from_bits(word)) - x).abs() <= 1e-4 * x.abs().max(1.0);
            if !near(got[4], h.time) || !near(got[5], h.u) || !near(got[6], h.v) {
                say("another place");
            }
            let words = [u32::from(h.front), i.id, h.instance as u32, i.contribution, h.geometry, h.primitive];
            if got[7..13] != words {
                say("another triangle");
            }
            for row in 0..3 {
                for column in 0..4 {
                    let same = f64::from(u8::from(row == column));
                    let (to, back) = if column == 3 { (i.moved[row], -i.moved[row] / i.scale) } else { (same * i.scale, same / i.scale) };
                    if !near(got[13 + 4 * row + column], to) || !near(got[25 + 4 * row + column], back) {
                        say("another matrix");
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong\n{}", wrong.len(), wrong.join("\n"));
}

/// The numbers of a hit are those of the triangle where the program asks for
/// them in front of its question for a hit; where nothing was hit the program's
/// own come through. The ray's length is its end then, of a slot that holds no
/// scene too.
#[test]
fn numbers_asked_for_ahead_are_those_of_the_hit_or_the_programs_own() {
    let (_alone, warp, _scene) = with_scene();
    let rays = rays();
    for chosen in [false, true] {
        let p = queries::asked_ahead(chosen);
        let shader = Writer::default().write(&p, &warp::HOST, &host::OPTIONS).unwrap();
        let input = rays.iter().flat_map(Ray::words).collect();
        let empty = vec![0; rays.len().next_multiple_of(8) * ANSWER as usize];
        let mut memory = Memory { buffers: vec![vec![], input, empty], ..Memory::default() };
        warp.run(&p, &shader, [(rays.len() as u32).div_ceil(8), 1, 1], &mut memory);
        let (mut hits, mut misses, mut unasked) = (0, 0, 0);
        for (n, (ray, got)) in rays.iter().zip(memory.buffers[2].chunks(ANSWER as usize)).enumerate() {
            let wide = |a: [f32; 3]| a.map(f64::from);
            let limits = [f64::from(ray.least.max(0.0)), f64::from(ray.most)];
            let scene = !chosen || ray.slot == 0;
            let hit = if ray.good() && scene { scene::nearest(wide(ray.from), wide(ray.along), limits, ray.mask, |_| true) } else { None };
            let said = format!("{chosen} ray {n}: {hit:?}, {got:x?}");
            assert_eq!(got[0], u32::from(hit.is_some()), "{said}");
            let Some(h) = hit else {
                misses += 1;
                unasked += u32::from(!scene);
                assert!((5..).zip(&got[5..37]).all(|(n, &v)| v == queries::first(n)), "{said}");
                assert!(!ray.good() || got[4] == ray.most.to_bits(), "{said}");
                continue;
            };
            hits += 1;
            let i = &INSTANCES[h.instance];
            let near = |word: u32, x: f64| (f64::from(f32::from_bits(word)) - x).abs() <= 1e-4 * x.abs().max(1.0);
            assert!(near(got[4], h.time) && near(got[5], h.u) && near(got[6], h.v), "{said}");
            assert_eq!(got[7..13], [u32::from(h.front), i.id, h.instance as u32, i.contribution, h.geometry, h.primitive], "{said}");
            for (row, moved) in i.moved.iter().enumerate() {
                assert!(near(got[13 + 5 * row], i.scale) && near(got[16 + 4 * row], *moved), "{said}");
                assert!(near(got[25 + 5 * row], 1.0 / i.scale) && near(got[28 + 4 * row], -moved / i.scale), "{said}");
            }
        }
        assert!(hits > 8 && misses > 8 && (unasked > 0) == chosen, "{hits} hits, {misses} misses, {unasked} with no scene");
    }
}

/// Two queries that are one object in the DXIL: the second ray finds nothing
/// of the first, neither its hit nor its flags.
#[test]
fn queries_behind_each_other_answer_each_its_own() {
    let (_alone, warp, _scene) = with_scene();
    let rays = rays();
    let p = queries::behind_each_other();
    let shader = Writer::default().write(&p, &warp::HOST, &host::OPTIONS).unwrap();
    let input = rays.iter().flat_map(Ray::words).collect();
    let empty = vec![0; rays.len().next_multiple_of(8) * queries::TWO as usize];
    let mut memory = Memory { buffers: vec![vec![], input, empty], ..Memory::default() };
    warp.run(&p, &shader, [(rays.len() as u32).div_ceil(8), 1, 1], &mut memory);
    let mut apart = 0;
    for (n, (ray, got)) in rays.iter().zip(memory.buffers[2].chunks(queries::TWO as usize)).enumerate() {
        let find = |takes: fn(&scene::Hit) -> bool| {
            let wide = |a: [f32; 3]| a.map(f64::from);
            let limits = [f64::from(ray.least.max(0.0)), f64::from(ray.most)];
            if ray.good() { scene::nearest(wide(ray.from), wide(ray.along), limits, ray.mask, takes) } else { None }
        };
        let hits = [find(|_| true), find(|h| h.u < 0.5)];
        apart += u32::from(hits[0].map(|h| h.time) != hits[1].map(|h| h.time));
        for (hit, got) in hits.iter().zip(got.chunks(4)) {
            assert_eq!(got[0], u32::from(hit.is_some()), "ray {n}: {hit:?}");
            if let Some(h) = hit {
                let time = f64::from(f32::from_bits(got[1]));
                assert!((time - h.time).abs() <= 1e-4 * h.time.max(1.0) && got[2] == h.primitive, "ray {n}: {hit:?}, {got:x?}");
            }
        }
    }
    assert!(apart > 0, "no ray tells the two apart");
}

/// The numbers of the points of the two triangles of every geometry below.
const CORNERS: [[u32; 3]; 2] = [[10, 39, 31], [31, 39, 5]];
/// The most points of a buffer, with those of another geometry in front.
const POINTS: u32 = 64;
const OF_ANOTHER: u32 = 10;

/// Heap slots of the buffers the records name.
const NUMBERS: u32 = 16;
const PACKED: u32 = 17;
const PLAIN: u32 = 18;
const WIDE: u32 = 19;
const SMALL: u32 = 20;
const DEFORMED: u32 = 24;
const STRANDS: u32 = 25;

fn point(buffer: u32, n: u32) -> [f32; 3] {
    let n = n as f32;
    [1.5 * n + 0.25, 1000.0 * buffer as f32 - n, 100.0 - 2.0 * n]
}

/// Points as three floats, `first` bytes behind the start and `apart` bytes
/// from each other.
fn plain(buffer: u32, first: u32, apart: u32) -> Vec<u32> {
    let mut words = vec![0xFFFF_FFFF; ((first + apart * (POINTS + 1)) / 4) as usize];
    for n in 0..POINTS {
        let at = ((first + apart * n) / 4) as usize;
        words[at..at + 3].copy_from_slice(&point(buffer, n).map(f32::to_bits));
    }
    words
}

/// The numbers a small point is kept in, before the axes change places.
fn whole(n: u32) -> [u32; 3] {
    [1000 * n + 7, 70_000 * n + 300, 300 * n]
}

const MORE: [f32; 3] = [1.0, 2.0, 3.0];
const TIMES: [f32; 3] = [0.5, 0.25, 2.0];

fn small(order: u32) -> Vec<u32> {
    let mut words = vec![0; 40];
    words.extend(MORE.map(f32::to_bits));
    words.push(order);
    words.extend(TIMES.map(f32::to_bits));
    words.push(0);
    for n in 0..POINTS {
        let [x, y, z] = whole(n);
        words.extend([x << 8 | y & 0xFF, y >> 8 | z << 16]);
    }
    words
}
/// The byte of the first small point.
const SMALL_START: u32 = 192;

/// Two triangles, in the second part of a packed list.
fn packed() -> Vec<u32> {
    let numbers: [u32; 4] = [10, 39, 31, 5];
    let mut bytes = vec![0u8; 96];
    let mut put = |at: usize, word: u32| bytes[at..at + 4].copy_from_slice(&word.to_le_bytes());
    // Three parts, so the triangles come 3 * 16 + 12 bytes from the start; two
    // of them, then the numbers.
    put(0, 3);
    put(4, 2);
    // The numbers of part 1 are the list's from the fourth on.
    put(28, 0xFFFF_BFFF);
    put(32, 0xABCD_0004);
    for (n, own) in [[0, 1, 2], [2, 1, 3]].into_iter().enumerate() {
        put(60 + 4 * n, own[0] | own[1] << 7 | own[2] << 14 | 1 << 21);
    }
    put(76, numbers[0] | numbers[1] << 16);
    put(80, numbers[2] | numbers[3] << 16);
    bytes.chunks(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

/// A geometry as its record says it, and what its points are.
#[derive(Debug, Clone, Copy)]
struct Geometry {
    flags: u32,
    packed: bool,
    points: u32,
    normals: u32,
    start: u32,
    apart: u32,
}

impl Geometry {
    fn record(&self) -> Vec<u32> {
        let mut words = vec![0xDEAD_BEEF; 29];
        words[1] = self.flags;
        words[3] = if self.packed { PACKED } else { NUMBERS };
        words[4..9].copy_from_slice(&[self.points, self.normals, if self.packed { 1 << 31 } else { 6 }, self.start, self.apart]);
        words
    }

    fn corners(&self, triangle: u32) -> [[f32; 3]; 3] {
        if self.flags & 0x130 != 0 {
            return [[0.0; 3]; 3];
        }
        let mut numbers = CORNERS[triangle as usize];
        if self.packed && self.flags & 0x40 != 0 {
            numbers.swap(0, 2);
        }
        numbers.map(|n| match (self.flags & 8 != 0, self.normals != 0, self.apart) {
            (true, ..) => point(STRANDS, OF_ANOTHER + n),
            (_, true, _) => point(DEFORMED, OF_ANOTHER + n),
            (.., 8) => {
                let q = whole(n);
                let own: [f32; 3] = std::array::from_fn(|k| MORE[k] + TIMES[k] * q[k] as f32);
                [[2, 1, 0], [1, 2, 0], [0, 1, 2]][(self.points - SMALL) as usize].map(|k: usize| own[k])
            }
            _ => point(self.points, n),
        })
    }
}

/// The points of the triangle come from the buffers its record names, in every
/// form the title has.
#[test]
fn the_points_of_a_hit_are_those_of_its_geometry() {
    let (_alone, mut warp, _scene) = with_scene();
    warp.points = [DEFORMED, STRANDS];
    let mut numbers = vec![0xFFFF; 6];
    numbers.extend(CORNERS.as_flattened());
    warp.others = vec![(NUMBERS, true, numbers), (PACKED, false, packed())];
    warp.others.extend([(PLAIN, false, plain(PLAIN, 64, 12)), (WIDE, false, plain(WIDE, 128, 20))]);
    warp.others.extend((0..3).map(|order| (SMALL + order, false, small(order))));
    warp.others.extend([DEFORMED, STRANDS].map(|slot| (slot, false, plain(slot, 0, 12))));
    let rest = Geometry { flags: 0, packed: false, points: PLAIN, normals: 0, start: 64, apart: 12 };
    let tight = |order| Geometry { packed: true, points: SMALL + order, start: SMALL_START, apart: 8, ..rest };
    let shared = Geometry { points: 0, start: OF_ANOTHER, apart: 0, ..rest };
    let kinds = [
        rest,
        Geometry { points: WIDE, start: 128, apart: 20, flags: 0x40, ..rest },
        tight(0),
        tight(1),
        tight(2),
        Geometry { flags: 0x40, ..tight(2) },
        Geometry { normals: 40, ..shared },
        Geometry { normals: 40, flags: 0x40, packed: true, ..shared },
        Geometry { flags: 8, ..shared },
        Geometry { flags: 12, normals: 40, ..shared },
        // It names slots that hold nothing.
        Geometry { flags: 0x10, points: 999, normals: 7, ..rest },
        Geometry { flags: 0x100, ..rest },
    ];
    let rays: Vec<Ray> = rays().into_iter().filter(|r| r.good() && r.slot == 0).collect();
    let p = queries::program(false, None, true);
    let shader = Writer::default().write(&p, &warp::HOST, &host::OPTIONS).unwrap();
    let mut wrong = Vec::new();
    let mut seen = [[false; 2]; 12];
    for first in 0..kinds.len() {
        // Each record its own kind, and another one in every round.
        let kind = |record: u32| first.wrapping_add(record as usize) % kinds.len();
        let records = (0..32).flat_map(|n| kinds[kind(n)].record()).collect();
        let input = rays.iter().flat_map(Ray::words).collect();
        let empty = vec![0; rays.len().next_multiple_of(8) * ANSWER as usize];
        let mut memory = Memory { buffers: vec![vec![], input, empty, records], ..Memory::default() };
        warp.run(&p, &shader, [(rays.len() as u32).div_ceil(8), 1, 1], &mut memory);
        for (n, got) in memory.buffers[2].chunks(ANSWER as usize).take(rays.len()).enumerate().filter(|(_, got)| got[0] == 1) {
            let (kind, triangle) = (kind(got[10] + got[11]), got[12]);
            seen[kind][triangle as usize] = true;
            let points: Vec<f32> = got[37..46].iter().map(|&w| f32::from_bits(w)).collect();
            if points != kinds[kind].corners(triangle).as_flattened() {
                wrong.push(format!("ray {n}, triangle {triangle} of {:?}: {points:?}, not {:?}", kinds[kind], kinds[kind].corners(triangle)));
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong\n{}", wrong.len(), wrong[..wrong.len().min(8)].join("\n"));
    assert_eq!(seen, [[true; 2]; 12]);
}
