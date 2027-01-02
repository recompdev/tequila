use super::{Effects, drawn_by, leave_out};
use crate::build::{Build, bytes, whole};
use crate::clean::*;
use crate::constants::word;
use crate::run::{Memory, run};

const fn only(bits: u8) -> [bool; 4] {
    [bits & 1 != 0, bits & 2 != 0, bits & 4 != 0, bits & 8 != 0]
}

fn effects([vignette, gradient, depth_of_field, heat_haze]: [bool; 4]) -> Effects {
    Effects { vignette, gradient, depth_of_field, heat_haze }
}

/// A program with constants at r0 and an output at r1.
struct Scene {
    b: Build,
    constants: Binding,
    out: Binding,
}

impl Scene {
    fn new() -> Self {
        let mut b = Build::new([1; 3]);
        let mut on = |class| whole(b.resource(class, Shape::Bytes, Bound::Root { slot: class as u8 }));
        let (constants, out) = (on(Class::Constants), on(Class::Write));
        Scene { b, constants, out }
    }

    fn word(&mut self, n: u32, ty: Ty) -> Value {
        self.b.load(self.constants, bytes(None, 4 * n), ty)
    }

    fn float(&mut self, op: Op, args: &[Value]) -> Value {
        self.b.make(op, Ty::F32, args)
    }

    fn store(&mut self, n: u32, v: Value) {
        self.b.store(self.out, bytes(None, 4 * n), v);
    }
}

fn runs(p: &Clean, constants: &[f32]) -> Vec<f32> {
    check::check(p).unwrap();
    let words = constants.iter().map(|x| x.to_bits()).collect();
    let mut memory = Memory { buffers: vec![words, vec![0; 8]], ..Default::default() };
    run(p, [1; 3], &mut memory).unwrap();
    memory.buffers[1].iter().map(|&w| f32::from_bits(w)).collect()
}

#[test]
fn the_bits_of_a_choice_stay() {
    for bits in 0..16 {
        assert_eq!(Effects::from_bits(bits), effects(only(bits)));
        assert_eq!(Effects::from_bits(bits).bits(), bits);
    }
    assert_eq!(Effects::ALL.without(effects(only(5))).bits(), 10);
}

#[test]
fn a_program_is_known_by_its_name() {
    let of = |name: &str| drawn_by(&[b"DXBC\x01\0", name.as_bytes(), b"\0\xff"].concat()).bits();
    assert_eq!(of("PS_CompositeNMBDM_97148495_Wrapped"), 3);
    assert_eq!(of("PS_LateComposite_f0b98a13_Wrapped"), 1);
    assert_eq!(of("PS_EarlyComposite_HeatHaze_Double_467d9c8c_Wrapped"), 10);
    assert_eq!(of("CS_IndirectApplyDiffusionInScattering_HeatHaze_c909c675_Wrapped"), 8);
    assert_eq!(of("PS_Composite_1c84c9be_Wrapped"), 4);
    assert_eq!(of("CS_DOF2TileClassificationDownsample8x8_3a39267b_Wrapped"), 4);
    assert_eq!(of("PS_AIFCompositeWithVignetting_0b7c474a_Wrapped"), 0);
    assert_eq!(of("PS_EarlyComposite_e71afa14_Wrapped"), 0);
}

/// `colour = lerp(colour, vignette, curve * weight)` where the weight is not 0;
/// `like`: the weight's word.
fn vignette(like: u32, turned: bool) -> Clean {
    let mut s = Scene::new();
    let (weight, zero) = (s.word(like, Ty::U32), s.b.u32(0));
    let colours = s.word(136, Ty::of(Scalar::F32, 3));
    let picture = s.word(0, Ty::F32);
    let j = s.b.join(picture);
    let ask = if turned { Compare::IntEq } else { Compare::IntNe };
    let when = s.b.make(Op::Compare(ask), Ty::BOOL, &[weight, zero]);
    let lines = |b: &mut Build| {
        let bits = b.make(Op::Bits, Ty::F32, &[weight]);
        let amount = b.make(Op::FloatMulZero, Ty::F32, &[bits, picture]);
        for n in 0..3 {
            let part = b.make(Op::Part(n), Ty::F32, &[colours]);
            let away = b.make(Op::FloatNeg, Ty::F32, &[picture]);
            let way = b.make(Op::FloatAdd, Ty::F32, &[part, away]);
            let v = b.make(Op::Fused, Ty::F32, &[way, amount, picture]);
            b.line(Stmt::Set(j, v));
        }
    };
    if turned { s.b.choose(when, |_| {}, lines) } else { s.b.choose(when, lines, |_| {}) }
    let v = s.b.read(j);
    s.store(0, v);
    s.b.finish()
}

#[test]
fn a_vignette_is_gone_and_the_rest_stays() {
    let mut constants = vec![0.0; 140];
    (constants[0], constants[136], constants[137], constants[138], constants[139]) = (0.5, 1.0, 2.0, 3.0, 1.0);
    for turned in [false, true] {
        let title = vignette(139, turned);
        assert_eq!(runs(&title, &constants)[0], 1.75);
        let mut p = title.clone();
        assert_eq!(leave_out(&mut p, Effects::ALL), effects(only(1)));
        assert_eq!(runs(&p, &constants)[0], 0.5);
        assert!(p.bodies.iter().flatten().all(|s| !matches!(s, Stmt::If { .. })));
        let mut p = title.clone();
        assert_eq!(leave_out(&mut p, effects(only(0b1110))), Effects::default());
        assert_eq!(p, title);
    }
    // The same lines behind another word are another thing.
    let mut p = vignette(135, false);
    assert_eq!(leave_out(&mut p, Effects::ALL), Effects::default());
}

#[test]
fn a_radius_out_of_focus_is_0() {
    let of = |low: f32, high: f32, middle: bool| {
        let mut s = Scene::new();
        let x = s.word(0, Ty::F32);
        let (a, b) = (s.b.f32(low), s.b.f32(high));
        let v = if middle {
            s.float(Op::FloatMedian, &[x, a, b])
        } else {
            let v = s.float(Op::FloatMax, &[a, x]);
            s.float(Op::FloatMin, &[v, b])
        };
        let one = s.b.f32(1.0);
        let v = s.float(Op::FloatAdd, &[v, one]);
        s.store(0, v);
        s.b.finish()
    };
    for middle in [false, true] {
        for low in [-23.0, 0.0] {
            let mut p = of(low, 23.0, middle);
            assert_eq!(runs(&p, &[40.0]), [24.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
            assert_eq!(leave_out(&mut p, Effects::ALL), effects(only(4)));
            assert_eq!(runs(&p, &[40.0])[0], 1.0);
        }
        for (low, high) in [(-23.0, 24.0), (1.0, 23.0)] {
            assert_eq!(leave_out(&mut of(low, high, middle), Effects::ALL), Effects::default());
        }
    }
}

/// Six pushes inside an `if`; `layers` of them have a strength of the buffer.
fn haze(layers: u32) -> Clean {
    let mut s = Scene::new();
    let (picture, zero) = (s.word(0, Ty::U32), s.b.u32(0));
    let place = s.word(1, Ty::F32);
    let j = s.b.join(place);
    let when = s.b.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[picture, zero]);
    let strengths: Vec<Value> = (0..6).map(|n| if n < 2 * layers { s.word(2 + n, Ty::F32) } else { s.float(Op::FloatNeg, &[place]) }).collect();
    s.b.choose(when, |b| {
        let pushes: Vec<Value> = strengths.iter().map(|&x| b.make(Op::FloatMulZero, Ty::F32, &[x, x])).collect();
        let sizes: Vec<Value> = pushes.iter().map(|&x| b.make(Op::FloatAbs, Ty::F32, &[x])).collect();
        let largest = sizes.iter().copied().reduce(|a, x| b.make(Op::FloatMax, Ty::F32, &[a, x])).unwrap();
        let least = b.f32(1e-5);
        let some = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[least, largest]);
        let push = |b: &mut Build| {
            let v = b.make(Op::FloatAdd, Ty::F32, &[place, largest]);
            b.line(Stmt::Set(j, v));
        };
        b.choose(some, push, |_| {});
    }, |_| {});
    let v = s.b.read(j);
    s.store(0, v);
    s.b.finish()
}

#[test]
fn a_place_is_no_longer_pushed_by_heat() {
    let constants = [1.0, 0.25, 1.0, 1.0, 1.0, 1.0, 1.0, 2.0];
    let mut p = haze(3);
    assert_eq!(runs(&p, &constants)[0], 4.25);
    assert_eq!(leave_out(&mut p, Effects::ALL), effects(only(8)));
    assert_eq!(runs(&p, &constants)[0], 0.25);
    assert_eq!(leave_out(&mut haze(2), Effects::ALL), Effects::default());
}

/// Red, green and blue of a picture times a blend down and a blend across, in
/// the form of the program that measures the picture. Red is as sampled, the
/// others are made of it; green meets the blend across first. With `also` a
/// blend is stored too.
fn gradient(also: bool) -> Clean {
    let mut s = Scene::new();
    let texture = s.b.resource(Class::Read, Shape::Texture2D { array: false, samples: false }, Bound::Heap);
    let sampler = s.b.resource(Class::Sampler, Shape::Sampler { compares: false }, Bound::Heap);
    s.b.p.resources[texture.0 as usize].element = Element::Float;
    s.b.p.resources[texture.0 as usize].channels = 3;
    let (zero, index) = (s.b.f32(0.0), s.b.u32(0));
    let on = |resource| Binding { resource, index: Some(index), per_lane: false };
    let how = Sampling { sampler: on(sampler), level: Level::Zero, against: None, offset: [None; 3], least: None };
    let place = s.word(0, Ty::F32);
    let at = Address::Texel([Some(place), Some(zero), None, None]);
    let picture = s.b.access(Some(on(texture)), at, What::Sample { mask: 7, how }, Ty::of(Scalar::F32, 3));
    s.b.line(Stmt::Let(picture));
    for n in 0..3 {
        let part = s.float(Op::Part(n as u8), &[picture]);
        let part = if n == 0 { part } else { s.float(Op::Fused, &[part, place, place]) };
        let blend = |s: &mut Scene, first: u32| {
            let [a, b, c] = [0, 1, 2].map(|k| s.word(20 + first + [0, 4, 8][k] + n, Ty::F32));
            // The place times a number of the block is no picture times a blend.
            let way = s.float(Op::FloatMulZero, &[place, b]);
            let v = s.float(Op::Fused, &[way, c, a]);
            let v = s.float(Op::Saturate, &[v]);
            // Neither is this one, though all three colours are in it.
            let v = s.float(Op::FloatMul, &[v, place]);
            s.float(Op::FloatAdd, &[v, a])
        };
        let (down, across) = (blend(&mut s, 0), blend(&mut s, 17));
        let (first, then) = if n == 1 { (across, down) } else { (down, across) };
        let v = s.float(Op::FloatMulZero, &[part, first]);
        let v = s.float(Op::FloatMulZero, &[then, v]);
        s.store(n, v);
        if also && n == 2 {
            s.store(3, down);
        }
    }
    s.b.finish()
}

#[test]
fn both_products_of_a_gradient_become_the_picture() {
    let mut p = gradient(false);
    assert_eq!(leave_out(&mut p, Effects::ALL), effects(only(2)));
    check::check(&p).unwrap();
    let mut stored = Vec::new();
    each_line(&p, p.main, &mut |s| match s {
        Stmt::Do(v) => p.each_arg(v, |a| stored.push(p.def(a).op)),
        Stmt::Let(v) => assert!(word(&p, v).is_none_or(|w| w.1 == 0), "the blends are gone"),
        _ => {}
    });
    assert_eq!(stored, [Op::Part(0), Op::Fused, Op::Fused]);
    // A blend that goes somewhere else too is not the effect we know.
    let title = gradient(true);
    let mut p = title.clone();
    assert_eq!(leave_out(&mut p, Effects::ALL), Effects::default());
    assert_eq!(p, title);
}
