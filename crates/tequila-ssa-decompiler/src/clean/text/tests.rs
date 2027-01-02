use super::{parse, print};
use crate::build::{self, Build, bytes, whole};
use crate::clean::*;
use crate::run::{Memory, run};
use crate::{groups, halves, swizzles};

/// The text says the same program: it is read, keeps the rules, and is written
/// the same again.
fn round(p: &Clean) -> Clean {
    let text = print(p);
    let again = parse(&text).unwrap_or_else(|why| panic!("{why}\n{text}"));
    assert_eq!(print(&again), text);
    again
}

#[test]
fn a_program_read_back_does_the_same() {
    for p in [build::sums(), build::walk(true, Bound::Heap), groups::program(1024), halves::program(true), swizzles::program(64, 64, true)] {
        check::check(&round(&p)).unwrap();
    }
    let p = groups::program(1024);
    let mut n = 0u32;
    let input = groups::input(1024, || {
        n = n.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F);
        n ^ n >> 16
    });
    let buffers = vec![input, vec![0; groups::OUT * groups::LANES as usize]];
    let mut a = Memory { buffers, ..Memory::default() };
    let mut b = a.clone();
    run(&p, [1; 3], &mut a).unwrap();
    run(&round(&p), [1; 3], &mut b).unwrap();
    assert_eq!(a, b);
}

/// Every operation, every number a constant can be, and every field, whether or
/// not they make sense together.
#[test]
fn nothing_is_lost() {
    let mut b = Build::new([4, 2, 1]);
    b.p.wave = 32;
    b.p.helpers = true;
    b.p.helpers_count = true;
    b.p.stage = Stage::Mesh { threads: [4, 2, 1], vertices: 64, primitives: 126 };
    let parameter = |semantic, interpolation, place| Parameter { semantic, index: 3, ty: Ty::of(Scalar::F32, 3), interpolation, place };
    let smooth = Interpolation::Smooth { perspective: true, at: At::Centroid };
    let place = Some(Place { row: 2, column: 1 });
    b.p.interface = Interface {
        inputs: vec![parameter(Semantic::Named("_TEXCOORD".into()), smooth, place), parameter(Semantic::Position, Interpolation::Flat, None)],
        outputs: vec![parameter(Semantic::DepthLessEqual, Interpolation::None, None)],
        primitives: vec![parameter(Semantic::CullPrimitive, Interpolation::None, place)],
    };
    b.p.routed = 3;
    b.p.float.keep_denormals_16 = Some(true);
    b.p.root.push(RootSlot { slot: 1, kind: RootKind::Constants { words: 4 }, user_data: 2, words: 4, register: 7 });
    let sampler = Sampler {
        min: Filter::Point,
        mag: Filter::Linear,
        mip: Filter::Anisotropic,
        anisotropy: 4,
        wrap: [Wrap::Wrap, Wrap::MirrorOnce, Wrap::Border],
        least_lod: 1,
        most_lod: 4095,
        lod_bias: -7,
        fold: Fold::Maximum,
        test: Test::GreaterEqual,
        border: Border::OpaqueWhite,
        rounds: false,
    };
    let table = Bound::Table { slot: 1, dword: 8, count: Some(3) };
    let image = b.resource(Class::Read, Shape::Texture2D { array: true, samples: false }, table);
    b.p.resources[0].element = Element::Normal;
    b.p.resources[0].channels = 4;
    let field = Field { at: 16, scalar: Scalar::F32, shape: FieldShape::Vector(3), array: Some((4, 16)) };
    let matrix = FieldShape::Matrix { rows: 3, columns: 4, row_major: true };
    b.p.resources[0].layout = vec![field, Field { shape: matrix, array: None, ..field }];
    b.p.resources[0].register = Some(5);
    let fixed = b.resource(Class::Sampler, Shape::Sampler { compares: true }, Bound::Fixed(sampler));

    let word = b.input(Input::GroupIndex, Ty::U32);
    let picked = b.input(Input::RootConstant { slot: 3, word: 9 }, Ty::U32);
    b.p.values[picked.0 as usize].uniform = true;
    let nobody = b.p.add(Def { op: Op::Undefined, ty: Ty::of(Scalar::F16, 3), ..*b.p.def(word) });
    let named = [Input::VertexId, Input::Parameter { number: 1, part: 2 }, Input::AtVertex { number: 1, vertex: 2, part: 3 }];
    for input in named {
        let v = b.input(input, Ty::U32);
        b.make(Op::Not, Ty::U32, &[v]);
    }
    let j = b.join(word);
    let constants = [
        (Scalar::Bool, 0),
        (Scalar::Bool, 1),
        (Scalar::U32, u32::MAX),
        (Scalar::I32, 0x8000_0000),
        (Scalar::F32, 0x8000_0000),
        (Scalar::F32, 1),
        (Scalar::F32, 0x7F7F_FFFF),
        (Scalar::F32, 0x7F80_0000),
        (Scalar::F32, 0xFFC0_0123),
        (Scalar::F32, 0.1f32.to_bits()),
        (Scalar::U16, 0xFFFF),
        (Scalar::I16, 0x8000),
        (Scalar::F16, 0x3C00),
    ]
    .map(|(s, bits)| b.constant(s, bits));
    let numbered = [
        Op::Part(2),
        Op::Compare(Compare::FloatLtGt),
        Op::IsClass(0x204),
        Op::ScaleExact(3),
        Op::ByteToFloat(1),
        Op::Half(1),
        Op::Ballot(1),
        Op::LaneSwizzle { and: 31, or: 0, xor: 1 },
        Op::QuadSwizzle(0xB1),
        Op::Reduce(Scan::SignedMin),
        Op::ScanBelow(Scan::FloatAdd),
        Op::Join(j),
        Op::Proceed(Query(0)),
        Op::Commit(Query(1)),
        Op::Abort(Query(2)),
        Op::Hit { query: Query(1), which: Which::Committed, hit: Hit::Any },
        Op::Hit { query: Query(1), which: Which::Candidate, hit: Hit::WorldToObject { row: 1, column: 3 } },
        Op::Output(3),
        Op::VertexOutput(1),
        Op::PrimitiveOutput(2),
    ];
    let ops: Vec<Op> = Op::plain().chain(numbered).collect();
    for (n, op) in ops.into_iter().enumerate() {
        let operands = op.arity().unwrap_or(4);
        let args: Vec<Value> = (0..operands).map(|k| constants[(n + k) % constants.len()]).collect();
        let v = b.make(op, Ty::of(Scalar::F32, 1 + n as u8 % 4), &args);
        let d = &mut b.p.values[v.0 as usize];
        (d.uniform, d.precise, d.place) = (n % 2 == 0, n % 3 == 0, if n % 5 == 0 { u32::MAX } else { n as u32 });
    }
    let v = b.make(Op::Not, Ty::U32, &[nobody]);
    b.p.turned.insert(v);
    let binding = Binding { resource: image, index: Some(picked), per_lane: true };
    let texel = Address::Texel([Some(v), None, Some(word), None]);
    let how = |level| Sampling {
        sampler: whole(fixed),
        level,
        against: Some(v),
        offset: [None, Some(constants[2]), None],
        least: Some(word),
    };
    let slopes = Level::Slopes([Some(v), Some(word), None, None, None, Some(v)]);
    let accesses = [
        (texel, What::Load { mask: 5, level: Some(word) }),
        (Address::Element { index: v, byte: Offset { value: Some(word), fixed: 12 } }, What::Store { mask: 1, data: v }),
        (bytes(v, 0), What::Atomic { op: Atomic::CompareSwap, data: v, against: Some(word) }),
        (texel, What::Sample { mask: 15, how: how(Level::Implicit) }),
        (texel, What::Sample { mask: 1, how: how(Level::Bias(v)) }),
        (texel, What::Gather { channel: 3, how: how(Level::Exact(word)) }),
        (texel, What::Gather { channel: 0, how: how(Level::Zero) }),
        (texel, What::Lod { how: how(slopes) }),
        (Address::Whole, What::Size { level: None, mask: 3 }),
        (Address::Whole, What::Trace(Trace { query: Query(0), flags: 1, more: Some(word), mask: word, ray: [v; 8], limit: None })),
    ];
    for (n, (at, what)) in accesses.into_iter().enumerate() {
        let on = (n != 2).then_some(binding);
        b.p.accesses.push(Access { on, at, what, field: Some(n as u32), coherent: n % 2 == 0 });
        let id = AccessId(b.p.accesses.len() as u32 - 1);
        b.make(Op::Access(id), Ty::U32, &[]);
    }
    b.turns(|b, name| {
        b.choose(constants[1], |b| b.line(Stmt::Break(name)), |b| b.line(Stmt::Continue(name)));
        b.choose(constants[0], |b| b.line(Stmt::Kill), |_| {});
        b.effect(Op::GroupBarrier { meets: true });
        b.line(Stmt::Return);
    });
    let p = b.finish();
    let again = round(&p);
    // By number too: what has a number in the text is the same definition.
    assert_eq!(again.accesses.len(), p.accesses.len());
    let head = |p: &Clean| Clean { values: vec![], accesses: vec![], bodies: vec![], main: Body(0), turned: Default::default(), ..p.clone() };
    assert_eq!(head(&again), head(&p));
    let [a, b] = [&p, &again].map(lines);
    assert_eq!(a, b);
    assert_eq!(again.turned.len(), 1);
}

/// The lines of a program without the numbers of its values.
fn lines(p: &Clean) -> Vec<(Op, Ty, bool, bool, u32, usize)> {
    let mut lines = Vec::new();
    each_line(p, p.main, &mut |s| {
        if let Stmt::Let(v) | Stmt::Do(v) = s {
            let d = p.def(v);
            let op = if let Op::Access(_) = d.op { Op::Undefined } else { d.op };
            let count = d.args.iter().filter(|&&a| a != Value::NONE).count();
            lines.push((op, d.ty, d.uniform, d.precise, d.place, count));
        }
    });
    lines
}

#[test]
fn what_is_no_program_is_refused_with_its_line() {
    let head = "program { stage: Compute { threads: [1, 1, 1] }, wave: 64 } // a comment\n";
    let refused = |rest: &str| parse(&format!("{head}{rest}")).unwrap_err().to_string();
    assert!(parse(&format!("{head}{{ }}")).is_ok());
    for (text, why) in [
        ("{\n  %0 = IntAdd 1u : u32\n", "line 4: the text ends inside a body"),
        ("{\n  %0 = Nothing 1u : u32\n}", "line 3: no Op \"Nothing\""),
        ("{\n  %0 = Not %7 : u32\n}", "line 4: %7 is read and never made"),
        ("{\n  %0 = Not 1u : u33\n}", "line 3: no type \"u33\""),
        ("{\n  %0 = Not 1x : u32\n}", "line 3: \"1x\" is no value"),
        ("{\n  %0 = Not 1u : u32\n  %0 = Not 1u : u32\n}", "line 4: %0 is made twice"),
        ("r1 = { }", "line 2: the field \"class\" is missing"),
        ("{ } {", "line 2: something behind the end of the program"),
        ("{ jump }", "line 2: \"jump\" where \"j\" with a number is expected"),
    ] {
        assert_eq!(refused(text), why);
    }
}

#[test]
fn a_geometry_stage_is_kept() {
    for (takes, gives) in [(Corners::Point, Strip::Points), (Corners::TriangleAdjacency, Strip::Lines), (Corners::Line, Strip::Triangles)] {
        let mut b = Build::new([1; 3]);
        b.p.stage = Stage::Geometry { takes, vertices: 12, gives };
        let p = b.finish();
        assert_eq!(round(&p).stage, p.stage);
    }
}
