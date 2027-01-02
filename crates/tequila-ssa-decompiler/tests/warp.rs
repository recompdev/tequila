// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! What the DXIL computes: every program here runs on the software adapter and
//! on the processor, as DXIL and as the clean program it was written from, and
//! leaves the same memory. Never on the card.
#![cfg(windows)]

#[allow(dead_code, reason = "shared with the unit tests")]
#[path = "common/build.rs"]
mod build;
#[path = "common/compute.rs"]
mod compute;
#[path = "common/groups.rs"]
mod groups;
#[path = "common/halves.rs"]
mod halves;
#[path = "common/host.rs"]
mod host;
#[path = "common/ops.rs"]
mod ops;
#[path = "common/pictures.rs"]
mod pictures;
#[allow(dead_code, reason = "shared with the tests that draw")]
#[path = "common/run.rs"]
mod run;
#[path = "common/swizzles.rs"]
mod swizzles;
#[path = "common/tables.rs"]
mod tables;
#[path = "common/warp.rs"]
mod warp;
#[path = "common/waves.rs"]
mod waves;

use build::{Build, bytes, entry, whole};
use compute::{from_half, to_half};
use tequila_ssa_decompiler::clean::{
    Address, Atomic, Bound, Class, Clean, Compare, Input, Offset, Op, Scalar, Shape, Ty, What,
};
use tequila_ssa_decompiler::write::dxil::{Options, Waves, Writer};
use tequila_ssa_decompiler::write::pc_forms::Forms;
use ops::Case;
use run::{Memory, Texture};
use std::sync::{LazyLock, Mutex};
use warp::Warp;

/// One device, one dispatch at a time.
static WARP: LazyLock<Mutex<Warp>> = LazyLock::new(|| Mutex::new(Warp::new()));

/// The memory after the DXIL and after the clean program.
fn both(p: &Clean, options: &Options, groups: [u32; 3], memory: &Memory) -> [Memory; 2] {
    // WARP's waves are of four lanes, whatever size the program names.
    let options = &Options { wave_held: false, ..*options };
    let shader = Writer::default().write(p, &warp::HOST.with_samplers(p), options).unwrap();
    let (mut a, mut b) = (memory.clone(), memory.clone());
    WARP.lock().unwrap_or_else(|e| e.into_inner()).run(p, &shader, groups, &mut a);
    run::run(p, groups, &mut b).unwrap();
    [a, b]
}

/// Numbers that look random and are the same in every run.
struct Dice(u32);

impl Dice {
    fn roll(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

const CHOICES: usize = 512;
const WORDS: [u32; 16] = [
    0, 1, 2, 7, 8, 24, 31, 32, 33, 255, 0xFFFF, 0x80_0000, 0xFF_FFFF, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF,
];
const FLOATS: [f32; 12] = [0.0, 1.0, -1.0, 0.5, -0.5, 0.25, 2.0, -3.0, 1.5, 2.5, 100.0, 1e-3];
const STRANGE: [f32; 8] = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -0.0, 1.0, -2.5, f32::MAX];

fn word(dice: &mut Dice) -> u32 {
    let n = dice.roll();
    if n & 1 == 0 { WORDS[n as usize >> 8 & 15] } else { dice.roll() }
}

fn float(dice: &mut Dice) -> f32 {
    let n = dice.roll();
    if n & 1 == 0 { FLOATS[(n as usize >> 8) % FLOATS.len()] } else { (dice.roll() % 20_000) as f32 / 100.0 - 100.0 }
}

/// Runs the cases on choices of operands, and asks `same` of the two answers.
fn check(cases: &[Case], pick: impl FnMut(&Case, Scalar) -> u32, same: impl Fn(&Case, u32, u32) -> bool) {
    check_with(&host::OPTIONS, cases, pick, same);
}

fn check_with(
    options: &Options,
    cases: &[Case],
    mut pick: impl FnMut(&Case, Scalar) -> u32,
    same: impl Fn(&Case, u32, u32) -> bool,
) {
    let mut input = vec![0; ops::place(cases.len(), CHOICES, 0, 0)];
    for (n, case) in cases.iter().enumerate() {
        for choice in 0..CHOICES {
            for (k, &s) in case.of.iter().enumerate() {
                input[ops::place(n, CHOICES, choice, k)] = pick(case, s);
            }
        }
    }
    let memory = Memory { buffers: vec![input, vec![0xABCD; cases.len() * CHOICES]], ..Memory::default() };
    let p = ops::program(cases, CHOICES);
    let [got, wanted] = both(&p, options, [CHOICES as u32 / ops::THREADS, 1, 1], &memory);
    let mut wrong = Vec::new();
    for (n, case) in cases.iter().enumerate() {
        let answers = (0..CHOICES).map(|c| (c, got.buffers[1][n * CHOICES + c], wanted.buffers[1][n * CHOICES + c]));
        let mut bad = answers.filter(|&(_, a, b)| !same(case, a, b));
        if let Some((choice, a, b)) = bad.next() {
            let of: Vec<u32> = (0..case.of.len()).map(|k| memory.buffers[0][ops::place(n, CHOICES, choice, k)]).collect();
            wrong.push(format!("{:?} of {of:x?} is {a:#x}, not {b:#x}; {} more", case.op, bad.count()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn whole_numbers_are_exact() {
    let mut dice = Dice(0x1234_5678);
    let pick = |_: &Case, s: Scalar| match s {
        Scalar::Bool => dice.roll() & 1,
        s if s.bits() == 16 => word(&mut dice) & 0xFFFF,
        _ => word(&mut dice),
    };
    check(ops::WHOLE, pick, |_, a, b| a == b);
}

#[test]
fn divisions_are_exact() {
    let mut dice = Dice(0x1234_5678);
    // Neither 0, nor -1, by which the lowest number has no quotient.
    let pick = |_: &Case, _| Some(word(&mut dice)).filter(|&x| x != 0 && x != u32::MAX).unwrap_or(3);
    check(ops::DIVISIONS, pick, |_, a, b| a == b);
    let options = Options { forms: Forms { divide_by_reciprocal: false }, ..host::OPTIONS };
    let pick = |_: &Case, _| Some(word(&mut dice)).filter(|&x| x != 0 && x != u32::MAX).unwrap_or(3);
    check_with(&options, ops::DIVISIONS, pick, |_, a, b| a == b);
}

#[test]
fn questions_about_floats_are_exact() {
    let mut dice = Dice(0x1234_5678);
    let pick = |_: &Case, s: Scalar| {
        let x = STRANGE[dice.roll() as usize >> 8 & 7];
        if s == Scalar::F16 { to_half(x.into()) } else { x.to_bits() }
    };
    check(ops::QUESTIONS, pick, |_, a, b| a == b);
}

/// Floats come near: D3D12 leaves the last digits open, and more of a sine.
#[test]
fn floats_come_near() {
    let mut dice = Dice(0x1234_5678);
    let pick = |case: &Case, s: Scalar| {
        let x = float(&mut dice);
        let x = if case.op == Op::FloatToUnsigned { x.abs() } else { x };
        if s == Scalar::F16 { to_half(x.into()) } else { x.to_bits() }
    };
    check(ops::FLOATS, pick, |case, a, b| match case.to {
        Scalar::F32 if matches!(case.op, Op::Sin | Op::Cos | Op::SinTurns | Op::CosTurns) => {
            near(f32::from_bits(a).into(), f32::from_bits(b).into(), 2e-4)
        }
        Scalar::F32 => near(f32::from_bits(a).into(), f32::from_bits(b).into(), 2e-6),
        Scalar::F16 => near(from_half(a), from_half(b), 2e-3),
        _ => a == b,
    });
}

#[test]
fn words_become_floats() {
    let mut dice = Dice(0x1234_5678);
    let pick = |case: &Case, s: Scalar| {
        let x = word(&mut dice);
        // What a half can hold.
        if case.to == Scalar::F16 { x % 60_000 } else if s.bits() == 16 { x & 0xFFFF } else { x }
    };
    check(ops::CONVERSIONS, pick, |case, a, b| match case.to {
        Scalar::F16 => near(from_half(a), from_half(b), 2e-3),
        _ => near(f32::from_bits(a).into(), f32::from_bits(b).into(), 2e-7),
    });
}

fn near(a: f64, b: f64, part: f64) -> bool {
    a == b || a.is_nan() && b.is_nan() || (a - b).abs() <= part * a.abs().max(b.abs()).max(1.0)
}

/// What a program of one thread writes, given a float.
fn answers(p: &Clean, x: f32) -> [f32; 2] {
    let memory = Memory { buffers: vec![vec![0]], root: vec![vec![x.to_bits()]], ..Memory::default() };
    both(p, &host::OPTIONS, [1; 3], &memory).map(|m| f32::from_bits(m.buffers[0][0]))
}

/// `if (!(x > 2)) 1 else 3`, and the same as a choice of values: a NaN is not
/// more than 2, and `x <= 2` would say so of none.
#[test]
fn a_compare_keeps_its_sense_for_a_nan() {
    for branch in [false, true] {
        let mut b = build::Build::new([1; 3]);
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 1 });
        let x = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::F32);
        let [one, two, three] = [1.0, 2.0, 3.0].map(|k| b.f32(k));
        let more = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[two, x]);
        let not = b.make(Op::BoolNot, Ty::BOOL, &[more]);
        let to = build::bytes(None, 0);
        if branch {
            b.choose(not, |b| b.store(build::whole(out), to, one), |b| b.store(build::whole(out), to, three));
        } else {
            let r = b.make(Op::Select, Ty::F32, &[not, one, three]);
            b.store(build::whole(out), to, r);
        }
        let p = b.finish();
        assert_eq!(answers(&p, f32::NAN), [1.0; 2]);
        assert_eq!(answers(&p, 5.0), [3.0; 2]);
    }
}

/// `1 / max(x, 0.001)` and `x > 0 ? 1 / x : 0` at 0.
#[test]
fn a_guard_the_author_wrote_stays() {
    for by_max in [false, true] {
        let mut b = build::Build::new([1; 3]);
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 1 });
        let x = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::F32);
        let (zero, least) = (b.f32(0.0), b.f32(0.001));
        let r = if by_max {
            let held = b.make(Op::FloatMax, Ty::F32, &[x, least]);
            b.make(Op::Reciprocal, Ty::F32, &[held])
        } else {
            let more = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[zero, x]);
            let over = b.make(Op::Reciprocal, Ty::F32, &[x]);
            b.make(Op::Select, Ty::F32, &[more, over, zero])
        };
        b.store(build::whole(out), build::bytes(None, 0), r);
        for answer in answers(&b.finish(), 0.0) {
            assert!(answer.is_finite(), "{answer}");
        }
    }
}

/// Constants of the root and of a view, elements, raw words, a loop, an `if`.
#[test]
fn the_first_program_leaves_the_same_memory() {
    let p = build::sums();
    let mut dice = Dice(0x1234_5678);
    let mut floats = |n: usize| -> Vec<u32> { (0..n).map(|_| float(&mut dice).to_bits()).collect() };
    let buffers = vec![floats(512), floats(5 * 64), vec![7; 4 * 64], floats(16)];
    // More elements are asked for than there are: they read as 0.
    let memory = Memory { buffers, root: vec![vec![50, 9, 0, 0, 0, 0.5f32.to_bits()]], ..Memory::default() };
    let [got, wanted] = both(&p, &host::OPTIONS, [1; 3], &memory);
    for (n, (&a, &b)) in got.buffers[2].iter().zip(&wanted.buffers[2]).enumerate() {
        let (x, y) = (f32::from_bits(a), f32::from_bits(b));
        assert!(near(x.into(), y.into(), 1e-5), "word {n}: {x} for {y}");
    }
}

/// Group memory between the lanes of two waves or more, with places outside,
/// where what the DXIL reads is 0 and what it writes is gone. WARP holds its
/// group memory by itself: that the program does is shown by the unit test
/// `every_access_is_held_inside`.
#[test]
fn group_memory_ends_where_the_console_says() {
    let mut dice = Dice(0x1234_5678);
    for group_bytes in [2048 + 48, 2048 + 52, 1024] {
        let p = groups::program(group_bytes);
        let input = groups::input(group_bytes, || dice.roll());
        let buffers = vec![input, vec![7; groups::OUT * groups::LANES as usize]];
        let [got, wanted] = both(&p, &host::OPTIONS, [1; 3], &Memory { buffers, ..Memory::default() });
        for (n, (a, b)) in got.buffers[1].iter().zip(&wanted.buffers[1]).enumerate() {
            assert_eq!(a, b, "word {} of lane {}, {group_bytes} bytes", n % groups::OUT, n / groups::OUT);
        }
    }
}

/// The host's waves are WARP's.
const FOURS: Options = Options { waves: Waves { least: 4, most: 4, name_32: false }, ..host::OPTIONS };

#[test]
fn a_question_about_the_wave_has_one_answer() {
    let count = waves::QUESTIONS.len();
    for threads in [64, 6] {
        for some in [false, true] {
            let p = waves::program(threads, 4, some);
            let memory = Memory { buffers: vec![vec![7; threads as usize * count]], ..Memory::default() };
            let [got, wanted] = both(&p, &FOURS, [1; 3], &memory);
            for (n, (a, b)) in got.buffers[0].iter().zip(&wanted.buffers[0]).enumerate() {
                assert_eq!(a, b, "{:?} in lane {} of {threads}, some: {some}", waves::QUESTIONS[n % count], n / count);
            }
        }
    }
}

/// WARP has waves of 4, so only the patterns inside a quad can be told here.
#[test]
fn a_lane_reads_its_partner() {
    for some in [false, true] {
        let mut p = swizzles::program(64, 4, some);
        let far = |op: Op| matches!(op, Op::LaneSwizzle { or, xor, .. } if or > 3 || xor > 3);
        for d in &mut p.values {
            if far(d.op) {
                d.op = Op::LaneSwizzle { and: 28, or: 2, xor: 1 };
            }
        }
        let memory = Memory { buffers: vec![vec![7; 64 * swizzles::PATTERNS.len()]], ..Memory::default() };
        let [got, wanted] = both(&p, &FOURS, [1; 3], &memory);
        assert_eq!(got, wanted, "some lanes: {some}");
    }
}

#[test]
fn a_half_is_read_and_written_beside_its_other_half() {
    let mut dice = Dice(0x1234_5678);
    let lanes = halves::LANES as usize;
    let buffers = vec![halves::input(|| dice.roll()), vec![7; lanes / 2], vec![7; halves::OUT * lanes]];
    assert_eq!(buffers[0].len(), halves::IN);
    let memory = Memory { buffers, ..Memory::default() };
    for words in [false, true] {
        let [got, wanted] = both(&halves::program(words), &host::OPTIONS, [1; 3], &memory);
        assert_eq!(got.buffers[1], wanted.buffers[1]);
        for (n, (a, b)) in got.buffers[2].iter().zip(&wanted.buffers[2]).enumerate() {
            assert_eq!(a, b, "word {} of lane {}, words too: {words}", n % halves::OUT, n / halves::OUT);
        }
    }
}

/// The size of the texture of a shape, powers of two along the axes: the
/// places of [`thread_words`] are then exact.
fn size(shape: Shape) -> [u32; 3] {
    match shape {
        Shape::Texture1D { array } => [8, 1, if array { 3 } else { 1 }],
        Shape::Texture2D { array, .. } => [8, 4, if array { 3 } else { 1 }],
        Shape::Cube { array } => [4, 4, if array { 12 } else { 6 }],
        _ => [8, 4, 4],
    }
}

/// The words of the threads for a texture of `shape`, see `pictures::PLACE`.
fn thread_words(shape: Shape, dice: &mut Dice) -> Vec<u32> {
    let size = size(shape);
    let axes = if matches!(shape, Shape::Cube { .. }) { 0 } else { shape.axes() };
    let mut words = Vec::new();
    let mut quad = [0; 3];
    for thread in 0..pictures::THREADS {
        let mut roll = |n: u32| (dice.roll() >> 8) % n;
        // Between the texels' borders and centres, from -1 to 2; a direction.
        let place = |k: usize, n: u32| match shape {
            Shape::Cube { .. } if k < 3 => (n as f32 + k as f32 / 7.0).sin(),
            _ if k < axes => (n % 192) as f32 / 64.0 + 1.0 / 128.0 - 1.0,
            _ => (n % 5) as f32 - 0.75,
        };
        words.extend((0..4).map(|k| place(k, roll(1400)).to_bits()));
        let slices = if matches!(shape, Shape::Texture1D { .. }) { size[2] } else { size[1] };
        let ends = [if shape == Shape::Texels { 40 } else { size[0] }, slices, size[2], 0];
        words.extend(ends.map(|end| roll(end + 2).wrapping_sub(1)));
        // One texel of a level in x, or in y.
        let step = (1 << roll(3)) as f32;
        let (x, y) = ([1.2 * step / size[0] as f32, 0.0, 0.0], [0.0, 1.1 * step / size[1] as f32, 0.0]);
        words.extend((0..6).map(|k| if k < 2 * axes { [x, y][k / axes][k % axes].to_bits() } else { 0 }));
        words.push((roll(12) as f32 / 4.0 + 0.125).to_bits());
        words.push(roll(3));
        if thread % 4 == 0 {
            quad = [roll(192), roll(192), roll(3)];
        }
        let step = (1 << quad[2]) as f32;
        // The longer one gives the level: now x, now y.
        let along = if quad[0] % 2 == 0 { [1.2, 0.3] } else { [0.3, 1.2] };
        let near = |k: usize| match k {
            _ if k >= axes => 1.25,
            0 if thread % 4 == 1 => place(0, quad[0]) + along[0] * step / size[0] as f32,
            1 if thread % 4 == 2 => place(1, quad[1]) + along[1] * step / size[1] as f32,
            _ => place(k, quad[k % 2]),
        };
        words.extend((0..4).map(|k| near(k).to_bits()));
        words.push((roll(3) as f32 - 1.0).to_bits());
        words.push(roll(2));
        words.resize(words.len().next_multiple_of(pictures::IN as usize), 0);
    }
    words
}

/// What a texture program reads: whole numbers where some line takes them as
/// such, else floats from 0 to 1; a typed buffer of halves holds halves.
fn thread_memory(p: &Clean, dice: &mut Dice) -> Memory {
    let mut memory = Memory::default();
    let used_as = |is: fn(Scalar) -> bool| {
        p.values.iter().any(|d| {
            let Op::Access(a) = d.op else { return false };
            let a = p.access(a);
            let own = if let What::Store { data, .. } | What::Atomic { data, .. } = a.what { p.ty(data) } else { d.ty };
            let texels = a.on.is_some_and(|on| on.resource.0 == 0) && !matches!(a.what, What::Size { .. });
            texels && is(own.scalar)
        })
    };
    let shape = p.resources[0].shape;
    let whole = used_as(|s| !s.is_float());
    let halves = shape == Shape::Texels && used_as(|s| s == Scalar::F16);
    for (n, r) in p.resources.iter().enumerate() {
        let mut one = || if whole { dice.roll() } else { ((dice.roll() & 0xFFF) as f32 / 4096.0).to_bits() };
        let channels = usize::from(r.channels);
        memory.buffers.push(match (r.shape, r.class) {
            (_, Class::Sampler) => vec![],
            (Shape::Bytes, Class::Read) => thread_words(shape, dice),
            (Shape::Bytes, _) => vec![7; 4 * pictures::THREADS],
            (Shape::Texels, _) if halves => {
                memory.halves.push(n);
                let mut half = || to_half(f32::from_bits(one()).into());
                (0..20 * channels).map(|_| half() | half() << 16).collect()
            }
            (Shape::Texels, _) => {
                memory.whole.extend(whole.then_some(n));
                (0..40 * channels).map(|_| one()).collect()
            }
            (shape, class) => {
                let levels = if class == Class::Write { 1 } else { 3 };
                memory.textures.push((n, Texture::new(shape, size(shape), levels, channels, whole, one)));
                vec![]
            }
        });
    }
    memory
}

#[test]
fn textures_samplers_and_typed_buffers_give_the_same() {
    let mut dice = Dice(0x1234_5678);
    let mut wrong = Vec::new();
    for (name, p) in pictures::judged() {
        let memory = thread_memory(&p, &mut dice);
        let [got, wanted] = both(&p, &FOURS, [1; 3], &memory);
        let words = |m: &Memory| -> Vec<u32> {
            m.buffers.iter().chain(m.textures.iter().map(|t| &t.1.levels[0])).flatten().copied().collect()
        };
        let whole = |x: f32| x.is_nan() || x != 0.0 && (x.abs() < 1e-6 || x.abs() > 1e6);
        let same = |(&a, &b): (&u32, &u32)| {
            let (x, y) = (f32::from_bits(a), f32::from_bits(b));
            a == b || !whole(x) && !whole(y) && near(x.into(), y.into(), 4e-3)
        };
        let (got, wanted) = (words(&got), words(&wanted));
        let mut bad = got.iter().zip(&wanted).enumerate().filter(|(_, pair)| !same(*pair));
        if let Some((n, (a, b))) = bad.next() {
            let (x, y) = (f32::from_bits(*a), f32::from_bits(*b));
            wrong.push(format!("{name}: word {n} is {a:#x} ({x}), not {b:#x} ({y}); {} more", bad.count()));
        }
        // What a load writes down is not the same everywhere.
        assert!(wanted.iter().any(|w| *w != wanted[0]), "{name}");
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The arrays a program holds: every size, as floats and as whole numbers.
#[test]
fn an_array_of_the_program_reads_as_it_is_written() {
    for (rows, words) in tables::SIZES {
        let p = tables::program(rows, words);
        let room = tables::THREADS as usize * 16;
        let memory = Memory { buffers: vec![tables::holds(rows, words), vec![0; room]], ..Memory::default() };
        let [got, wanted] = both(&p, &host::OPTIONS, [1; 3], &memory);
        assert!(wanted.buffers[1].iter().any(|&w| w != 0));
        assert_eq!(got.buffers[1], wanted.buffers[1], "{rows} of {words}");
    }
}

/// Atomics on elements of one word, the buffer once raw and once one of texels.
/// The second has another start for a raw access than for one on texels, so that
/// a raw one there shows.
#[test]
fn an_atomic_takes_the_view_its_descriptor_is() {
    const THREADS: u32 = 16;
    let mut b = Build::new([THREADS, 1, 1]);
    let words = b.resource(Class::Write, Shape::Structured { stride: 4 }, entry(1));
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    let thread = b.input(Input::GroupIndex, Ty::U32);
    let [two, nine, shared] = [2, 9, THREADS].map(|k| b.u32(k));
    let at = |index| Address::Element { index, byte: Offset { value: None, fixed: 0 } };
    let to = b.make(Op::ShiftLeft, Ty::U32, &[thread, two]);
    let old = b.atomic(whole(words), at(thread), Atomic::Add, thread, None);
    b.store(whole(out), bytes(to, 0), old);
    let old = b.atomic(whole(words), at(thread), Atomic::CompareSwap, nine, Some(two));
    b.store(whole(out), bytes(to, 4 * THREADS), old);
    b.atomic(whole(words), at(shared), Atomic::UnsignedMax, thread, None);
    let p = b.finish();
    let first: Vec<u32> = (0..THREADS + 4).map(|n| if n == THREADS { 0 } else { n % 3 }).collect();
    for texels in [vec![], vec![0]] {
        let memory = Memory { buffers: vec![first.clone(), vec![7; 2 * THREADS as usize]], whole: texels, ..Memory::default() };
        let [got, wanted] = both(&p, &host::OPTIONS, [1; 3], &memory);
        assert_eq!(got, wanted);
        assert_eq!(got.buffers[0][THREADS as usize], THREADS - 1);
    }
}
