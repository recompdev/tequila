use crate::build::Build;
use crate::clean::check::check;
use crate::clean::*;

fn parameter(semantic: Semantic, ty: Ty, interpolation: Interpolation, place: Option<(u8, u8)>) -> Parameter {
    Parameter { semantic, index: 0, ty, interpolation, place: place.map(|(row, column)| Place { row, column }) }
}

fn named(name: &str, scalar: Scalar, how: Interpolation, place: (u8, u8)) -> Parameter {
    parameter(Semantic::Named(name.into()), Ty::one(scalar), how, Some(place))
}

const SMOOTH: Interpolation = Interpolation::Smooth { perspective: true, at: At::Center };

fn rule(p: &Clean) -> &'static str {
    check(p).unwrap_err().rule
}

fn pixel(inputs: Vec<Parameter>, outputs: Vec<Parameter>) -> Build {
    let mut b = Build::new([1; 3]);
    b.p.stage = Stage::Pixel { early_depth: false };
    b.p.interface = Interface { inputs, outputs, primitives: vec![] };
    b
}

#[test]
fn what_shares_a_row_is_of_one_kind() {
    let of = |second| rule(&pixel(vec![named("A", Scalar::F32, SMOOTH, (1, 0)), second], vec![]).p);
    assert_eq!(of(named("B", Scalar::F32, SMOOTH, (1, 0))), "two parameters in one place");
    assert_eq!(of(named("B", Scalar::F32, Interpolation::Flat, (1, 1))), "two interpolations in one row");
    assert_eq!(of(named("B", Scalar::F16, SMOOTH, (1, 1))), "half words and words in one row");
    assert_eq!(of(named("A", Scalar::F32, SMOOTH, (2, 0))), "two parameters of one name");
    let good = [named("A", Scalar::F32, SMOOTH, (1, 0)), named("B", Scalar::F32, SMOOTH, (1, 1))];
    assert_eq!(check(&pixel(good.to_vec(), vec![]).p), Ok(()));
}

#[test]
fn a_whole_number_is_not_interpolated() {
    assert_eq!(rule(&pixel(vec![named("ID", Scalar::U32, SMOOTH, (0, 0))], vec![]).p), "a whole number between the vertices");
}

#[test]
fn a_bounded_depth_wants_the_position_inside() {
    let of = |at| {
        let how = Interpolation::Smooth { perspective: false, at };
        let position = parameter(Semantic::Position, Ty::of(Scalar::F32, 4), how, Some((0, 0)));
        let depth = parameter(Semantic::DepthGreaterEqual, Ty::F32, Interpolation::None, None);
        check(&pixel(vec![position], vec![depth]).p)
    };
    assert_eq!(of(At::Center).unwrap_err().rule, "a bounded depth beside a position at the pixel's middle");
    assert_eq!(of(At::Centroid), Ok(()));
}

#[test]
fn an_input_is_read_as_it_is_declared() {
    let of = |input, ty| {
        let front = parameter(Semantic::FrontFace, Ty::BOOL, Interpolation::Flat, Some((2, 0)));
        let mut b = pixel(vec![named("A", Scalar::F32, SMOOTH, (1, 0)), front], vec![]);
        let v = b.input(input, ty);
        b.make(Op::Vector, Ty::of(ty.scalar, 2), &[v, v]);
        check(&b.finish()).err().map(|e| e.rule)
    };
    assert_eq!(of(Input::Parameter { number: 0, part: 0 }, Ty::F32), None);
    assert_eq!(of(Input::Parameter { number: 0, part: 1 }, Ty::F32), Some("an input read as another type"));
    assert_eq!(of(Input::Parameter { number: 0, part: 0 }, Ty::U32), Some("an input read as another type"));
    assert_eq!(of(Input::Parameter { number: 1, part: 0 }, Ty::BOOL), Some("a system value read by its number"));
    assert_eq!(of(Input::Position(0), Ty::F32), Some("an input that is not declared"));
    assert_eq!(of(Input::GroupIndex, Ty::U32), Some("a thread of a stage without groups"));
    let corner = Input::AtVertex { number: 0, vertex: 0, part: 0 };
    assert_eq!(of(corner, Ty::F32), Some("a value at a vertex that the pixel cannot see"));
}

#[test]
fn an_output_has_its_type_and_its_stage() {
    let mut b = pixel(vec![], vec![parameter(Semantic::Target, Ty::F32, Interpolation::None, Some((0, 0)))]);
    let one = b.f32(1.0);
    b.write(Op::Output(0), &[one]);
    let mut p = b.finish();
    assert_eq!(check(&p), Ok(()));
    p.interface.outputs[0].ty = Ty::U32;
    assert_eq!(rule(&p), "an output written as another type");
    p.interface.outputs.clear();
    assert_eq!(rule(&p), "an output that is not declared");
    let mut b = Build::new([1; 3]);
    b.make(Op::IsHelper, Ty::BOOL, &[]);
    assert_eq!(rule(&b.finish()), "an operation of another stage");
}

#[test]
fn a_quad_is_read_where_helper_lanes_run() {
    let mut b = pixel(vec![], vec![]);
    let one = b.f32(1.0);
    b.make(Op::CoarseDx, Ty::F32, &[one]);
    let mut p = b.finish();
    assert_eq!(rule(&p), "a read across the quad where no helper lane runs");
    p.helpers_count = true;
    assert_eq!(rule(&p), "helper lanes counted where none run");
    p.helpers = true;
    assert_eq!(check(&p), Ok(()));
}

/// The counts of a mesh program once, on every way, before all it makes.
#[test]
fn a_mesh_says_its_counts_first() {
    let of = |f: fn(&mut Build, Value)| {
        let mut b = Build::new([1; 3]);
        b.p.stage = Stage::Mesh { threads: [1; 3], vertices: 3, primitives: 1 };
        let n = b.input(Input::GroupIndex, Ty::U32);
        f(&mut b, n);
        check(&b.finish()).err().map(|e| e.rule)
    };
    fn counts(b: &mut Build, n: Value) {
        b.write(Op::MeshCounts, &[n, n]);
    }
    fn triangle(b: &mut Build, n: Value) {
        b.write(Op::Triangle, &[n; 4]);
    }
    let none = Some("a mesh program that does not say its counts in its main body");
    let late = Some("a mesh program that makes something or ends before its counts");
    let twice = Some("a mesh program that says its counts twice");
    let good = of(|b, n| {
        counts(b, n);
        triangle(b, n);
    });
    assert_eq!(good, None);
    assert_eq!(of(|_, _| {}), none);
    let in_an_arm = of(|b, n| {
        let when = b.less(n, n);
        b.choose(when, |b| counts(b, n), |_| {});
    });
    assert_eq!(in_an_arm, none);
    let after_a_way_out = of(|b, n| {
        let when = b.less(n, n);
        b.choose(when, |b| b.line(Stmt::Return), |_| {});
        counts(b, n);
    });
    assert_eq!(after_a_way_out, late);
    let after_a_triangle = of(|b, n| {
        triangle(b, n);
        counts(b, n);
    });
    assert_eq!(after_a_triangle, late);
    let again = of(|b, n| {
        counts(b, n);
        counts(b, n);
    });
    assert_eq!(again, twice);
}

#[test]
fn a_geometry_program_reads_corners_and_gives_vertices() {
    let of = |stage: Stage, input: Input| {
        let mut b = Build::new([1; 3]);
        b.p.stage = stage;
        let flat = Interpolation::Flat;
        b.p.interface = Interface {
            inputs: vec![
                parameter(Semantic::Named("A".into()), Ty::U32, flat, Some((0, 0))),
                parameter(Semantic::PrimitiveId, Ty::U32, Interpolation::None, None),
            ],
            outputs: vec![parameter(Semantic::Named("A".into()), Ty::U32, flat, Some((0, 0)))],
            primitives: vec![],
        };
        let x = b.input(input, Ty::U32);
        b.write(Op::Output(0), &[x]);
        b.write(Op::Emit, &[]);
        b.write(Op::Cut, &[]);
        check(&b.finish()).err().map(|e| e.rule)
    };
    let corner = |vertex| Input::AtVertex { number: 0, vertex, part: 0 };
    let geometry = Stage::Geometry { takes: Corners::LineAdjacency, vertices: 1, gives: Strip::Points };
    assert_eq!(of(geometry, corner(3)), None);
    assert_eq!(of(geometry, Input::PrimitiveId), None);
    assert_eq!(of(geometry, corner(4)), Some("a vertex that the program is not given"));
    assert_eq!(of(geometry, Input::Parameter { number: 0, part: 0 }), Some("a value of a vertex that does not say which"));
    assert_eq!(of(Stage::Vertex, Input::Parameter { number: 0, part: 0 }), Some("an operation of another stage"));
}
