use super::*;
use crate::build::{Build, bytes, whole};
use crate::clean::{At, Bound, Class, Compare, Input, Interpolation, Parameter, Place, Semantic, Shape, Stage, Ty, check};

/// A program of three numbers of the engine, `x`, `y` and `z`, and the rows of a
/// matrix in one buffer; what `f` makes is a part of the position.
fn program(f: impl FnOnce(&mut Build, [Value; 3], [Value; 3]) -> Value) -> Clean {
    make(Semantic::Position, f)
}

/// The same, with another output, and stored.
fn make(semantic: Semantic, f: impl FnOnce(&mut Build, [Value; 3], [Value; 3]) -> Value) -> Clean {
    let mut b = Build::new([1; 3]);
    b.p.stage = Stage::Vertex;
    let interpolation = Interpolation::Smooth { perspective: false, at: At::Center };
    let place = Some(Place { row: 0, column: 0 });
    b.p.interface.outputs = vec![Parameter { semantic, index: 0, ty: Ty::F32, interpolation, place }];
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
    let matrix = b.resource(Class::Read, Shape::Bytes, Bound::Heap);
    let point = [0, 1, 2].map(|word| b.input(Input::RootConstant { slot: 0, word }, Ty::F32));
    let rows = [0, 16, 32].map(|at| b.load(whole(matrix), bytes(None, at), Ty::F32));
    let r = f(&mut b, point, rows);
    b.store(whole(out), bytes(None, 0), r);
    b.write(Op::Output(0), &[r]);
    let mut p = b.finish();
    run(&mut p);
    crate::dead::dead(&mut p);
    check::check(&p).unwrap();
    p
}

fn op(b: &mut Build, op: Op, args: &[Value]) -> Value {
    let v = b.make(op, Ty::F32, args);
    b.p.values[v.0 as usize].precise = matches!(op, Op::MulAdd | Op::FloatMul);
    v
}

/// What is stored, written out.
fn text(p: &Clean) -> String {
    fn of(p: &Clean, v: Value) -> String {
        let d = p.def(v);
        let args: Vec<String> = d.args.iter().filter(|&&a| a != Value::NONE).map(|&a| of(p, a)).collect();
        match d.op {
            Op::Input(Input::RootConstant { word, .. }) => ["x", "y", "z"][usize::from(word)].into(),
            Op::Access(a) => match p.access(a).at {
                Address::Bytes(o) => format!("m{}", o.fixed / 16),
                _ => unreachable!(),
            },
            Op::FloatNeg => format!("-{}", args[0]),
            Op::FloatMul => args.join("*"),
            Op::FloatAdd => format!("({} + {})", args[0], args[1]),
            Op::Fused => format!("[{}*{} + {}]", args[0], args[1], args[2]),
            Op::Join(_) => "join".into(),
            Op::Select => "one".into(),
            Op::Compare(_) => String::new(),
            _ => unreachable!("{:?}", d.op),
        }
    }
    let stored = p.accesses.iter().find_map(|a| if let crate::clean::What::Store { data, .. } = a.what { Some(data) } else { None });
    of(p, stored.unwrap())
}

/// `x * m0 + y * m1 + z * m2 + y`, with the products in the sums as each program
/// likes, one of them read by someone else too.
#[test]
fn a_row_has_one_form_wherever_the_console_put_its_products() {
    let one = |b: &mut Build, [x, y, z]: [Value; 3], m: [Value; 3]| {
        let s = op(b, Op::FloatMul, &[x, m[0]]);
        let s = op(b, Op::MulAdd, &[y, m[1], s]);
        let s = op(b, Op::MulAdd, &[z, m[2], s]);
        op(b, Op::FloatAdd, &[s, y])
    };
    let other = |b: &mut Build, [x, y, z]: [Value; 3], m: [Value; 3]| {
        let s = op(b, Op::FloatMul, &[y, m[1]]);
        let s = op(b, Op::MulAdd, &[x, m[0], s]);
        let last = op(b, Op::FloatMul, &[z, m[2]]);
        let s = op(b, Op::FloatAdd, &[s, last]);
        op(b, Op::FloatAdd, &[s, y])
    };
    assert_eq!(text(&program(one)), "([z*m2 + [y*m1 + x*m0]] + y)");
    assert_eq!(text(&program(other)), text(&program(one)));
}

#[test]
fn a_turned_product_keeps_its_sign() {
    let p = program(|b, [x, y, z], _| {
        let less = op(b, Op::FloatMul, &[x, y]);
        let less = op(b, Op::FloatNeg, &[less]);
        op(b, Op::FloatAdd, &[z, less])
    });
    assert_eq!(text(&p), "[-x*y + z]");
}

/// Either product could go in, and nothing says which; and a value from two arms
/// that is a product in one. Two passes have to choose alike for a position, and
/// for nothing else.
#[test]
fn a_sum_stays_apart_where_the_choice_is_not_the_sums() {
    for (semantic, two, hidden) in [
        (Semantic::Position, "(y*z + x*y)", "(y*m0 + one)"),
        (Semantic::Named("NORMAL".into()), "[y*z + x*y]", "[y*m0 + one]"),
    ] {
        let p = make(semantic.clone(), |b, [x, y, z], _| {
            let one = op(b, Op::FloatMul, &[x, y]);
            op(b, Op::MulAdd, &[y, z, one])
        });
        assert_eq!(text(&p), two);
        let p = make(semantic, |b, [x, y, z], m| {
            let one = op(b, Op::FloatMul, &[x, y]);
            let is = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[x, z]);
            let one = b.make(Op::Select, Ty::F32, &[is, one, z]);
            op(b, Op::MulAdd, &[y, m[0], one])
        });
        assert_eq!(text(&p), hidden);
    }
}

/// The rows of a matrix, as programs ask for them.
#[derive(Debug, Clone, Copy)]
enum Asked {
    Number,
    /// Somebody else counts with the word.
    Whole,
    OfAVector,
    OfWholeWords,
    FirstLane,
    /// The row is part of what is computed of the address.
    Computed,
}

/// `x * m0 + y * m1`, the second row read as `how` says, the first in the sum as
/// the console has it; whether the second product went into the sum.
fn second_goes_in(how: Asked, first_too: bool) -> bool {
    let p = program(|b, [x, y, _], _| {
        let matrix = whole(b.resource(Class::Read, Shape::Bytes, Bound::Heap));
        let of = b.input(Input::RootConstant { slot: 0, word: 3 }, Ty::U32);
        let row = |b: &mut Build, how: Asked, at: u32| {
            let four = |scalar| Ty { scalar, width: 4 };
            match how {
                Asked::Number => b.load(matrix, bytes(of, at), Ty::F32),
                Asked::Whole => {
                    let word = b.load(matrix, bytes(of, at), Ty::U32);
                    b.make(Op::Bits, Ty::F32, &[word])
                }
                Asked::OfAVector => {
                    let row = b.load(matrix, bytes(of, at - 12), four(Scalar::F32));
                    b.make(Op::Part(3), Ty::F32, &[row])
                }
                Asked::OfWholeWords => {
                    let row = b.load(matrix, bytes(of, at - 12), four(Scalar::U32));
                    let word = b.make(Op::Part(3), Ty::U32, &[row]);
                    b.make(Op::Bits, Ty::F32, &[word])
                }
                Asked::FirstLane => {
                    let row = b.load(matrix, bytes(of, at), Ty::F32);
                    b.make(Op::FirstLane, Ty::F32, &[row])
                }
                Asked::Computed => {
                    let by = b.constant(Scalar::U32, at);
                    let of = b.make(Op::IntAdd, Ty::U32, &[of, by]);
                    b.load(matrix, bytes(of, 0), Ty::F32)
                }
            }
        };
        let [m0, m1] = [(12, if first_too { how } else { Asked::Number }), (28, how)].map(|(at, how)| row(b, how, at));
        let second = op(b, Op::FloatMul, &[y, m1]);
        op(b, Op::MulAdd, &[x, m0, second])
    });
    let sums: Vec<_> = p.values.iter().filter(|d| d.op == Op::Fused).collect();
    let y = Op::Input(Input::RootConstant { slot: 0, word: 1 });
    matches!(sums[..], [sum] if sum.args[..2].iter().any(|&v| p.def(v).op == y))
}

/// The colour pass of a character read one number of the camera also as a whole
/// one, and rounded the position otherwise than the depth in front of it.
#[test]
fn how_a_number_is_read_does_not_choose_the_product() {
    use Asked::*;
    for how in [Number, Whole, OfAVector, OfWholeWords, FirstLane, Computed] {
        for first_too in [false, true] {
            assert!(second_goes_in(how, first_too), "{how:?}, both {first_too}");
        }
    }
}

/// A product that went by as a whole number goes in like the bare one.
#[test]
fn a_product_is_seen_behind_its_bits() {
    let p = program(|b, [x, y, z], _| {
        let one = op(b, Op::FloatMul, &[x, y]);
        let word = b.make(Op::Bits, Ty::U32, &[one]);
        let one = b.make(Op::Bits, Ty::F32, &[word]);
        op(b, Op::FloatAdd, &[z, one])
    });
    assert_eq!(text(&p), "[x*y + z]");
}
