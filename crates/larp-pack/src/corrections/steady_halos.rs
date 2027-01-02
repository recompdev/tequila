// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! The halo of a lamp that does not blink where the lamp's own parts stand in
//! front of its light: an option of the player's, and another picture.
//!
//! The program asks at 24 places around the light whether the picture's depth is
//! nearer than the light, and the halo has the fourth power of the part that is
//! not. The light of a street lamp is inside its glass or behind its rim. From afar
//! those are a texel or less, and which of the 24 places finds them is another one
//! in each picture, with the texels moved for the antialiasing. By the fourth power
//! three hidden places of the 24 take 40 % of the halo.
//!
//! Here the light is asked for a little nearer than it is: a hundredth of its
//! distance, 0.75 m at the most. What stands in front by no more than that hides
//! no light any more, so the lamp's own parts are out of the question, and a wall
//! further in front hides it as before. The price is why it is an option: a halo
//! also shows through a thing that close in front of its lamp.
//!
//! The depth of a place `w` in front of the camera is `A + B / w`, with `A` the part
//! that the view's matrix gives to every distance alike. Nearer by `s` it is
//! `A + (depth - A) · w / (w - s)`. `A` comes from the matrix the program multiplies
//! with: its row for the depth is `A` times its row for the distance, but for the
//! part that hangs on no place, and the row for the distance has the length 1.
//!
//! The title's program in the interpreter, a lamp with a shade 0.3 m in front of
//! its light, 16 pictures with the texels moved: from 60 m on the halo goes up and
//! down between a twentieth and all of its light; here it stands. Behind a wall 3 m in
//! front of half of it, it is as weak as before.
//!
//! No other program asks this of a light; the row is for one.

use tequila_ssa_decompiler::clean::{Clean, Compare, Input, Op, Scalar, Stmt, Ty, Value};
use tequila_ssa_decompiler::edit;

/// How much nearer: a part of the distance, and the most of it in metres.
const PART: f32 = 0.01;
const MOST: f32 = 0.75;

/// The light's depth, and what it was made of.
struct Form {
    depth: Value,
    /// One over the distance.
    over: Value,
    /// For each axis what the matrix has for the depth and for the distance.
    rows: [[Value; 2]; 3],
}

fn product(p: &Clean, v: Value) -> Option<[Value; 2]> {
    let d = p.def(v);
    matches!(d.op, Op::FloatMul | Op::FloatMulZero).then_some([d.args[0], d.args[1]])
}

/// The two of `a` and `b` that are multiplied with the same third.
fn beside_the_same(a: [Value; 2], b: [Value; 2]) -> Option<[Value; 2]> {
    let pairs = [(0, 0), (0, 1), (1, 0), (1, 1)];
    pairs.into_iter().find_map(|(m, n)| (a[m] == b[n]).then_some([a[1 - m], b[1 - n]]))
}

/// What one place is multiplied with in the two sums `x a + y b + z c + d`.
fn rows(p: &Clean, depth: Value, distance: Value) -> Option<[[Value; 2]; 3]> {
    let inner = |v: Value| {
        let d = p.def(v);
        let sum = || d.args[..2].iter().copied().find(|&v| p.def(v).op == Op::Fused);
        (d.op == Op::FloatAdd).then(sum).flatten()
    };
    let mut both = [inner(depth)?, inner(distance)?];
    let mut all = [[Value::NONE; 2]; 3];
    for own in &mut all[..2] {
        let [a, b] = both.map(|v| p.def(v));
        if [a.op, b.op] != [Op::Fused; 2] {
            return None;
        }
        *own = beside_the_same([a.args[0], a.args[1]], [b.args[0], b.args[1]])?;
        both = [a.args[2], b.args[2]];
    }
    all[2] = beside_the_same(product(p, both[0])?, product(p, both[1])?)?;
    let of_the_view = |v: &Value| matches!(p.def(*v).op, Op::Access(_) | Op::Input(Input::RootConstant { .. }));
    all.as_flattened().iter().all(of_the_view).then_some(all)
}

fn form(p: &Clean) -> Option<Form> {
    // What is held against the picture's depth.
    let asked = p.bodies.iter().flatten().filter_map(|s| {
        let Stmt::Let(v) = *s else { return None };
        (p.def(v).op == Op::Compare(Compare::FloatLt)).then(|| p.def(v).args[0])
    });
    let mut found = asked.filter_map(|depth| {
        let [a, b] = product(p, depth)?;
        let (over, sum) = [(a, b), (b, a)].into_iter().find(|(over, _)| p.def(*over).op == Op::Reciprocal)?;
        Some(Form { depth, over, rows: rows(p, sum, p.def(over).args[0])? })
    });
    let [first, second] = [found.next()?, found.next()?];
    (first.depth == second.depth && found.next().is_none()).then_some(first)
}

pub(super) fn nearer(p: &mut Clean) -> bool {
    let Some(Form { depth, over, rows }) = form(p) else { return false };
    edit::each_line(p, |e, line| {
        if *line != Stmt::Let(depth) {
            return false;
        }
        let [one, part, most] = [1.0, PART, MOST].map(|x: f32| e.constant(Scalar::F32, x.to_bits()));
        let title = *e.p.def(depth);
        let title = e.make(title.op, Ty::F32, &title.args[..2], depth);
        let mut far = e.make(Op::FloatMul, Ty::F32, &rows[0], depth);
        for row in &rows[1..] {
            far = e.make(Op::Fused, Ty::F32, &[row[0], row[1], far], depth);
        }
        let by = e.make(Op::FloatMul, Ty::F32, &[most, over], depth);
        let by = e.make(Op::FloatMin, Ty::F32, &[part, by], depth);
        let minus = e.make(Op::FloatNeg, Ty::F32, &[by], depth);
        let left = e.make(Op::FloatAdd, Ty::F32, &[one, minus], depth);
        let more = e.make(Op::Reciprocal, Ty::F32, &[left], depth);
        let minus = e.make(Op::FloatNeg, Ty::F32, &[far], depth);
        let own = e.make(Op::FloatAdd, Ty::F32, &[title, minus], depth);
        e.p.values[depth.0 as usize] = e.def(Op::Fused, Ty::F32, &[own, more, far], depth);
        true
    })
}
