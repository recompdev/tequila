use super::*;
use crate::build::{Build, entry, whole};
use crate::clean::check::check;
use crate::clean::*;

/// A sample by the quad's level at `(x, x)`, where `f` writes the lines: the
/// first of its arguments does the sample. The clean program after the pass.
fn after(f: impl FnOnce(&mut Build, &dyn Fn(&mut Build, Value), Value)) -> Clean {
    let mut p = before(f);
    assert!(run(&mut p));
    check(&p).unwrap();
    p
}

fn before(f: impl FnOnce(&mut Build, &dyn Fn(&mut Build, Value), Value)) -> Clean {
    let mut b = Build::new([64, 1, 1]);
    let texture = b.resource(Class::Read, Shape::Texture2D { array: false, samples: false }, entry(0));
    let sampler = b.resource(Class::Sampler, Shape::Sampler { compares: false }, Bound::Heap);
    let (n, zero) = (b.input(Input::GroupIndex, Ty::U32), b.u32(0));
    let sampler = Binding { resource: sampler, index: Some(zero), per_lane: false };
    let how = Sampling { sampler, level: Level::Implicit, against: None, offset: [None; 3], least: None };
    let sample = |b: &mut Build, x: Value| {
        let at = Address::Texel([Some(x), Some(x), None, None]);
        let v = b.access(Some(whole(texture)), at, What::Sample { mask: 1, how }, Ty::F32);
        b.line(Stmt::Let(v));
    };
    f(&mut b, &sample, n);
    b.finish()
}

/// The place of the first difference: how many lines are in front of it in the
/// main body, `None` for one in an arm or a loop.
fn first(p: &Clean) -> Option<usize> {
    p.body(p.main).iter().position(|s| matches!(s, Stmt::Let(v) if p.def(*v).op == Op::CoarseDx))
}

fn float(b: &mut Build, n: Value) -> Value {
    b.make(Op::UnsignedToFloat, Ty::F32, &[n])
}

#[test]
fn a_difference_is_made_where_every_lane_has_the_coordinate() {
    // In front of the branch, not in the arm.
    let p = after(|b, sample, n| {
        let x = float(b, n);
        let one = b.u32(1);
        let on = b.less(n, one);
        b.choose(on, |b| sample(b, x), |_| {});
    });
    assert_eq!(first(&p), Some(2));
    // A join is read again there, behind the lines that set it.
    let p = after(|b, sample, n| {
        let x = float(b, n);
        let j = b.join(x);
        let one = b.u32(1);
        let on = b.less(n, one);
        b.choose(on, |b| {
            let x = b.read(j);
            sample(b, x);
        }, |_| {});
    });
    assert_eq!(first(&p), Some(4));
    // Another turn sets it: the differences are of this turn.
    let p = after(|b, sample, n| {
        let x = float(b, n);
        let j = b.join(x);
        b.turns(|b, name| {
            let x = b.read(j);
            sample(b, x);
            let two = b.make(Op::FloatAdd, Ty::F32, &[x, x]);
            b.line(Stmt::Set(j, two));
            b.line(Stmt::Break(name));
        });
    });
    assert_eq!(first(&p), None);
}

/// The coordinate is one register, its differences are two or more: they are not
/// carried through what stands in between.
#[test]
fn a_difference_is_made_as_late_as_the_same_lanes_run() {
    let made = |between: fn(&mut Build, Value), twice: bool| {
        let p = after(|b, sample, n| {
            let x = float(b, n);
            let one = b.u32(1);
            let on = b.less(n, one);
            if twice {
                b.choose(on, |b| sample(b, x), |_| {});
            }
            between(b, on);
            b.choose(on, |b| sample(b, x), |_| {});
        });
        let lines = p.body(p.main);
        // How many branches and loops are in front of it.
        lines[..first(&p).unwrap()].iter().filter(|s| matches!(s, Stmt::If { .. } | Stmt::Loop { .. })).count()
    };
    let turns: fn(&mut Build, Value) = |b, on| {
        b.turns(|b, name| {
            b.choose(on, |b| b.line(Stmt::Break(name)), |_| {});
            b.line(Stmt::Break(name));
        });
    };
    assert_eq!(made(turns, false), 1);
    // Some lanes end there: they are neighbours too.
    assert_eq!(made(|b, on| b.choose(on, |b| b.line(Stmt::Return), |_| {}), false), 0);
    // Once for both samples.
    assert_eq!(made(turns, true), 0);
}

#[test]
fn one_place_for_the_wave_is_the_finest_level() {
    let p = after(|b, sample, _| {
        let half = b.f32(0.5);
        sample(b, half);
    });
    assert_eq!(first(&p), None);
    let Some(What::Sample { how, .. }) = p.accesses.last().map(|a| a.what) else { panic!() };
    assert_eq!(how.level, Level::Zero);
}

/// The levels of the sample of a stage, in a branch or not, of a coordinate
/// made in front of it or there.
fn level(stage: Stage, branch: bool, there: bool) -> Level {
    let mut p = before(|b, sample, _| {
        let x = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::F32);
        let one = b.f32(1.0);
        let before = b.make(Op::FloatMul, Ty::F32, &[x, x]);
        let line = |b: &mut Build| {
            let x = if there { b.make(Op::FloatMul, Ty::F32, &[x, x]) } else { before };
            sample(b, x);
        };
        if branch {
            let on = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[x, one]);
            b.choose(on, line, |_| {});
        } else {
            line(b);
        }
    });
    p.stage = stage;
    run(&mut p);
    let mut found = None;
    each(&p, p.main, &mut |s| {
        if let Stmt::Let(v) = s
            && let Op::Access(a) = p.def(v).op
            && let Some(how) = p.access(a).sampling()
        {
            found = Some(how.level);
        }
    });
    found.unwrap()
}

#[test]
fn a_pixel_keeps_the_level_of_its_quad_where_it_has_one() {
    let pixel = Stage::Pixel { early_depth: false };
    assert_eq!(level(pixel, false, false), Level::Implicit);
    assert!(matches!(level(pixel, true, false), Level::Slopes(_)));
    assert_eq!(level(pixel, true, true), Level::Implicit);
    assert_eq!(level(Stage::Vertex, true, false), Level::Zero);
}
