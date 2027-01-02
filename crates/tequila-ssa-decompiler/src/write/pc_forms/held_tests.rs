use super::*;
use crate::build::Build;
use crate::clean::check::check;
use crate::clean::{Place as Column, *};
use crate::run::{Memory, Shaded, shade};

const LANES: usize = 8;

/// What pixels write, whose one input is `[x, choice]`, and which run `f`.
fn drawn(p: &Clean) -> Vec<[u32; 4]> {
    let x = |lane: usize| [1.0f32 + (lane * lane) as f32, if lane % 4 == 1 { 1.0 } else { 0.0 }];
    let one = (0..LANES).map(|lane| [x(lane)[0].to_bits(), x(lane)[1].to_bits(), 0, 0]).collect();
    let given = Shaded { inputs: vec![one], live: vec![true; LANES], ..Shaded::default() };
    shade(p, LANES, given, &mut Memory::default()).unwrap().outputs.remove(0)
}

/// A value that some of a quad make is asked where they make it, not in the
/// branch further in that fewer still take.
#[test]
fn the_question_stands_where_the_value_is_made() {
    let op = Op::QuadSwizzle(0b10_11_00_01);
    let before = program(|b, x| {
        let x = b.make(Op::FloatMul, Ty::F32, &[x, x]);
        let nothing = b.f32(0.0);
        let found = b.join(nothing);
        let few = b.f32(9.0);
        let on = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[few, x]);
        b.choose(on, |b| { let v = b.make(op, Ty::F32, &[x]); b.line(Stmt::Set(found, v)) }, |_| {});
        b.read(found)
    });
    let mut after = before.clone();
    assert!(run(&mut after));
    check(&after).unwrap();
    let asks = |p: &Clean, b| p.body(Body(b)).iter().any(|s| matches!(s, Stmt::Let(v) if p.def(*v).op == op));
    let outer = (0..after.bodies.len() as u32).find(|&b| after.body(Body(b)).iter().any(|s| matches!(s, Stmt::If { .. })) && Body(b) != after.main);
    assert!(asks(&after, outer.unwrap()));
    assert_eq!(drawn(&before), drawn(&after));
}

/// A pixel that sets what it writes in a branch only some of a quad take.
fn program(f: impl FnOnce(&mut Build, Value) -> Value) -> Clean {
    let mut b = Build::new([1; 3]);
    b.p.stage = Stage::Pixel { early_depth: false };
    b.p.helpers = true;
    let two = Ty::of(Scalar::F32, 2);
    let smooth = Interpolation::Smooth { perspective: true, at: At::Center };
    let place = Some(Column { row: 0, column: 0 });
    let parameter = |semantic, ty, interpolation| Parameter { semantic, index: 0, ty, interpolation, place };
    b.p.interface.inputs = vec![parameter(Semantic::Named("A".into()), two, smooth)];
    b.p.interface.outputs = vec![parameter(Semantic::Target, Ty::F32, Interpolation::None)];
    let [x, choice] = [0, 1].map(|part| b.input(Input::Parameter { number: 0, part }, Ty::F32));
    let nothing = b.f32(-1.0);
    let made = b.join(nothing);
    let square = b.make(Op::FloatMul, Ty::F32, &[x, x]);
    let zero = b.f32(0.0);
    let on = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[zero, choice]);
    b.choose(
        on,
        |b| {
            let v = f(b, square);
            b.line(Stmt::Set(made, v));
        },
        |_| {},
    );
    let v = b.read(made);
    b.write(Op::Output(0), &[v]);
    b.finish()
}

#[test]
fn a_neighbour_that_is_not_there_gives_what_it_had() {
    for op in [Op::QuadSwizzle(0b10_11_00_01), Op::CoarseDx, Op::FineDy] {
        let before = program(|b, x| b.make(op, Ty::F32, &[x]));
        let mut after = before.clone();
        assert!(run(&mut after));
        check(&after).unwrap();
        let whole = together(&after);
        let asks = after.values.iter().zip(whole).filter(|(d, _)| d.op == op);
        assert_eq!(asks.map(|(_, whole)| whole).collect::<Vec<_>>(), [true], "{op:?}");
        assert_eq!(drawn(&before), drawn(&after), "{op:?}");
        assert!(drawn(&before)[1][0] != 0, "{op:?}");
        // Made in the branch: it stays.
        let mut late = program(|b, x| {
            let x = b.make(Op::FloatMul, Ty::F32, &[x, x]);
            b.make(op, Ty::F32, &[x])
        });
        run(&mut late);
        assert!(late.body(Body(1)).iter().any(|s| matches!(s, Stmt::Let(v) if late.def(*v).op == op)), "{op:?}");
    }
}
