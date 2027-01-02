//! Questions about the class of a float. The four with a name in a PC language
//! stay as they are, their opposites are one of them negated, and any other set
//! of classes is ranges of the float's bits.

use crate::clean::{Clean, Compare, Def, Op, Scalar, Stmt, Ty, Value};
use crate::edit::{Edit, each_line};
use crate::rules::{A, Rule, condition, op};

pub(super) const TABLE: &[Rule] = &[
    Rule::new("a number", op(Op::IsClass(0x3FC), &[A]), op(Op::BoolNot, &[condition(Op::IS_NAN, &[A])])),
    Rule::new("not infinite", op(Op::IsClass(0x1FB), &[A]), op(Op::BoolNot, &[condition(Op::IS_INFINITE, &[A])])),
    Rule::new("not finite", op(Op::IsClass(0x207), &[A]), op(Op::BoolNot, &[condition(Op::IS_FINITE, &[A])])),
    Rule::new("not normal", op(Op::IsClass(0x2F7), &[A]), op(Op::BoolNot, &[condition(Op::IS_NORMAL, &[A])])),
];

/// Where the bits of each class start, from +0 up, and the class's bit for a
/// float without the sign and with it.
const REGIONS: [(u32, u16, u16); 6] = [
    (0, 1 << 6, 1 << 5),
    (1, 1 << 7, 1 << 4),
    (0x0080_0000, 1 << 8, 1 << 3),
    (0x7F80_0000, 1 << 9, 1 << 2),
    (0x7F80_0001, 1 << 0, 1 << 0),
    (0x7FC0_0000, 1 << 1, 1 << 1),
];
const SIGN: u32 = 1 << 31;

fn by_ranges(p: &Clean, d: &Def) -> Option<u16> {
    let Op::IsClass(set) = d.op else { return None };
    let named = [Op::IS_NAN, Op::IS_INFINITE, Op::IS_FINITE, Op::IS_NORMAL].contains(&d.op);
    (!named && p.ty(d.args[0]).scalar == Scalar::F32).then_some(set & 0x3FF)
}

pub(super) fn gone(p: &Clean, d: &Def) -> bool {
    by_ranges(p, d).is_some()
}

pub(super) fn run(p: &mut Clean) -> bool {
    each_line(p, |e, line| {
        let &mut Stmt::Let(v) = line else { return false };
        let Some(set) = by_ranges(e.p, e.p.def(v)) else { return false };
        let width = e.p.ty(v).width;
        let (words, conditions) = (Ty::of(Scalar::U32, width), Ty::of(Scalar::Bool, width));
        let x = e.p.def(v).args[0];
        let mut bits = e.make(Op::Bits, words, &[x], v);
        let ranges = if REGIONS.iter().all(|&(_, plus, minus)| (set & plus != 0) == (set & minus != 0)) {
            let size = e.constant(Scalar::U32, !SIGN);
            bits = e.make(Op::And, words, &[bits, size], v);
            ranges(set, false)
        } else {
            ranges(set, true)
        };
        let tests: Vec<Value> = ranges.iter().map(|&(start, last)| inside(e, bits, start, last, words, v)).collect();
        // The value of the line is the last question, so that it needs no copy.
        let (first, others) = tests.split_first().expect("at least one range");
        let all = others.iter().fold(*first, |all, &one| e.make(Op::BoolOr, conditions, &[all, one], v));
        let def = e.def(Op::BoolOr, conditions, &[all, all], v);
        e.p.values[v.0 as usize] = def;
        true
    })
}

/// The first and last bits of each range the classes of `set` make, together
/// where they touch. No class at all is a range that ends before it starts.
fn ranges(set: u16, signs: bool) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for sign in [0, SIGN].into_iter().take(1 + usize::from(signs)) {
        for (n, &(start, plus, minus)) in REGIONS.iter().enumerate() {
            if set & if sign == 0 { plus } else { minus } == 0 {
                continue;
            }
            let last = REGIONS.get(n + 1).map_or(!SIGN, |next| next.0 - 1);
            let (start, last) = (start | sign, last | sign);
            match out.last_mut() {
                Some(before) if before.1.wrapping_add(1) == start => before.1 = last,
                _ => out.push((start, last)),
            }
        }
    }
    if out.is_empty() {
        out.push((1, 0));
    }
    out
}

/// `start <= bits <= last`, by one subtraction and one compare at most.
fn inside(e: &mut Edit, bits: Value, start: u32, last: u32, words: Ty, line: Value) -> Value {
    let conditions = Ty::of(Scalar::Bool, words.width);
    let from_0 = if start == 0 {
        bits
    } else {
        let start = e.constant(Scalar::U32, start);
        e.make(Op::IntSub, words, &[bits, start], line)
    };
    let count = e.constant(Scalar::U32, last.wrapping_sub(start));
    let how = if last < start { Compare::UnsignedLt } else { Compare::UnsignedLe };
    let (a, b) = if last < start { (count, count) } else { (from_0, count) };
    e.make(Op::Compare(how), conditions, &[a, b], line)
}
