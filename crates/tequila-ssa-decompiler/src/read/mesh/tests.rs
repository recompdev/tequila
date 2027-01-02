//! Small programs that end as the console's compiler ends them.

use super::*;
use crate::build::{Build, bytes, whole};
use crate::clean::{At, Bound, Class, Interface, Interpolation, Parameter, Place, Semantic, Shape, Stage};
use crate::run::{Memory, Shaded, shade};

const MOST: [u32; 2] = [12, 5];

/// How a program differs from the plain one.
#[derive(Default, Clone, Copy)]
struct Form {
    /// The counts are numbers of the text.
    counts: Option<[u32; 2]>,
    /// The most triangles that the ending asks for, where it is not the
    /// program's own.
    most: Option<u32>,
    /// The ending does not ask whether there are no vertices.
    forgets: bool,
    /// The corners come packed, through a join.
    packed: bool,
    /// The author has an `if (index < vertices)` of its own.
    own_branch: bool,
    /// What a register has after the request, and who reads it.
    left: Option<Left>,
}

#[derive(Clone, Copy, PartialEq)]
enum Left {
    /// The vertices read the count, or the triangle that is not drawn.
    Output,
    /// The lanes that did not ask have another number in it.
    Unlike,
    /// An `if` hangs on it.
    Question,
}

fn or(b: &mut Build, all: &[Value]) -> Value {
    all[1..].iter().fold(all[0], |a, &v| b.make(Op::BoolOr, Ty::BOOL, &[a, v]))
}

fn program(form: Form) -> Clean {
    let mut b = Build::new([1; 3]);
    b.p.stage = Stage::Mesh { threads: [16, 1, 1], vertices: MOST[0], primitives: MOST[1] };
    let position = Parameter {
        semantic: Semantic::Position,
        index: 0,
        ty: Ty::of(Scalar::F32, 4),
        interpolation: Interpolation::Smooth { perspective: false, at: At::Center },
        place: Some(Place { row: 0, column: 0 }),
    };
    b.p.interface = Interface { inputs: vec![], outputs: vec![position], primitives: vec![] };
    let data = b.resource(Class::Read, Shape::Bytes, Bound::Root { slot: 0 });
    let me = b.input(Input::GroupIndex, Ty::U32);
    let (zero, one) = (b.u32(0), b.u32(1));
    let [v, t] = match form.counts {
        Some(all) => all.map(|k| b.u32(k)),
        None => [0, 4].map(|at| b.load(whole(data), bytes(None, at), Ty::U32)),
    };
    let mut x = b.make(Op::UnsignedToFloat, Ty::F32, &[me]);
    if form.own_branch {
        let nothing = b.f32(0.0);
        let j = b.join(nothing);
        let has = b.less(me, v);
        let twice = |b: &mut Build| {
            let y = b.make(Op::FloatAdd, Ty::F32, &[x, x]);
            b.line(Stmt::Set(j, y));
        };
        b.choose(has, twice, |_| {});
        x = b.read(j);
    }
    let first_index = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[me, zero]);
    let bad = form.counts.is_none().then(|| {
        let most = [b.u32(MOST[0]), b.u32(form.most.unwrap_or(MOST[1]))];
        let mut asked = vec![b.less(most[0], v), b.less(most[1], t), b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[t, zero])];
        if !form.forgets {
            asked.push(b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[v, zero]));
        }
        let any = or(&mut b, &asked);
        let bit = b.make(Op::Select, Ty::U32, &[any, one, zero]);
        let bit = b.make(Op::FirstLane, Ty::U32, &[bit]);
        b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[bit, one])
    });
    let held = [v, t].map(|n| {
        let Some(bad) = bad else { return n };
        let n = b.make(Op::Select, Ty::U32, &[bad, one, n]);
        b.make(Op::FirstLane, Ty::U32, &[n])
    });
    let left = form.left.map(|_| b.join(zero));
    let chosen = bad.map(|bad| b.make(Op::Select, Ty::U32, &[bad, one, v]));
    let keep = move |b: &mut Build, v: Value| {
        if let Some(j) = left {
            b.line(Stmt::Set(j, v));
        }
    };
    let ask = |b: &mut Build| {
        b.write(Op::MeshCounts, &held);
        let Some(bad) = bad else { return };
        let nothing = |b: &mut Build| {
            b.effect(Op::GroupBarrier { meets: true });
            let none = b.u32(NOT_DRAWN);
            b.write(Op::Triangle, &[me, none]);
            keep(b, none);
        };
        b.choose(bad, nothing, |b| keep(b, chosen.unwrap()));
    };
    let unlike = if form.left == Some(Left::Unlike) { Some(zero) } else { chosen };
    b.choose(first_index, ask, |b| keep(b, unlike.unwrap_or(zero)));
    if let Some(j) = left {
        let word = b.read(j);
        let y = b.make(Op::UnsignedToFloat, Ty::F32, &[word]);
        if form.left == Some(Left::Question) {
            let zero = b.f32(0.0);
            let has = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[zero, y]);
            let store = |b: &mut Build| b.effect(Op::GroupBarrier { meets: false });
            b.choose(has, store, |_| {});
        }
        x = y;
    }
    b.effect(Op::GroupBarrier { meets: true });
    let guarded = |b: &mut Build, n: Value| {
        let n = b.make(Op::FirstLane, Ty::U32, &[n]);
        let has = b.less(me, n);
        let Some(bad) = bad else { return has };
        let good = b.make(Op::BoolNot, Ty::BOOL, &[bad]);
        b.make(Op::BoolAnd, Ty::BOOL, &[good, has])
    };
    let has = guarded(&mut b, t);
    let triangle = |b: &mut Build| {
        let (ten, twenty, low) = (b.u32(10), b.u32(20), b.u32(0x3FF));
        let word = if form.packed {
            let j = b.join(zero);
            let loaded = |b: &mut Build| {
                let four = b.u32(4);
                let at = b.make(Op::IntMul, Ty::U32, &[me, four]);
                let w = b.load(whole(data), bytes(at, 16), Ty::U32);
                b.line(Stmt::Set(j, w));
            };
            b.choose(has, loaded, |_| {});
            b.read(j)
        } else {
            let next = [1, 2].map(|k| {
                let k = b.u32(k);
                b.make(Op::IntAdd, Ty::U32, &[me, k])
            });
            let second = b.make(Op::ShiftLeft, Ty::U32, &[next[0], ten]);
            let third = b.make(Op::ShiftLeft, Ty::U32, &[next[1], twenty]);
            let word = b.make(Op::Or, Ty::U32, &[me, second]);
            b.make(Op::Or, Ty::U32, &[word, third])
        };
        let corners = [
            b.make(Op::And, Ty::U32, &[word, low]),
            b.make(Op::UnsignedField, Ty::U32, &[word, ten, ten]),
            b.make(Op::UnsignedField, Ty::U32, &[word, twenty, ten]),
        ];
        let missing = corners.map(|c| b.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[v, c]));
        let missing = or(b, &missing);
        let none = b.u32(NOT_DRAWN);
        let word = b.make(Op::Select, Ty::U32, &[missing, none, word]);
        b.write(Op::Triangle, &[me, word]);
    };
    b.choose(has, triangle, |_| {});
    let has = guarded(&mut b, v);
    let vertex = |b: &mut Build| {
        let whole = b.make(Op::Vector, Ty::of(Scalar::F32, 4), &[x, x, x, x]);
        b.write(Op::VertexOutput(0), &[me, whole]);
    };
    b.choose(has, vertex, |_| {});
    b.finish()
}

/// The program without its ending, and what it makes of six vertices, two
/// triangles and the packed corners 3, 4, 5.
fn read(form: Form) -> (Clean, Shaded) {
    let mut p = program(form);
    ending(&mut p).unwrap();
    crate::read::tidy::tidy(&mut p).unwrap();
    crate::clean::check::check(&p).unwrap();
    let packed = 3 | 4 << 10 | 5 << 20;
    let mut memory = Memory { buffers: vec![vec![6, 2, 0, 0, packed, packed, 0, 0]], ..Memory::default() };
    let made = shade(&p, 16, Shaded::default(), &mut memory).unwrap();
    (p, made)
}

fn count(p: &Clean, of: impl Fn(&Clean, &Stmt) -> bool) -> usize {
    let mut n = 0;
    crate::clean::each_line(p, p.main, &mut |s| n += usize::from(of(p, &s)));
    n
}

fn does(op: Op) -> impl Fn(&Clean, &Stmt) -> bool {
    move |p, s| matches!(*s, Stmt::Do(v) if p.def(v).op == op)
}

fn branches(p: &Clean) -> usize {
    count(p, |_, s| matches!(s, Stmt::If { .. }))
}

#[test]
fn the_ending_goes_and_the_authors_lines_stay() {
    for form in [Form::default(), Form { counts: Some([6, 2]), ..Form::default() }] {
        let (p, made) = read(form);
        assert_eq!(made.counts, [6, 2]);
        assert_eq!(made.triangles[..2], [[0, 1, 2], [1, 2, 3]]);
        assert_eq!(made.outputs[0][5], [5f32.to_bits(); 4]);
        assert_eq!((count(&p, does(Op::MeshCounts)), count(&p, does(Op::GroupBarrier { meets: true })), branches(&p)), (1, 0, 2));
        assert_eq!(count(&p, |p, s| matches!(*s, Stmt::Let(v) if p.def(v).op == Op::Select)), 0);
    }
}

#[test]
fn an_ending_of_another_form_is_refused() {
    let own = Form::default();
    for form in [Form { most: Some(9), ..own }, Form { forgets: true, ..own }] {
        let why = ending(&mut program(form)).unwrap_err().to_string();
        assert!(why.starts_with(FORM), "{why}");
    }
    for left in [Left::Unlike, Left::Question] {
        let why = ending(&mut program(Form { left: Some(left), ..own })).unwrap_err().to_string();
        assert!(why.starts_with(FORM), "{why}");
    }
    // A compute program's lines alone.
    let mut b = Build::new([1; 3]);
    b.p.stage = Stage::Mesh { threads: [16, 1, 1], vertices: 1, primitives: 1 };
    b.effect(Op::GroupBarrier { meets: true });
    assert!(ending(&mut b.finish()).is_err());
}

#[test]
fn packed_corners_are_three_numbers_through_a_join() {
    let (p, made) = read(Form { packed: true, ..Form::default() });
    assert_eq!(made.triangles[..2], [[3, 4, 5]; 2]);
    let mut corners = vec![];
    crate::clean::each_line(&p, p.main, &mut |s| {
        if let Stmt::Do(v) = s
            && let Def { op: Op::Triangle, args: [_, a, b, c], .. } = *p.def(v)
        {
            corners.extend([a, b, c]);
        }
    });
    assert_eq!(corners.len(), 3);
    assert!(corners.iter().all(|&c| c != Value::NONE));
}

/// Every lane has the count in the register, also the one that asked.
#[test]
fn a_register_that_the_request_leaves_behind_has_the_count() {
    let (p, made) = read(Form { left: Some(Left::Output), ..Form::default() });
    assert_eq!([0, 5].map(|v| made.outputs[0][v]), [[6f32.to_bits(); 4]; 2]);
    assert_eq!(count(&p, |p, s| matches!(*s, Stmt::Let(v) if p.def(v).op == Op::Select)), 0);
}

#[test]
fn an_output_goes_where_its_value_is_made() {
    let (p, made) = read(Form { own_branch: true, ..Form::default() });
    assert_eq!(made.outputs[0][5], [10f32.to_bits(); 4]);
    // The author's one for the vertices, and the one for the triangles.
    assert_eq!(branches(&p), 2);
}
