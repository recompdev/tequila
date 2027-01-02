//! The test of a box against the farthest depth, as a program that culls has
//! it: up to four gathers at a level the program names, the texels outside the
//! box left out, and of the rest the least.

use crate::build::{Build, bytes, entry, whole};
use tequila_ssa_decompiler::clean::*;

/// Words of a thread: the place in the picture, texels of the box across and
/// down (1 to 4), the level.
pub const IN: usize = 5;
pub const THREADS: usize = 64;

/// What is not as in such a program.
#[allow(dead_code, reason = "for the unit tests of the rule")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum But {
    Nothing,
    /// A texel is stored too.
    AlsoStored,
    /// The least of three texels and the greatest of them and the fourth.
    Greatest,
    /// The texel behind both edges counts where the one across does.
    OtherQuestion,
    /// 1 where a texel does not count, and it is not in the minimum.
    OtherInstead,
    /// The first texel may not count.
    FirstLeftOut,
    /// An offset only known as it runs.
    Moved,
    /// The least level is a half one.
    HalfLevel,
    /// The texels are whole numbers.
    Whole,
}

/// The sampler of such a program: an average, 0 past the edges.
pub const SAMPLER: Sampler = Sampler {
    min: Filter::Linear,
    mag: Filter::Linear,
    mip: Filter::Linear,
    anisotropy: 1,
    wrap: [Wrap::Border; 3],
    least_lod: 0,
    most_lod: 3072,
    lod_bias: 0,
    fold: Fold::Average,
    test: Test::Never,
    border: Border::TransparentBlack,
    rounds: false,
};

/// Resource 0 is the picture, 1 the words of the threads, 2 an answer for each.
pub fn program(but: But) -> Clean {
    let mut b = Build::new([THREADS as u32, 1, 1]);
    let picture = whole(b.resource(Class::Read, Shape::Texture2D { array: false, samples: false }, entry(0)));
    b.p.resources[0].element = if but == But::Whole { Element::Unsigned } else { Element::Float };
    b.p.resources[0].channels = 1;
    let input = whole(b.resource(Class::Read, Shape::Bytes, entry(1)));
    let out = whole(b.resource(Class::Write, Shape::Bytes, entry(2)));
    let own = Sampler { least_lod: if but == But::HalfLevel { 128 } else { 0 }, ..SAMPLER };
    let sampler = whole(b.resource(Class::Sampler, Shape::Sampler { compares: false }, Bound::Fixed(own)));
    let thread = b.input(Input::DispatchThread(0), Ty::U32);
    let (size, four) = (b.u32(4 * IN as u32), b.u32(4));
    let row = b.make(Op::IntMul, Ty::U32, &[thread, size]);
    let to = b.make(Op::IntMul, Ty::U32, &[thread, four]);
    let [x, y, level] = [0, 1, 4].map(|k| b.load(input, bytes(row, 4 * k), Ty::F32));
    let [across, down] = [2, 3].map(|k| b.load(input, bytes(row, 4 * k), Ty::U32));
    let far = b.f32(1.0);
    let least = b.join(far);
    let one = |b: &mut Build, ox: u32, oy: u32| {
        let [right, below] = [(across, ox), (down, oy)].map(|(n, o)| {
            let k = b.u32(o + 1);
            b.less(k, n)
        });
        let offset = [ox, oy].map(|o| Some(if but == But::Moved { across } else { b.constant(Scalar::I32, o) }));
        let how = Sampling { sampler, level: Level::Exact(level), against: None, offset: [offset[0], offset[1], None], least: None };
        let at = Address::Texel([Some(x), Some(y), None, None]);
        let four = b.access(Some(picture), at, What::Gather { channel: 0, how }, Ty::of(Scalar::F32, 4));
        b.line(Stmt::Let(four));
        let [t0, t1, t2, t3] = [0, 1, 2, 3].map(|k| b.make(Op::Part(k), Ty::F32, &[four]));
        let had = b.read(least);
        let instead = if but == But::OtherInstead { b.f32(1.0) } else { had };
        let choose = |b: &mut Build, when, v| b.make(Op::Select, Ty::F32, &[when, v, instead]);
        let both = b.make(Op::BoolAnd, Ty::BOOL, &[below, right]);
        let t2 = choose(b, right, t2);
        let t1 = choose(b, if but == But::OtherQuestion { right } else { both }, t1);
        let t0 = choose(b, below, t0);
        let t3 = if but == But::FirstLeftOut { choose(b, right, t3) } else { t3 };
        if but == But::AlsoStored {
            b.store(out, bytes(to, 0), t3);
        }
        let p = b.make(Op::FloatMin, Ty::F32, &[t0, t1]);
        let q = b.make(Op::FloatMin, Ty::F32, &[t2, had]);
        let q = b.make(if but == But::Greatest { Op::FloatMax } else { Op::FloatMin }, Ty::F32, &[t3, q]);
        let all = b.make(Op::FloatMin, Ty::F32, &[q, p]);
        b.line(Stmt::Set(least, all));
    };
    one(&mut b, 0, 0);
    let two = b.u32(2);
    let [wide, high] = [across, down].map(|n| b.less(two, n));
    b.choose(wide, |b| one(b, 2, 0), |_| {});
    b.choose(high, |b| {
        one(b, 0, 2);
        b.choose(wide, |b| one(b, 2, 2), |_| {});
    }, |_| {});
    let answer = b.read(least);
    b.store(out, bytes(to, 0), answer);
    b.finish()
}
