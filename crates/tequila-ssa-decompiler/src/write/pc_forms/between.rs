//! What goes from one stage to the next in 16 bits, and halves of a word that
//! was only packed.
//!
//! A half goes between two stages as a `float`: the AMD driver loses one that a
//! mesh program gives as a half: its bits are left as they are, and the pixel
//! program reads them as a `float`, which is next to 0. Behind a vertex program
//! they are turned. Both sides of a pair have one type, and a pixel program does
//! not know what is in front, so it is so for all; the registers between two
//! stages have 32 bits anyway. Whole numbers of 16 bits arrive.
//!
//! So the author's `half` there saves nothing, and a `float` that would be
//! rounded to one only for the way goes as it is: two instructions less for each
//! component, and nearer to what was computed. The reader still rounds what it
//! gets, also where it makes a `float` of it again: pixel programs were no
//! shorter without.
//!
//! The console packs two halves into a word on the way. Taken out again each is
//! itself.

use crate::clean::{Clean, Def, Op, Parameter, Scalar, Semantic, Stmt, Ty, Value};
use crate::edit::{Edit, each_line};

pub(super) fn run(p: &mut Clean) -> bool {
    let i = &mut p.interface;
    let [outputs, primitives] = [&mut i.outputs, &mut i.primitives].map(|list| list.iter_mut().map(widen).collect::<Vec<_>>());
    if ![&outputs, &primitives].iter().any(|all| all.contains(&true)) {
        return false;
    }
    unpacked(p);
    each_line(p, |e, line| {
        let &mut Stmt::Do(v) = line else { return false };
        let (wide, at) = match e.p.def(v).op {
            Op::Output(n) => (outputs[usize::from(n)], 0),
            Op::VertexOutput(n) => (outputs[usize::from(n)], 1),
            Op::PrimitiveOutput(n) => (primitives[usize::from(n)], 1),
            _ => return false,
        };
        if wide {
            let given = float(e, e.p.def(v).args[at], v);
            let d = &mut e.p.values[v.0 as usize];
            (d.args[at], d.ty.scalar) = (given, Scalar::F32);
        }
        wide
    });
    true
}

/// Makes a `float` of a parameter that is a half of the author's own; whether
/// it was one.
fn widen(a: &mut Parameter) -> bool {
    let half = a.ty.scalar == Scalar::F16 && matches!(a.semantic, Semantic::Named(_));
    if half {
        a.ty.scalar = Scalar::F32;
    }
    half
}

/// The half `d` takes out of a word, where a line puts the word together.
fn packed(p: &Clean, d: &Def) -> Option<Value> {
    let Op::Half(k) = d.op else { return None };
    let mut word = d.args[0];
    while p.def(word).op == Op::Bits && p.ty(p.def(word).args[0]).scalar.bits() == 32 {
        word = p.def(word).args[0];
    }
    let of = p.def(word);
    (of.op == Op::PackHalves).then(|| of.args[usize::from(k)])
}

/// `v` without the lines that only name its bits anew.
fn bare(p: &Clean, mut v: Value) -> Value {
    while let Def { op: Op::Bits, args: [x, ..], ty, .. } = p.def(v)
        && p.ty(*x).scalar.bits() == ty.scalar.bits()
    {
        v = *x;
    }
    v
}

fn unpacked(p: &mut Clean) {
    each_line(p, |e, line| {
        let &mut Stmt::Let(v) = line else { return false };
        let d = *e.p.def(v);
        if let Some(half) = packed(e.p, &d) {
            e.p.values[v.0 as usize] = e.def(Op::Bits, d.ty, &[bare(e.p, half)], v);
            return true;
        }
        if d.op != Op::Bits {
            return false;
        }
        let of = bare(e.p, d.args[0]);
        e.p.values[v.0 as usize].args[0] = of;
        of != d.args[0]
    });
}

/// The `float` that was rounded to the half `v`, or `v` as one; of a vector
/// each part.
fn float(e: &mut Edit, v: Value, line: Value) -> Value {
    let d = *e.p.def(bare(e.p, v));
    let ty = Ty { scalar: Scalar::F32, ..e.p.ty(v) };
    match d.op {
        Op::ToHalf => d.args[0],
        Op::Vector => {
            let parts: Vec<Value> = d.args.iter().filter(|&&a| a != Value::NONE).map(|&a| float(e, a, line)).collect();
            e.make(Op::Vector, ty, &parts, line)
        }
        _ => {
            let half = if e.p.ty(v).scalar == Scalar::F16 { v } else { e.make(Op::Bits, Ty { scalar: Scalar::F16, ..ty }, &[v], line) };
            e.make(Op::FromHalf, ty, &[half], line)
        }
    }
}

#[cfg(test)]
#[path = "between_tests.rs"]
mod tests;
