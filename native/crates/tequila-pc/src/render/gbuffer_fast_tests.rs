//! A dense pass of the scene as its recording thread meets it: every batch has objects, records, views and constants of its own, many more of them
//! than fit into the caches of a processor's core. (A test that binds the same few records again and again never waits for memory.)
use super::super::super::bindings::tests::MESH;
use super::super::super::gbuffer_fast as fast;
use super::*;

/// Views of the files' kind, then constants: what a batch's table has.
const VIEWS: usize = 7;
const BLOCKS: usize = 2;
const ENTRIES: usize = VIEWS + BLOCKS;

const TRIANGLES: &str = "
    cbuffer W : register(b0) { uint4 w[1]; };
    cbuffer Batch : register(b128, space1) { float4 batch[4]; };
    ByteAddressBuffer t_tables : register(t252, space1);
    struct V { float4 at : SV_Position; };
    [outputtopology(\"triangle\")] [numthreads(1, 1, 1)] void main(out vertices V v[3], out indices uint3 t[1]) {
        SetMeshOutputCounts(3, 1); t[0] = uint3(0, 1, 2);
        float z = batch[0].x + float(w[0].x) + float(t_tables.Load((w[0].y >> 5) << 2));
        v[0].at = float4(-1, 1, z, 1); v[1].at = float4(3, 1, z, 1); v[2].at = float4(-1, -3, z, 1); }";
const MATERIAL: &str = "
    cbuffer Material : register(b128, space1) { float4 material[4]; };
    Buffer<float4> a : register(t0, space2);
    Buffer<float4> b : register(t1, space2);
    Buffer<float4> c : register(t2, space2);
    Buffer<float4> d : register(t3, space2);
    Buffer<float4> e : register(t4, space2);
    float4 main(float4 at : SV_Position) : SV_Target { return a[0] + b[0] + c[0] + d[0] + e[0] + material[0] * KIND; }";

struct Batch {
    objects: [usize; ENTRIES],
    words: [u32; 2],
    pipeline: usize,
}

struct Scene {
    d: Desk,
    batches: Vec<Batch>,
}

/// The slots of the context the table's entries come from. (Even ones: nothing waits to be brought to the card.)
fn slot(entry: usize) -> usize {
    if entry < VIEWS { 2 + 2 * entry } else { 2 + 2 * (entry - VIEWS) }
}

fn place_of(entry: usize) -> usize {
    8 * slot(entry) + if entry < VIEWS { at::SHADER } else { at::CONSTANT }
}

/// An order that jumps about, so that nothing but asking for it brings what comes next into a cache.
fn shuffled(n: usize) -> Vec<usize> {
    let mut all: Vec<_> = (0..n).collect();
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    for i in (1..n).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        all.swap(i, (seed % (i as u64 + 1)) as usize);
    }
    all
}

fn scene(name: &str, count: usize) -> Option<Scene> {
    let a = u32::from(TABLE_A);
    let mesh = compiled("ms_6_5", TRIANGLES)?;
    let mut programs = vec![(
        0x61,
        4,
        0,
        Data {
            words: vec![[0, u32::from(CONSTANTS), FROM_CONSTANTS, 0], [1, a, TABLE, 0]],
            roots: [vec![128], vec![252], vec![]],
            cbvs: vec![[128, a, VIEWS as u32]],
            ..Data::of(MESH)
        }
        .written(),
        mesh,
    )];
    for kind in 0..2u64 {
        let code = compiled("ps_6_0", &MATERIAL.replace("KIND", &kind.to_string()))?;
        // The first view has a descriptor table of its own, the others share one.
        let srvs = (0..5).map(|n| [n, a, n, 10]).collect();
        programs.push((0x62 + kind, 2, 0, Data { roots: [vec![128], vec![], vec![]], srvs, bundle: 4, cbvs: vec![[128, a, VIEWS as u32 + 1]], ..Data::of(PIXEL) }.written(), code));
    }
    let objects = [0x62, 0x63].map(|pixel| {
        let mut object = drawing(3, pixel, true);
        object.programs[0] = (7, 0x61);
        object.parts.retain(|p| p.0 != 12);
        object
    });
    let mut d = Desk::new(name, &programs, &objects)?;
    let lines = |entries: std::ops::Range<usize>| entries.map(|e| (slot(e) as u32, e as u32)).collect::<Vec<_>>();
    let table = d.layout(ENTRIES as u16, &lines(0..VIEWS), &[], &lines(VIEWS..ENTRIES));
    let layout = d.m.take(0x90);
    put(layout + 0x30, table);
    put(layout + 0x50, [TABLE_A, 0xff, 0xff, 0xff]);
    put(layout + 0x56, [CONSTANTS, 1]);
    d.set(at::LAYOUT, layout);
    let pipelines = [1usize, 2].map(|object| {
        let p = d.m.take(0x40);
        put(p + 0x1d, 0x80u8);
        put(p + 0x38, object);
        p
    });
    d.set(at::TOPOLOGY, 4u32);
    let shape = |format, flags| [3, 0, 0, 0, 8, 0, 8, 1 | 1 << 16, format, 1, 0, 0, flags, 0u32];
    let [colour, depth] = [(28, TARGET), (40, DEPTH)].map(|(format, flags)| api::plain(shape(format, flags), 0));
    let (onto, deep) = (d.onto(0, colour, false, None), d.onto(0, depth, true, None));
    d.set(at::TARGETS, onto);
    d.set(at::TARGET_COUNT, 1u32);
    d.set(at::DEPTH, deep);
    d.set(at::VIEWPORT, [0f32, 0.0, 8.0, 8.0, 0.0, 1.0]);
    d.set(at::SCISSOR, [0i32, 0, 8, 8]);
    d.write(HIGH + 0x8000, &[1; 3]);
    // Objects and records beside those of other batches, places all over the heap.
    let (objects, records) = (shuffled(count * ENTRIES), shuffled(count * BLOCKS));
    let (all, constants) = (d.m.take(count * ENTRIES * 64 + 64).next_multiple_of(64), d.m.take(count * BLOCKS * 64 + 64).next_multiple_of(64));
    let batches = (0..count)
        .map(|n| Batch {
            objects: std::array::from_fn(|e| {
                let object = all + 64 * objects[n * ENTRIES + e];
                if e < VIEWS {
                    let place = ((n * VIEWS + e) as u64 * 148_937 % u64::from(TITLE)) as u32;
                    let v = BufferView { unordered: false, form: Form::Typed { format: 2, texel: 16 }, address: HIGH + 256 * (place as u64 % 64), count: 8, shift: 0, stride: 0 };
                    assert!(d.r.views.buffer(place, &v));
                    put(object + engine::VIEW_RECORD, d.record(place));
                } else {
                    let i = n * BLOCKS + e - VIEWS;
                    let record = constants + 64 * records[i];
                    put(record, constant_record(ARENA + 256 * (i as u64 % 4096), 64));
                    put(object + engine::CONSTANT_RECORD, record);
                }
                object
            }),
            words: [n as u32, 0],
            pipeline: pipelines[n / 8 % 2],
        })
        .collect();
    Some(Scene { d, batches })
}

impl Scene {
    /// What the title does for a batch, and the draw.
    #[inline(never)]
    fn draw(&mut self, n: usize, views: usize) {
        let b = &self.batches[n];
        for (e, &object) in self.batches[views].objects[..VIEWS].iter().chain(&b.objects[VIEWS..]).enumerate() {
            put(self.d.ctx + place_of(e), object);
        }
        put(self.d.ctx + Pipe::Graphics.values().1, b.words);
        put(self.d.ctx + at::PIPELINE, b.pipeline);
        self.d.raise(engine::table_bits(0));
        // SAFETY: the desk's context, on its one thread.
        unsafe { self.d.rec.draw(Work::Indirect { kind: 3, address: HIGH + 0x8000 }) };
    }
}

/// The table's cells, its words and what the list is told are the same with and without asking ahead, views of its own or its neighbours'.
#[test]
fn a_dense_pass_records_the_same_with_and_without_asking_ahead() {
    let Some(mut s) = scene("dense-same", 64) else { return };
    assert_eq!(s.d.rec.gbuffer_fast, super::super::super::dlss_inputs::says("LARP_PC_GBUFFER_FAST"));
    let [from, to] = [SYSTEM + 4, super::super::super::views::SLOTS - 1].map(|slot| s.d.r.views.card(slot).ptr);
    let mut all = Vec::new();
    for ahead in [false, true] {
        s.d.rec.gbuffer_fast = ahead;
        // SAFETY: only this scene uses the context.
        unsafe { assert!(s.d.rec.begin()) };
        s.d.rec.forget_copies();
        s.d.rec.piece = (WORDS, 0);
        s.d.rec.ring.begin(true);
        let mut ring = None;
        let mut said = Vec::new();
        for n in 0..s.batches.len() {
            let calls = setters(|| s.draw(n, n / (1 + n / 32)));
            let t = &s.d.rec.tables[0][0];
            let cells: Vec<_> = t.cells.iter().map(|c| (c.record, c.slot, c.short, c.va, c.cbv_va, c.size, c.len, c.known)).collect();
            let set = &s.d.rec.sets[0];
            let bound: Vec<_> = (0..64)
                .filter(|p| set.bound_mask >> p & 1 != 0)
                .map(|p| match set.values[p] {
                    // (Copies of views lie in the ring, further on each time: how far behind the first of them.)
                    v if v >= from && v < to => (p, v - *ring.get_or_insert(v), true),
                    v => (p, v, false),
                })
                .collect();
            said.push((calls, t.stamp - s.d.rec.stamps, t.run, cells, t.words.clone(), bound, set.words[0]));
        }
        assert_eq!(s.d.rec.tally.draws, s.batches.len() as u64, "{}", s.d.r.line());
        s.d.rec.end();
        all.push(said);
    }
    assert!(all[0] == all[1]);
    s.d.quiet();
}

/// Every kind of line, slots with nothing in them and bytes that still go to the card: the same records at the same entries in the same order, and
/// what waits is brought once.
#[test]
fn a_table_is_gathered_as_its_layout_has_it() {
    let Some(mut d) = Desk::new("gathered", &[], &[]) else { return };
    let table = d.layout(9, &[(2, 0), (3, 4), (6, 1)], &[(5, 2), (7, 7)], &[(3, 3), (4, 8), (8, 5)]);
    d.bind(0, 2, d.record(9));
    d.bind(0, 3, d.record(TITLE - 1));
    d.bind(1, 5, d.record(8));
    d.constants(3, ARENA + 0x100, 64);
    d.bind(2, 4, d.record(20));
    let nulls = [0x1110u64, 0x2220, 0x3330];
    d.r.engine.nulls.iter().zip(nulls).for_each(|(&at, null)| put(at, null));
    let layout = Roots { tables: [(table, TABLE_A), (0, 0), (0, 0), (0, 0)], ..Default::default() }.layout(0).unwrap();
    let late = [at::SHADER_LAZY + 6, at::CONSTANT_LAZY + 6];
    let mut all = Vec::new();
    for ahead in [false, true] {
        late.iter().for_each(|&at| d.set(at, LATE_BYTES));
        let mut lines = Vec::new();
        // SAFETY: the desk's context and layout, and objects that are there as long as it.
        unsafe {
            if ahead {
                fast::gather(&d.r.engine, &d.r.views, d.ctx, Pipe::Graphics, layout, |entry, record| lines.push((entry, record)));
            } else {
                let (counts, mut all) = layout.lines();
                for (kind, count) in counts.into_iter().enumerate() {
                    lines.extend(all.by_ref().take(count).map(|line| (line.entry, d.r.engine.record(d.ctx, Pipe::Graphics, kind, line))));
                }
            }
        }
        assert_eq!(late.map(|at| peek::<u16>(d.ctx + at)), [0; 2], "brought to the card");
        all.push(lines);
    }
    assert_eq!(all[0], all[1]);
    assert_eq!(all[1].iter().map(|l| l.0).collect::<Vec<_>>(), [0, 4, 1, 2, 7, 3, 8, 5]);
    assert_eq!([all[1][2].1, all[1][4].1, all[1][7].1], nulls, "nothing is bound there");
    d.quiet();
}

/// Records nobody wrote, places past the end: asking for them does nothing.
#[test]
fn any_address_may_be_asked_for() {
    for at in [0, 1, 0xdead_beef, 1 << 47, usize::MAX] {
        fast::soon(at as *const u64);
    }
    let Some(d) = Desk::new("asked", &[], &[]) else { return };
    for place in [0, TITLE - 1, TITLE, u32::MAX - 1] {
        d.r.views.soon(place, true);
        d.r.views.soon(place, false);
    }
    d.quiet();
}

/// The thread's own cycles for a draw, with lists of both kinds by turns. Closing the list and the card's work are not in it.
#[test]
#[ignore = "manual CPU microbenchmark, requires D3D12 and DXC"]
fn dense_pass_cycles() {
    use windows_sys::Win32::System::Threading::{GetCurrentProcessorNumber, GetCurrentThread, SetThreadAffinityMask};
    use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;
    fn cycles() -> u64 {
        let mut cycles = 0;
        // SAFETY: the calling thread and one writable result.
        assert_ne!(unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) }, 0);
        cycles
    }
    const LIST: usize = 1024;
    const MANY: usize = 8 * LIST;
    let mut s = scene("dense", MANY).expect("D3D12 and DXC");
    // SAFETY: the calling thread. (One processor for both, on those with two kinds of cores.)
    let before = unsafe { SetThreadAffinityMask(GetCurrentThread(), 1 << GetCurrentProcessorNumber()) };
    assert_ne!(before, 0);
    // How many batches there are, and how many draws in a row show the same views. (With the last ones everything stays in the caches.)
    for (case, span, share) in [("all new", MANY, 1), ("views of 2 draws", MANY, 2), ("views of 8 draws", MANY, 8), ("the same 32", 32, 1)] {
        let mut samples = [Vec::new(), Vec::new()];
        let mut at = 0;
        for round in 0..41 {
            for ahead in [false, true, true, false] {
                s.d.rec.gbuffer_fast = ahead;
                // SAFETY: only this scene uses the context. The list is thrown away, so its room can be used again.
                unsafe { assert!(s.d.rec.begin()) };
                s.d.rec.forget_copies();
                s.d.rec.piece = (WORDS, 0);
                let start = cycles();
                for _ in 0..LIST {
                    s.draw(at % span, at / share % span);
                    at += 1;
                }
                let took = cycles() - start;
                if round > 0 {
                    samples[usize::from(ahead)].push(took);
                }
                let t = &s.d.rec.tally;
                assert_eq!((t.draws, t.tables, t.table_words), (LIST as u64, LIST as u64, (LIST * ENTRIES) as u64), "{}", s.d.r.line());
                s.d.rec.worked = false;
                s.d.rec.end();
            }
        }
        let [off, on] = samples.map(|mut s| {
            s.sort_unstable();
            s[s.len() / 2] as f64 / LIST as f64
        });
        println!("{case}: median cycles/draw off={off:.0} on={on:.0} saving={:.1}%", (1.0 - on / off) * 100.0);
    }
    // SAFETY: as it was.
    unsafe { SetThreadAffinityMask(GetCurrentThread(), before) };
    assert!(s.d.ran.lock().unwrap().tokens.is_empty());
    s.d.quiet();
}
