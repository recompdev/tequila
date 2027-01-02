// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! The depth of a light that is held against the picture's, as the title's
//! program makes it.

use crate::corrections::build::{Build, bytes, whole};
use crate::corrections::run::{Memory, run};
use super::super::steady_halos::nearer;
use tequila_ssa_decompiler::{clean::*, improve::improve};

#[derive(Clone, Copy, PartialEq)]
enum Other {
    Nothing,
    /// The two questions are about two depths.
    Two,
    /// The distance is that of another place.
    Place,
    /// A question is left out.
    Once,
}

/// Holds the depth of a place against two words, and stores 1 for each that is
/// not nearer. The words: the place, then of the view for each axis and for none
/// what it gives to the depth and to the distance, then the two depths.
fn program(other: Other) -> Clean {
    let mut b = Build::new([1; 3]);
    let to = whole(b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 1 }));
    let word = |b: &mut Build, n: u8| b.input(Input::RootConstant { slot: 0, word: n }, Ty::F32);
    let place = [0, 1, 2].map(|n| word(&mut b, n));
    let sum = |b: &mut Build, row: u8, place: [Value; 3]| {
        let [x, y, z, k] = [0, 1, 2, 3].map(|n| word(b, 3 + 2 * n + row));
        let s = b.make(Op::FloatMulZero, Ty::F32, &[x, place[0]]);
        let s = b.make(Op::Fused, Ty::F32, &[y, place[1], s]);
        let s = b.make(Op::Fused, Ty::F32, &[z, place[2], s]);
        b.make(Op::FloatAdd, Ty::F32, &[k, s])
    };
    let [x, y, z] = place;
    let distance = sum(&mut b, 1, if other == Other::Place { [y, x, z] } else { place });
    let depth = sum(&mut b, 0, place);
    let over = b.make(Op::Reciprocal, Ty::F32, &[distance]);
    let depth = b.make(Op::FloatMulZero, Ty::F32, &[over, depth]);
    let second = b.make(Op::FloatMulZero, Ty::F32, &[over, y]);
    let [none, one, zero] = [0.0, 1.0, 0.0].map(|x| b.f32(x));
    for n in 0..if other == Other::Once { 1 } else { 2 } {
        let picture = b.input(Input::RootConstant { slot: 0, word: 11 + n }, Ty::F32);
        let held = b.join(zero);
        let some = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[none, picture]);
        b.choose(some, |b| b.line(Stmt::Set(held, picture)), |_| {});
        let picture = b.read(held);
        let asked = if other == Other::Two && n == 1 { second } else { depth };
        let hidden = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[asked, picture]);
        let seen = b.make(Op::Select, Ty::F32, &[hidden, none, one]);
        b.store(to, bytes(None, 4 * u32::from(n)), seen);
    }
    let mut p = b.finish();
    improve(&mut p).unwrap();
    p
}

/// A view along a slanted line, with the depth 1 at the distance `near` and 0 at
/// `far`: the nearer, the more.
struct View {
    a: f64,
    b: f64,
    axis: [f64; 3],
    from: f64,
}

impl View {
    fn new(near: f64, far: f64) -> Self {
        let axis = [0.48, 0.6, 0.64];
        View { a: -near / (far - near), b: near * far / (far - near), axis, from: 12.5 }
    }

    fn depth(&self, distance: f64) -> f64 {
        self.a + self.b / distance
    }

    /// Whether a light at `light` metres is seen past things at the two others.
    fn seen(&self, p: &Clean, light: f64, others: [f64; 2]) -> [bool; 2] {
        let place = self.axis.map(|x| x * (light - self.from));
        let rows = self.axis.map(|x| [self.a * x, x]);
        let words = place.into_iter().chain(rows.into_iter().flatten());
        let words = words.chain([self.a * self.from + self.b, self.from]).chain(others.map(|w| self.depth(w)));
        let root = vec![words.map(|x| (x as f32).to_bits()).collect()];
        let mut memory = Memory { buffers: vec![vec![0; 2]], root, ..Memory::default() };
        run(p, [1; 3], &mut memory).unwrap();
        [0, 1].map(|n| memory.buffers[0][n] == 1f32.to_bits())
    }
}

#[test]
fn a_light_is_asked_for_a_hundredth_nearer_and_no_more_than_0_75_m() {
    let title = program(Other::Nothing);
    let mut p = title.clone();
    assert!(nearer(&mut p));
    check::check(&p).unwrap();
    for view in [View::new(0.1, 5000.0), View::new(0.05, 20_000.0), View::new(0.25, 800.0)] {
        for light in [1.0, 4.0, 20.0, 74.0, 76.0, 150.0, 400.0] {
            let by = f64::min(0.01 * light, 0.75);
            // As far in front as half of it, and twice.
            let others = [light - 0.5 * by, light - 2.0 * by];
            assert_eq!(view.seen(&title, light, others), [false; 2], "{light}");
            assert_eq!(view.seen(&p, light, others), [true, false], "{light}");
            // What is behind the light never hid it.
            for q in [&title, &p] {
                assert_eq!(view.seen(q, light, [light + by, 2.0 * light]), [true; 2], "{light}");
            }
        }
    }
}

#[test]
fn another_form_is_left_alone() {
    for other in [Other::Two, Other::Place, Other::Once] {
        let title = program(other);
        let mut p = title.clone();
        assert!(!nearer(&mut p));
        assert_eq!(p, title);
    }
    let mut p = program(Other::Nothing);
    assert!(nearer(&mut p) && !nearer(&mut p), "it is changed once");
}
