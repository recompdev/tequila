//! The rectangle list of the console. Three corners of a rectangle that lies
//! straight on the screen go in, and the hardware draws all of it. A PC draws
//! the three as a triangle; the geometry program made here stands behind the
//! vertex program and gives the whole rectangle, as a strip of four.
//!
//! The corners come in any order: full-screen passes of the title give top
//! left, bottom left, bottom right, its tiled lighting top left, bottom left,
//! top right. The one in the middle shares its x with one of the others and its
//! y with the other one. The strip starts there and goes on in the order of the
//! input, so it is seen from the same side; the fourth vertex is `next + last -
//! middle` in every value, so both halves lie in one plane.
//!
//! Whole numbers and flat values are those of the first vertex, everywhere.
//! Three vertices without such a corner, or of different `w`, stay the triangle
//! they are.

use super::forms::{Lines, without_lines};
use crate::clean::{
    Clean, Compare, Corners, Input, Interface, Interpolation, Op, Parameter, Scalar, Semantic, Stage, Stmt, Strip, Ty, Value,
};
use std::array::from_fn;

/// The program between two stages of these interfaces. An error is a refusal by
/// name.
pub(super) fn rectangles(vertex: &Interface, pixel: Option<&Interface>) -> Result<Clean, &'static str> {
    let given = &vertex.outputs;
    let read = pixel.map_or(&[][..], |i| &i.inputs);
    if given.iter().any(|a| a.place.is_none()) {
        return Err("a vertex output has no place");
    }
    let whole = |a: &Parameter| a.semantic == Semantic::Position && a.ty == Ty::of(Scalar::F32, 4);
    let position = given.iter().position(whole).ok_or("no whole position")?;
    let (mut inputs, mut outputs) = (given.clone(), given.clone());
    let number = read.iter().find(|a| a.semantic == Semantic::PrimitiveId && a.place.is_some());
    if let Some(number) = number {
        if given.iter().any(|a| in_the_way(a, number)) {
            return Err("its number shares its place with a vertex output");
        }
        outputs.push(Parameter { interpolation: Interpolation::Flat, ..number.clone() });
        inputs.push(Parameter { interpolation: Interpolation::None, place: None, ..number.clone() });
    }
    let stage = Stage::Geometry { takes: Corners::Triangle, vertices: 4, gives: Strip::Triangles };
    let mut p = without_lines(stage, Interface { inputs, outputs, primitives: vec![] });
    p.bodies[0] = body(&mut p, given, position, |a| {
        !a.ty.scalar.is_float()
            || a.interpolation == Interpolation::Flat
            || read.iter().any(|b| b.interpolation == Interpolation::Flat && same(a, b))
    });
    Ok(p)
}

/// A flat value may not stand in one row with another kind, nor on another.
fn in_the_way(a: &Parameter, number: &Parameter) -> bool {
    let (Some(at), Some(own)) = (a.place, number.place) else { return false };
    let on = at.column < own.column + number.ty.width && own.column < at.column + a.ty.width;
    at.row == own.row && (on || a.interpolation != Interpolation::Flat)
}

fn same(a: &Parameter, b: &Parameter) -> bool {
    a.index == b.index
        && match (&a.semantic, &b.semantic) {
            (Semantic::Named(a), Semantic::Named(b)) => a.eq_ignore_ascii_case(b),
            (a, b) => a == b,
        }
}

fn body(p: &mut Clean, given: &[Parameter], position: usize, flat: impl Fn(&Parameter) -> bool) -> Vec<Stmt> {
    let number = p.interface.outputs.get(given.len()).map(|a| a.ty);
    let mut l = Lines { p, lines: vec![] };
    let at = |l: &mut Lines, n: usize, part: u8| -> [Value; 3] {
        let one = Ty::one(given[n].ty.scalar);
        from_fn(|vertex| l.add(Op::Input(Input::AtVertex { number: n as u8, vertex: vertex as u8, part }), one, &[], false))
    };
    let [x, y, w] = [0, 1, 3].map(|part| at(&mut l, position, part));
    let middle = middle(&mut l, x, y, w);
    let values: Vec<[Value; 4]> = given
        .iter()
        .enumerate()
        .map(|(n, a)| {
            let one = |part| {
                let of = at(&mut l, n, part);
                if flat(a) { [of[0]; 4] } else { strip(&mut l, &middle, of) }
            };
            let parts: Vec<[Value; 4]> = (0..a.ty.width).map(one).collect();
            from_fn(|vertex| match parts[..] {
                [one] => one[vertex],
                _ => {
                    let all: Vec<Value> = parts.iter().map(|part| part[vertex]).collect();
                    l.make(Op::Vector, a.ty, &all)
                }
            })
        })
        .collect();
    let number = number.map(|ty| l.add(Op::Input(Input::PrimitiveId), ty, &[], false));
    for vertex in 0..4 {
        for (n, value) in values.iter().map(|of| of[vertex]).chain(number).enumerate() {
            let ty = l.p.ty(value);
            l.effect(Op::Output(n as u8), ty, &[value]);
        }
        l.effect(Op::Emit, Ty::U32, &[]);
    }
    l.lines
}

/// Which vertex is the middle corner.
struct Middle {
    second: Value,
    third: Value,
    /// One of the three is.
    any: Value,
}

fn middle(l: &mut Lines, x: [Value; 3], y: [Value; 3], w: [Value; 3]) -> Middle {
    let compare = |l: &mut Lines, how, a, b| l.make(Op::Compare(how), Ty::BOOL, &[a, b]);
    let and = |l: &mut Lines, a, b| l.make(Op::BoolAnd, Ty::BOOL, &[a, b]);
    // The same place on the screen is the same x or y only where w is one.
    let none = l.add(Op::Constant(0), Ty::F32, &[], true);
    let mut straight = compare(l, Compare::FloatLt, none, w[0]);
    for other in [w[1], w[2]] {
        let equal = compare(l, Compare::FloatEq, other, w[0]);
        straight = and(l, straight, equal);
    }
    let is: [Value; 3] = from_fn(|n| {
        let mut beside = |x_of: usize, y_of: usize| {
            let (x, y) = (compare(l, Compare::FloatEq, x[n], x[x_of]), compare(l, Compare::FloatEq, y[n], y[y_of]));
            and(l, x, y)
        };
        let (a, b) = ((n + 1) % 3, (n + 2) % 3);
        let (one, other) = (beside(a, b), beside(b, a));
        let either = l.make(Op::BoolOr, Ty::BOOL, &[one, other]);
        and(l, straight, either)
    });
    // Two vertices in one place make two corners: the first counts.
    let later = |l: &mut Lines, this: Value, before: Value| {
        let free = l.make(Op::BoolNot, Ty::BOOL, &[before]);
        (l.make(Op::BoolAnd, Ty::BOOL, &[this, free]), l.make(Op::BoolOr, Ty::BOOL, &[before, this]))
    };
    let (second, before) = later(l, is[1], is[0]);
    let (third, any) = later(l, is[2], before);
    Middle { second, third, any }
}

/// A value at the four vertices of the strip.
fn strip(l: &mut Lines, middle: &Middle, of: [Value; 3]) -> [Value; 4] {
    let ty = l.p.ty(of[0]);
    let [first, second, third] = from_fn(|n| {
        let turned = l.make(Op::Select, ty, &[middle.third, of[(n + 2) % 3], of[n]]);
        l.make(Op::Select, ty, &[middle.second, of[(n + 1) % 3], turned])
    });
    let sum = l.make(Op::FloatAdd, ty, &[second, third]);
    let less = l.make(Op::FloatNeg, ty, &[first]);
    let across = l.make(Op::FloatAdd, ty, &[sum, less]);
    // Without a corner the second triangle has no area.
    let fourth = l.make(Op::Select, ty, &[middle.any, across, third]);
    [first, second, third, fourth]
}

#[cfg(test)]
#[path = "rect_tests.rs"]
mod tests;
