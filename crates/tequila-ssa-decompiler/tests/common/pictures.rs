//! Programs of one group of 64 threads that each do one thing with a texture,
//! a sampler or a typed buffer. A thread has 32 words of its own to read and
//! writes four.

use crate::build::{Build, bytes, entry, whole};
use tequila_ssa_decompiler::clean::*;

pub const THREADS: usize = 64;
/// What the words of a thread are: the coordinates of a sample, those of a
/// load, the differences in x and in y, a lod, a whole level; a place that lies
/// near those of the quad's other threads, a bias, and 0 or 1.
pub const PLACE: u32 = 0;
pub const TEXEL: u32 = 4;
pub const SLOPES: u32 = 8;
pub const LOD: u32 = 14;
pub const LEVEL: u32 = 15;
pub const QUAD: u32 = 16;
pub const BIAS: u32 = 20;
pub const CHOICE: u32 = 21;
/// Words of a thread.
pub const IN: u32 = 32;

/// What [`program`] gives a line to work with. The resource is number 0, the
/// words of the threads 1, the answers 2.
pub struct Page {
    pub b: Build,
    pub on: Binding,
    shape: Shape,
    thread: Value,
    row: Value,
}

pub const F32: Scalar = Scalar::F32;
pub const U32: Scalar = Scalar::U32;
pub const I32: Scalar = Scalar::I32;
pub const F16: Scalar = Scalar::F16;
pub const U16: Scalar = Scalar::U16;
const D2: Shape = Shape::Texture2D { array: false, samples: false };
const D2_ARRAY: Shape = Shape::Texture2D { array: true, samples: false };
const D1: Shape = Shape::Texture1D { array: false };
const D1_ARRAY: Shape = Shape::Texture1D { array: true };
const CUBE: Shape = Shape::Cube { array: false };
const CUBE_ARRAY: Shape = Shape::Cube { array: true };
const D3: Shape = Shape::Texture3D;
const SHAPES: [Shape; 5] = [D2, D2_ARRAY, D3, D1, D1_ARRAY];

/// A sampler, the filter inside a level and between levels.
fn sampler(inside: Filter, between: Filter, wrap: Wrap) -> Sampler {
    Sampler {
        min: inside,
        mag: inside,
        mip: between,
        anisotropy: 1,
        wrap: [wrap; 3],
        least_lod: 0,
        most_lod: 0xFFF,
        lod_bias: 0,
        fold: Fold::Average,
        test: Test::LessEqual,
        border: Border::TransparentBlack,
        rounds: false,
    }
}

const POINT: (Filter, Filter, Wrap) = (Filter::Point, Filter::Point, Wrap::Wrap);
const LINEAR: (Filter, Filter, Wrap) = (Filter::Linear, Filter::Linear, Wrap::Clamp);

impl Page {
    fn words(&mut self, first: u32, of: Scalar, width: u8) -> Value {
        let input = whole(ResourceId(1));
        self.b.load(input, bytes(self.row, 4 * first), Ty::of(of, width))
    }

    fn parts(&mut self, first: u32, of: Scalar, count: usize) -> [Option<Value>; 6] {
        std::array::from_fn(|k| (k < count).then(|| self.words(first + k as u32, of, 1)))
    }

    fn at(&mut self, first: u32, of: Scalar) -> Address {
        let [x, y, z, w, ..] = self.parts(first, of, self.shape.coordinates());
        Address::Texel([x, y, z, w])
    }

    /// A texel for each thread, some of them past the end.
    fn own(&mut self) -> Address {
        let bits: &[(u32, u32)] = match self.shape {
            Shape::Texels => &[(0, 63)],
            Shape::Texture1D { array: false } => &[(0, 63)],
            Shape::Texture1D { array: true } => &[(0, 15), (4, 3)],
            Shape::Texture2D { array: false, .. } => &[(0, 7), (3, 7)],
            _ => &[(0, 7), (3, 3), (5, 1)],
        };
        let mut at = [None; 4];
        for (at, &(shift, mask)) in at.iter_mut().zip(bits) {
            let (shift, mask) = (self.b.u32(shift), self.b.u32(mask));
            let v = self.b.make(Op::ShiftRight, Ty::U32, &[self.thread, shift]);
            *at = Some(self.b.make(Op::And, Ty::U32, &[v, mask]));
        }
        Address::Texel(at)
    }

    fn sampler(&mut self, how: (Filter, Filter, Wrap), compares: bool) -> Binding {
        let bound = Bound::Fixed(sampler(how.0, how.1, how.2));
        whole(self.b.resource(Class::Sampler, Shape::Sampler { compares }, bound))
    }

    fn how(&mut self, how: (Filter, Filter, Wrap), level: Level) -> Sampling {
        Sampling { sampler: self.sampler(how, false), level, against: None, offset: [None; 3], least: None }
    }

    fn line(&mut self, on: Binding, at: Address, what: What, ty: Ty) -> Value {
        let v = self.b.access(Some(on), at, what, ty);
        let only = matches!(what, What::Store { .. });
        self.b.line(if only { Stmt::Do(v) } else { Stmt::Let(v) });
        v
    }

    fn load(&mut self, level: bool, ty: Ty) -> Value {
        let at = self.at(TEXEL, I32);
        let level = level.then(|| self.words(LEVEL, U32, 1));
        self.line(self.on, at, What::Load { mask: (1 << ty.width) - 1, level }, ty)
    }

    fn sample(&mut self, how: Sampling, mask: u8, of: Scalar) -> Value {
        let at = self.at(PLACE, F32);
        let ty = Ty::of(of, if how.against.is_some() { 1 } else { mask.count_ones() as u8 });
        self.line(self.on, at, What::Sample { mask, how }, ty)
    }

    fn store(&mut self, of: Scalar, width: u8) -> Value {
        let at = self.own();
        let data = self.words(PLACE, if of == F16 { F32 } else { of }, width);
        let data = if of == F16 { self.b.make(Op::ToHalf, Ty::of(F16, width), &[data]) } else { data };
        self.line(self.on, at, What::Store { mask: (1 << width) - 1, data }, Ty::of(of, width));
        self.b.u32(0)
    }
}

/// A resource, and what a thread does with it: the value is written.
pub fn program(class: Class, shape: Shape, channels: u8, f: impl FnOnce(&mut Page) -> Value) -> Clean {
    let mut b = Build::new([THREADS as u32, 1, 1]);
    let on = b.resource(class, shape, entry(32));
    b.p.resources[0].channels = channels;
    b.resource(Class::Read, Shape::Bytes, entry(33));
    let out = b.resource(Class::Write, Shape::Bytes, entry(34));
    let thread = b.input(Input::GroupIndex, Ty::U32);
    let (wide, four) = (b.u32((4 * IN).ilog2()), b.u32(4));
    let row = b.make(Op::ShiftLeft, Ty::U32, &[thread, wide]);
    let to = b.make(Op::ShiftLeft, Ty::U32, &[thread, four]);
    let mut page = Page { b, on: whole(on), shape, thread, row };
    let made = f(&mut page);
    let mut b = page.b;
    let ty = b.p.ty(made);
    let made = match ty.scalar {
        Scalar::F16 => b.make(Op::FromHalf, Ty::of(F32, ty.width), &[made]),
        _ => made,
    };
    b.store(whole(out), bytes(to, 0), made);
    b.finish()
}

type Case = (String, Clean);

/// The programs whose answers `run` knows too.
pub fn judged() -> Vec<Case> {
    let mut all = Vec::new();
    let mut add = |name: String, p: Clean| all.push((name, p));
    let read = |shape, f: &dyn Fn(&mut Page) -> Value| program(Class::Read, shape, 4, f);
    let write = |shape, channels, f: &dyn Fn(&mut Page) -> Value| program(Class::Write, shape, channels, f);
    for shape in SHAPES {
        for (of, width) in [(F32, 4), (U32, 2), (I32, 1), (F16, 3)] {
            add(format!("load {shape:?} {of:?} {width}"), read(shape, &|s| s.load(true, Ty::of(of, width))));
        }
        for (of, width) in [(F32, 4), (U32, 2), (I32, 1), (F16, 4)] {
            add(format!("store {shape:?} {of:?} {width}"), write(shape, width, &|s| s.store(of, width)));
            add(format!("load of {shape:?} written, {of:?} {width}"), write(shape, width, &|s| s.load(false, Ty::of(of, width))));
        }
        let atomic = |s: &mut Page| {
            let (at, data) = (s.own(), s.words(TEXEL, U32, 1));
            s.line(s.on, at, What::Atomic { op: Atomic::Add, data, against: None }, Ty::U32)
        };
        add(format!("atomic {shape:?}"), write(shape, 1, &atomic));
        let many = |s: &mut Page| {
            let (at, data) = (s.at(TEXEL, I32), s.words(TEXEL, U32, 1));
            let v = s.b.access(Some(s.on), at, What::Atomic { op: Atomic::UnsignedMax, data, against: None }, Ty::U32);
            s.b.line(Stmt::Do(v));
            data
        };
        add(format!("many atomics {shape:?}"), write(shape, 1, &many));
        let size = |s: &mut Page| {
            let level = Some(s.words(LEVEL, U32, 1));
            s.line(s.on, Address::Whole, What::Size { level, mask: 15 }, Ty::of(U32, 4))
        };
        add(format!("size {shape:?}"), read(shape, &size));
        let size = |s: &mut Page| s.line(s.on, Address::Whole, What::Size { level: None, mask: 7 }, Ty::of(U32, 3));
        add(format!("size {shape:?} written"), write(shape, 4, &size));
        for (name, how) in [("point", POINT), ("linear", LINEAR), ("border", (Filter::Linear, Filter::Point, Wrap::Border))] {
            for exact in [false, true] {
                let f = |s: &mut Page| {
                    let level = if exact { Level::Exact(s.words(LOD, F32, 1)) } else { Level::Zero };
                    let how = s.how(how, level);
                    s.sample(how, 15, F32)
                };
                add(format!("sample {shape:?} {name}, a level: {exact}"), read(shape, &f));
            }
        }
        let slopes = |s: &mut Page| {
            let level = Level::Slopes(s.parts(SLOPES, F32, 2 * shape.axes()));
            let how = s.how(POINT, level);
            s.sample(how, 0b1010, F32)
        };
        add(format!("sample {shape:?} by slopes"), read(shape, &slopes));
        let offset = |s: &mut Page| {
            let mut how = s.how(POINT, Level::Zero);
            for k in 0..shape.axes() {
                how.offset[k] = Some(s.b.constant(I32, [3, -2i32 as u32, 1][k]));
            }
            s.sample(how, 7, F16)
        };
        add(format!("sample {shape:?} with an offset"), read(shape, &offset));
    }
    for shape in [D2, D2_ARRAY] {
        let compared = |s: &mut Page| {
            let mut how = s.how(LINEAR, Level::Zero);
            how.sampler = s.sampler(LINEAR, true);
            how.against = Some(s.words(LOD, F32, 1));
            s.sample(how, 1, F32)
        };
        add(format!("comparison {shape:?}"), read(shape, &compared));
        for moved in [false, true] {
            let f = |s: &mut Page| {
                let level = Level::Exact(s.words(LOD, F32, 1));
                let mut how = s.how((Filter::Linear, Filter::Point, Wrap::Border), level);
                if moved {
                    how.offset = [Some(s.words(TEXEL, I32, 1)), Some(s.b.constant(I32, -1i32 as u32)), None];
                }
                let at = s.at(PLACE, F32);
                s.line(s.on, at, What::Gather { channel: 2, how }, Ty::of(F32, 4))
            };
            add(format!("gather {shape:?} at a level, moved: {moved}"), read(shape, &f));
        }
        for channel in 0..4 {
            for moved in 0..3 {
                let f = |s: &mut Page| {
                    let mut how = s.how(POINT, Level::Zero);
                    how.offset = match moved {
                        0 => [None; 3],
                        1 => [Some(s.b.constant(I32, 2)), Some(s.b.constant(I32, -1i32 as u32)), None],
                        _ => [Some(s.words(TEXEL, I32, 1)), Some(s.words(TEXEL + 1, I32, 1)), None],
                    };
                    let at = s.at(PLACE, F32);
                    s.line(s.on, at, What::Gather { channel, how }, Ty::of(F32, 4))
                };
                add(format!("gather {shape:?} of {channel}, moved: {moved}"), read(shape, &f));
            }
        }
    }
    let cube = |s: &mut Page| {
        let how = s.how((Filter::Point, Filter::Point, Wrap::Clamp), Level::Zero);
        s.sample(how, 15, F32)
    };
    add("sample a cube".into(), read(CUBE, &cube));
    add("sample cubes".into(), read(CUBE_ARRAY, &cube));
    for (of, width) in [(F32, 4), (F32, 3), (U32, 2), (I32, 1), (F16, 4), (F16, 1), (U32, 1)] {
        let load = |s: &mut Page| s.load(false, Ty::of(of, width));
        add(format!("load of a typed buffer, {of:?} {width}"), program(Class::Read, Shape::Texels, width, load));
        if width != 3 {
            add(format!("load of a typed buffer written, {of:?} {width}"), write(Shape::Texels, width, &load));
            add(format!("store to a typed buffer, {of:?} {width}"), write(Shape::Texels, width, &|s| s.store(of, width)));
        }
    }
    let size = |s: &mut Page| s.line(s.on, Address::Whole, What::Size { level: None, mask: 1 }, Ty::U32);
    add("size of a typed buffer".into(), read(Shape::Texels, &size));
    let swap = |s: &mut Page| {
        let (at, data, against) = (s.own(), s.words(TEXEL, U32, 1), Some(s.words(LEVEL, U32, 1)));
        s.line(s.on, at, What::Atomic { op: Atomic::CompareSwap, data, against }, Ty::U32)
    };
    add("exchange in a typed buffer".into(), write(Shape::Texels, 1, &swap));
    for shape in [D2, D2_ARRAY, D3, D1] {
        for bias in [None, Some(true), Some(false)] {
            add(format!("sample {shape:?} by the quad, bias {bias:?}"), read(shape, &|s| by_quad(s, From::Whole, bias)));
        }
    }
    for from in [From::BeforeTheArm, From::InTheArm, From::Parts, From::Join] {
        add(format!("sample by the quad, {from:?}"), read(D2_ARRAY, &|s| by_quad(s, from, None)));
    }
    add("chosen by each lane".into(), read(D2, &chosen));
    all
}

/// Where a sample by the quad's level has its coordinates from, and whether it
/// is in an arm that some threads do not take.
#[derive(Debug, Clone, Copy, PartialEq)]
enum From {
    Whole,
    BeforeTheArm,
    InTheArm,
    /// A vector made before the arm and taken apart in it.
    Parts,
    /// Chosen by an `if` before the arm, and read in it.
    Join,
}

fn by_quad(s: &mut Page, from: From, bias: Option<bool>) -> Value {
    let bias = match bias {
        None => Level::Implicit,
        Some(true) => Level::Bias(s.b.f32(1.0)),
        Some(false) => Level::Bias(s.words(BIAS, F32, 1)),
    };
    let how = s.how(POINT, bias);
    let count = s.shape.coordinates();
    let mut at = [None; 4];
    let mut early = Vec::new();
    let mut whole = None;
    match from {
        From::InTheArm => {}
        From::Parts => whole = Some(s.words(QUAD, F32, count as u8)),
        _ => early = s.parts(QUAD, F32, count).into_iter().flatten().collect(),
    }
    let choice = s.words(CHOICE, U32, 1);
    let zero = s.b.u32(0);
    let on = s.b.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[choice, zero]);
    let mut joins = Vec::new();
    if from == From::Join {
        let nothing = s.b.f32(0.0);
        joins = early.iter().map(|_| s.b.join(nothing)).collect();
        // In both arms, so that every thread has its own.
        let set = |b: &mut Build| joins.iter().zip(&early).for_each(|(&j, &v)| b.line(Stmt::Set(j, v)));
        s.b.choose(on, set, set);
    }
    let four = Ty::of(F32, 4);
    let sample = |b: &mut Build, on: Binding, at: [Option<Value>; 4]| {
        let v = b.access(Some(on), Address::Texel(at), What::Sample { mask: 15, how }, four);
        b.line(Stmt::Let(v));
        v
    };
    if from == From::Whole {
        for (at, v) in at.iter_mut().zip(early) {
            *at = Some(v);
        }
        return sample(&mut s.b, s.on, at);
    }
    let nothing = s.b.f32(-1.0);
    let nothing = s.b.make(Op::Vector, four, &[nothing; 4]);
    let made = s.b.join(nothing);
    let (row, texture) = (s.row, s.on);
    let arm = |b: &mut Build| {
        for (k, at) in at.iter_mut().enumerate().take(count) {
            *at = Some(match from {
                From::InTheArm => b.load(whole_words(), bytes(row, 4 * (QUAD + k as u32)), Ty::F32),
                From::Parts => b.make(Op::Part(k as u8), Ty::F32, &[whole.unwrap()]),
                From::Join => b.read(joins[k]),
                _ => early[k],
            });
        }
        let v = sample(b, texture, at);
        b.line(Stmt::Set(made, v));
    };
    s.b.choose(on, arm, |_| {});
    s.b.read(made)
}

fn whole_words() -> Binding {
    whole(ResourceId(1))
}

/// Two textures and two samplers of the heap, chosen by the thread's number.
/// The descriptors of the heap have the numbers of their resources.
fn chosen(s: &mut Page) -> Value {
    s.b.p.resources[0].bound = Bound::Heap;
    let other = s.b.resource(Class::Read, D2, Bound::Heap);
    s.b.p.resources[other.0 as usize].channels = 4;
    let (a, b) = (s.sampler(POINT, false).resource, s.sampler(LINEAR, false).resource);
    let samplers = s.b.resource(Class::Sampler, Shape::Sampler { compares: false }, Bound::Heap);
    let (one, two) = (s.b.u32(1), s.b.u32(2));
    let odd = s.b.make(Op::And, Ty::U32, &[s.thread, one]);
    let zero = s.b.u32(0);
    let odd = s.b.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[odd, zero]);
    let high = s.b.make(Op::And, Ty::U32, &[s.thread, two]);
    let high = s.b.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[high, zero]);
    let mut pick = |when, a: ResourceId, b: ResourceId| {
        let (a, b) = (s.b.u32(a.0), s.b.u32(b.0));
        Some(s.b.make(Op::Select, Ty::U32, &[when, b, a]))
    };
    let on = Binding { index: pick(odd, ResourceId(0), other), ..s.on };
    let sampler = Binding { resource: samplers, index: pick(high, a, b), per_lane: true };
    s.on = Binding { per_lane: true, ..on };
    let how = Sampling { sampler, level: Level::Zero, against: None, offset: [None; 3], least: None };
    // The slots of the fixed ones are what this test is not about, and a
    // resource no line names has none.
    s.sample(how, 15, F32)
}

#[allow(dead_code, reason = "for the validator alone")]
/// Programs that are only valid: `run` has no model of what they ask.
pub fn valid() -> Vec<Case> {
    let mut all = Vec::new();
    let read = |shape, f: &dyn Fn(&mut Page) -> Value| program(Class::Read, shape, 4, f);
    for shape in [Shape::Texture2D { array: false, samples: true }, Shape::Texture2D { array: true, samples: true }] {
        all.push((format!("load {shape:?}"), read(shape, &|s| s.load(false, Ty::of(F32, 4)))));
        let size = |s: &mut Page| s.line(s.on, Address::Whole, What::Size { level: None, mask: 15 }, Ty::of(U32, 4));
        all.push((format!("size {shape:?}"), read(shape, &size)));
    }
    for shape in [CUBE, CUBE_ARRAY] {
        let f = |s: &mut Page| {
            let level = Level::Slopes(s.parts(SLOPES, F32, 6));
            let how = s.how(LINEAR, level);
            s.sample(how, 15, F32)
        };
        all.push((format!("sample {shape:?} by slopes"), read(shape, &f)));
        let f = |s: &mut Page| {
            let (how, at) = (s.how(POINT, Level::Zero), s.at(PLACE, F32));
            s.line(s.on, at, What::Gather { channel: 1, how }, Ty::of(F16, 4))
        };
        all.push((format!("gather {shape:?}"), read(shape, &f)));
        let size = |s: &mut Page| s.line(s.on, Address::Whole, What::Size { level: None, mask: 15 }, Ty::of(U32, 4));
        all.push((format!("size {shape:?}"), read(shape, &size)));
    }
    all.push(("sample a cube by the quad".into(), read(CUBE, &|s| by_quad(s, From::BeforeTheArm, Some(false)))));
    for shape in [D2, D2_ARRAY, CUBE] {
        let f = |s: &mut Page| {
            let mut how = s.how(LINEAR, Level::Zero);
            how.sampler = s.sampler(LINEAR, true);
            how.against = Some(s.words(LOD, F32, 1));
            let at = s.at(PLACE, F32);
            s.line(s.on, at, What::Gather { channel: 0, how }, Ty::of(F32, 4))
        };
        all.push((format!("gather and compare {shape:?}"), read(shape, &f)));
    }
    for of in [U16, Scalar::I16] {
        let f = |s: &mut Page| {
            let v = s.load(false, Ty::of(of, 2));
            let [x, y] = [0, 1].map(|k| s.b.make(Op::Part(k), Ty::one(of), &[v]));
            s.b.make(Op::PackHalves, Ty::U32, &[x, y])
        };
        all.push((format!("load {of:?}"), read(D2, &f)));
    }
    let mut p = program(Class::Write, D2, 4, |s| s.store(F32, 4));
    for a in &mut p.accesses {
        a.coherent = true;
    }
    all.push(("coherent".into(), p));
    let table = |s: &mut Page| {
        let mut how = s.how(POINT, Level::Zero);
        let bound = Bound::Table { slot: 3, dword: 8, count: None };
        how.sampler = whole(s.b.resource(Class::Sampler, Shape::Sampler { compares: false }, bound));
        how.least = None;
        s.sample(how, 15, F32)
    };
    all.push(("a sampler of a table".into(), read(D2, &table)));
    all
}
