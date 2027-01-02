//! Where a value goes, and so how much care it needs.
//!
//! Computed when asked: a change of the program makes it stale.

use crate::clean::{Address, Atomic, Clean, Compare, Def, Join, Op, Scalar, Semantic, Stmt, Value, What, each_line};
use crate::numbers::Known;

/// What a value is part of in the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Goes {
    /// An address, an index, or a float made into a whole number: one bit is
    /// another object.
    pub place: bool,
    /// The position of a vertex, or a depth that is written: two passes compute
    /// it and have to agree.
    pub position: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Place,
    Position,
}

impl Goes {
    /// Whether it was not known yet.
    fn mark(&mut self, way: Way) -> bool {
        let mark = match way {
            Way::Place => &mut self.place,
            Way::Position => &mut self.position,
        };
        !std::mem::replace(mark, true)
    }
}

/// Whether a line gives the same for no number as for the 0 the console has in
/// its place: a clamp to numbers that are no less than 0, or from 0 down. Only
/// a constant is a number for certain: of two products that are both none, the
/// smaller is none.
fn ends_nan(p: &Clean, d: &Def) -> bool {
    let numbers: Vec<f64> = d.args.iter().filter_map(|&a| if a == Value::NONE { None } else { real(p, a) }).collect();
    match d.op {
        Op::Saturate => true,
        Op::FloatMax => numbers.iter().any(|&x| x >= 0.0),
        Op::FloatMin => numbers.iter().any(|&x| x <= 0.0),
        Op::FloatMedian => numbers.len() == 2 && numbers.iter().all(|&x| x >= 0.0),
        _ => false,
    }
}

/// Whether a question has one answer for 0 and for no number as its operand
/// `n`. No number is less than nothing and equal to nothing: `x > 0` is no for
/// both, but `x < 1` is yes for 0 alone.
pub(crate) fn asks_the_same(d: &Def, n: usize, known: &Known) -> bool {
    let Op::Compare(how) = d.op else { return false };
    if n > 1 || !matches!(how, Compare::FloatLt | Compare::FloatLe | Compare::FloatEq | Compare::FloatNe) {
        return false;
    }
    let other = known.of(d.args[1 - n]);
    let beyond = if n == 0 { other.never_above() } else { other.never_below() };
    match how {
        Compare::FloatLt => beyond,
        Compare::FloatLe => beyond && other.never_zero(),
        // Unequal is yes for no number, and for 0 where the other is none.
        _ => other.never_zero(),
    }
}

/// The constant `v`, a float.
fn real(p: &Clean, v: Value) -> Option<f64> {
    let d = p.def(v);
    let Op::Constant(bits) = d.op else { return None };
    match d.ty.scalar {
        Scalar::F32 => Some(f32::from_bits(bits).into()),
        // Its sign is all that is asked, and whether it is a number.
        Scalar::F16 if bits & 0x7FFF <= 0x7C00 => Some(if bits & 0x7FFF == 0 { 0.0 } else if bits & 0x8000 == 0 { 1.0 } else { -1.0 }),
        _ => None,
    }
}

/// Whether `d` makes a 0 of a 0, so that a clamp behind it still sees one. Any
/// other line may make a number of it: `saturate(x * 0.5 + 0.5)` is 0.5 for 0
/// and 0 for no number.
fn keeps_zero(p: &Clean, d: &Def) -> bool {
    let moves = matches!(
        d.op,
        Op::FloatMulZero | Op::FloatMul | Op::FloatNeg | Op::FloatAbs | Op::Select | Op::Join(_) | Op::ToHalf | Op::FromHalf
    );
    moves || ends_nan(p, d)
}

/// The answer for each value of the program, by its number.
pub(crate) fn goes(p: &Clean, known: &Known) -> Vec<Goes> {
    let sets = sets(p);
    // The third says whether a clamp stands between: no number and 0 are one
    // to it.
    let mut work = Vec::new();
    each_line(p, p.main, &mut |s| {
        if let Stmt::Let(v) | Stmt::Do(v) = s {
            ends(p, v, &mut |v, way| work.push((v, way, false)));
        }
    });
    let mut goes = vec![Goes::default(); p.values.len()];
    let mut clamped = goes.clone();
    while let Some((v, way, mut clamp)) = work.pop() {
        let d = p.def(v);
        clamp &= keeps_zero(p, d);
        let seen = if clamp { &mut clamped } else { &mut goes };
        if !seen[v.0 as usize].mark(way) {
            continue;
        }
        clamp |= ends_nan(p, d);
        let args = d.args.iter().enumerate().filter(|a| *a.1 != Value::NONE);
        match d.op {
            // Its own operands are ends already.
            Op::Access(_) => {}
            Op::Join(Join(j)) => work.extend(sets[j as usize].iter().map(|&v| (v, way, clamp))),
            Op::Select => work.extend([(d.args[0], way, false), (d.args[1], way, clamp), (d.args[2], way, clamp)]),
            _ => work.extend(args.map(|(n, &a)| (a, way, clamp || asks_the_same(d, n, known)))),
        }
    }
    for (goes, clamped) in goes.iter_mut().zip(clamped) {
        // One bit is another object behind a clamp too.
        goes.place |= clamped.place;
    }
    goes
}

/// The operands of a line that are an end by what the line does with them.
fn ends(p: &Clean, v: Value, f: &mut impl FnMut(Value, Way)) {
    let d = p.def(v);
    let mut place = |v| f(v, Way::Place);
    match d.op {
        Op::FloatToUnsigned | Op::FloatToSigned | Op::FloorToSigned | Op::PackUnorm16 | Op::PackSnorm16 => {
            d.args.iter().filter(|&&a| a != Value::NONE).for_each(|&a| place(a));
        }
        Op::LaneAt => place(d.args[1]),
        Op::MeshCounts | Op::Triangle => d.args.iter().filter(|&&a| a != Value::NONE).for_each(|&a| place(a)),
        Op::VertexOutput(_) | Op::PrimitiveOutput(_) => place(d.args[0]),
        Op::Access(a) => {
            let a = p.access(a);
            if let Some(index) = a.on.and_then(|on| on.index) {
                place(index);
            }
            match a.at {
                Address::Bytes(at) => at.value.into_iter().for_each(place),
                Address::Element { index, byte } => [Some(index), byte.value].into_iter().flatten().for_each(place),
                Address::Texel(at) => {
                    at.into_iter().flatten().filter(|&v| p.ty(v).scalar.is_int()).for_each(place);
                }
                Address::Whole => {}
            }
        }
        _ => {}
    }
    if let Some((to, value)) = output(p, d)
        && (*to == Semantic::Position || to.is_depth())
    {
        f(value, Way::Position);
    }
}

/// What `d` writes to an output, and which.
fn output<'a>(p: &'a Clean, d: &Def) -> Option<(&'a Semantic, Value)> {
    let (list, n, value) = match d.op {
        Op::Output(n) => (&p.interface.outputs, n, d.args[0]),
        Op::VertexOutput(n) => (&p.interface.outputs, n, d.args[1]),
        Op::PrimitiveOutput(n) => (&p.interface.primitives, n, d.args[1]),
        _ => return None,
    };
    Some((&list[usize::from(n)].semantic, value))
}

/// Whether `d` hands on that an operand is no number, also as bits.
fn hands_on(p: &Clean, d: &Def, of: impl Fn(Value) -> bool) -> bool {
    let args = || d.args.iter().filter(|&&a| a != Value::NONE && p.ty(a).scalar != Scalar::Bool && of(a));
    match d.op {
        Op::Saturate | Op::Access(_) => false,
        // A whole number is one.
        Op::FloatToUnsigned | Op::FloatToSigned | Op::FloorToSigned | Op::PackUnorm16 | Op::PackSnorm16 => false,
        Op::FloatMin | Op::FloatMax | Op::FloatMedian => args().count() > 1,
        _ => d.ty.scalar != Scalar::Bool && args().next().is_some(),
    }
}

/// The values that may be no number because one of `from` is none. A load has
/// none of them.
pub(crate) fn spread(p: &Clean, from: &[bool]) -> Vec<bool> {
    let mut of = from.to_vec();
    of.resize(p.values.len(), false);
    let mut joins = vec![false; p.joins.len()];
    loop {
        let mut changed = false;
        each_line(p, p.main, &mut |s| {
            let (is, to) = match s {
                Stmt::Let(v) => {
                    let d = p.def(v);
                    let is = if let Op::Join(Join(j)) = d.op { joins[j as usize] } else { hands_on(p, d, |a| of[a.0 as usize]) };
                    (is, &mut of[v.0 as usize])
                }
                Stmt::Set(Join(j), v) => (of[v.0 as usize], &mut joins[j as usize]),
                _ => return,
            };
            changed |= is && !*to;
            *to |= is;
        });
        if !changed {
            return of;
        }
    }
}

/// For each value, whether no number in place of the console's 0 would lead the
/// program elsewhere: into another arm, another turn of a loop, a pixel less, or
/// to another depth.
///
/// Not to another place: no number made whole is 0, on every card and in every
/// form, so an index, a count and an address have the console's 0. And not on the
/// way to a position: a corner that is no number is a triangle that is not drawn,
/// where its author, who wrote a plain product, had the same.
///
/// `none`: the values that may be no number. Not where such a one only picks one
/// of two values, nor through a clamp, or a minimum or a maximum with a number:
/// what comes out is a number, perhaps the wrong one, and does not spread.
pub(crate) fn steers(p: &Clean, known: &Known, none: &[bool]) -> Vec<bool> {
    let sets = sets(p);
    let mut work = Vec::new();
    each_line(p, p.main, &mut |s| match s {
        Stmt::If { when, .. } => work.push((when, true, false)),
        Stmt::Let(v) | Stmt::Do(v) => {
            work.extend(output(p, p.def(v)).filter(|to| to.0.is_depth()).map(|to| (to.1, false, false)));
        }
        _ => {}
    });
    // By whether it is part of the question itself, down to its compares of
    // floats, and whether that has one answer for no number and 0.
    let mut seen = vec![[[false; 2]; 2]; p.values.len()];
    while let Some((v, asks, mut same)) = work.pop() {
        let d = p.def(v);
        same &= keeps_zero(p, d);
        if std::mem::replace(&mut seen[v.0 as usize][usize::from(asks)][usize::from(same)], true) {
            continue;
        }
        let args = d.args.iter().enumerate().filter(|a| *a.1 != Value::NONE);
        match d.op {
            Op::Access(_) | Op::Saturate => {}
            Op::FloatMin | Op::FloatMax | Op::FloatMedian if !hands_on(p, d, |a| none[a.0 as usize]) => {}
            Op::Join(Join(j)) => work.extend(sets[j as usize].iter().map(|&v| (v, asks, same))),
            // No number is a whole 0.
            Op::FloatToUnsigned | Op::FloatToSigned | Op::FloorToSigned | Op::PackUnorm16 | Op::PackSnorm16 => {}
            _ => work.extend(args.filter_map(|(n, &a)| {
                let scalar = p.ty(a).scalar;
                match asks {
                    true if scalar.is_float() => Some((a, false, asks_the_same(d, n, known))),
                    true => Some((a, true, false)),
                    false => (scalar != Scalar::Bool).then_some((a, false, same)),
                }
            })),
        }
    }
    seen.iter().map(|by| by.iter().any(|same| same[0])).collect()
}

/// The values that are not to be no number where the console has a 0, for a
/// clamp, a minimum or a maximum behind them sees another number than 0 there:
/// `saturate(x * 0.5 + 0.5)` is 0.5, and 0 for no number.
///
/// Through lines that keep a 0 a 0 nothing is lost. A bound ends the way, and
/// what is behind one is a number.
pub(crate) fn told_apart(p: &Clean) -> Vec<bool> {
    let mut work = Vec::new();
    each_line(p, p.main, &mut |s| {
        let (Stmt::Let(v) | Stmt::Do(v)) = s else { return };
        let d = p.def(v);
        if matches!(d.op, Op::Saturate | Op::FloatMin | Op::FloatMax | Op::FloatMedian) {
            work.extend(d.args);
        }
    });
    up_to_bounds(p, work).into_iter().map(|keeps| keeps[0]).collect()
}

/// The values behind `from`, up to the next bound: whether one is reached
/// through a line that makes another number of a 0, and through none.
pub(crate) fn up_to_bounds(p: &Clean, from: Vec<Value>) -> Vec<[bool; 2]> {
    let sets = sets(p);
    let mut work: Vec<(Value, bool)> = from.into_iter().map(|v| (v, true)).collect();
    let mut seen = vec![[false; 2]; p.values.len()];
    while let Some((v, mut keeps)) = work.pop() {
        if v == Value::NONE || p.ty(v).scalar == Scalar::Bool {
            continue;
        }
        let d = p.def(v);
        keeps &= keeps_zero(p, d) || matches!(d.op, Op::Vector | Op::Part(_));
        if std::mem::replace(&mut seen[v.0 as usize][usize::from(keeps)], true) {
            continue;
        }
        match d.op {
            Op::Access(_) | Op::Saturate | Op::FloatMin | Op::FloatMax | Op::FloatMedian => {}
            Op::Join(Join(j)) => work.extend(sets[j as usize].iter().map(|&v| (v, keeps))),
            _ => work.extend(d.args.map(|a| (a, keeps))),
        }
    }
    seen
}

/// The values of which the program asks whether they are numbers, or whether
/// what is made of them is: by a class, by a compare with itself or with an
/// infinity, or by their bits.
pub(crate) fn doubted(p: &Clean) -> Vec<bool> {
    let sets = sets(p);
    let mut work = Vec::new();
    each_line(p, p.main, &mut |s| {
        let (Stmt::Let(v) | Stmt::Do(v)) = s else { return };
        let d = p.def(v);
        let [a, b, ..] = d.args;
        let wild = |v: Value| real(p, v).is_some_and(|x| !x.is_finite());
        let asks = match d.op {
            Op::IsClass(_) | Op::Compare(Compare::FloatOrdered) => true,
            Op::Compare(_) => a == b || wild(a) || wild(b) || p.ty(a).scalar.is_int(),
            _ => false,
        };
        if asks {
            work.extend(d.args);
        }
    });
    let mut doubted = vec![false; p.values.len()];
    while let Some(v) = work.pop() {
        if v == Value::NONE || std::mem::replace(&mut doubted[v.0 as usize], true) {
            continue;
        }
        let d = p.def(v);
        match d.op {
            Op::Join(Join(j)) => work.extend(&sets[j as usize]),
            // A number, whatever it is made of.
            Op::Access(_) | Op::Saturate | Op::FloatToUnsigned | Op::FloatToSigned | Op::FloorToSigned => {}
            Op::PackUnorm16 | Op::PackSnorm16 | Op::Compare(_) | Op::IsClass(_) => {}
            _ => work.extend(d.args),
        }
    }
    doubted
}

/// Whether a line hands the sign of a 0 on.
fn moves(op: Op) -> bool {
    match op {
        Op::Bits | Op::Part(_) | Op::Vector | Op::Select | Op::Join(_) => true,
        Op::FirstLane | Op::LaneAt | Op::LaneSwizzle { .. } | Op::QuadSwizzle(_) => true,
        Op::ToHalf | Op::FromHalf | Op::Half(_) | Op::PackHalves => true,
        Op::FloatNeg | Op::FloatMul | Op::FloatMin | Op::FloatMax | Op::FloatMedian | Op::Root => true,
        Op::Floor | Op::Ceil | Op::Truncate | Op::RoundEven | Op::ScaleExact(_) | Op::ScaleByPower => true,
        _ => sum(op),
    }
}

fn sum(op: Op) -> bool {
    matches!(op, Op::FloatAdd | Op::Fused | Op::FusedZero | Op::MulAdd | Op::MulAddZero)
}

/// The operands of such a line that its sign hangs on.
fn signed(p: &Clean, d: &Def, known: &Known) -> Vec<Value> {
    let mut args: Vec<Value> = d.args.into_iter().filter(|&a| a != Value::NONE).collect();
    match d.op {
        Op::Select => drop(args.remove(0)),
        Op::ScaleByPower | Op::LaneAt => args.truncate(1),
        // Of a square, which is no -0, none.
        op if sum(op) && op != Op::FloatAdd => {
            let square = d.args[0] == d.args[1];
            args.drain(..if square { 3 } else { 2 });
        }
        _ => {}
    }
    if sum(d.op) {
        // It is -0 only where all of it is; one with a sure sign does.
        if args.iter().any(|&a| known.of(a).never_zero()) {
            return Vec::new();
        }
        if let Some(&one) = args.iter().find(|&&a| p.def(a).op == Op::FloatMulZero) {
            return vec![one];
        }
    }
    args
}

/// Who sees the sign of a 0 in a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Sign {
    /// One over it is the other infinity, or a line asks for its bits.
    pub turns: bool,
    /// Its bits are compared in memory with those of others: -0 is above every
    /// number there, where 0 is the least.
    pub orders: bool,
}

/// Where the sign of a 0 is seen. A plain store is no reader, nor is a colour:
/// whoever computes with one again asks for himself.
pub(crate) fn signs(p: &Clean, known: &Known) -> Vec<Sign> {
    let sets = sets(p);
    let (turns, orders) = (Sign { turns: true, orders: false }, Sign { turns: false, orders: true });
    let mut work = Vec::new();
    each_line(p, p.main, &mut |s| {
        let (Stmt::Let(v) | Stmt::Do(v)) = s else { return };
        let d = p.def(v);
        let bits = |v: Value| v != Value::NONE && p.ty(v).scalar.is_int();
        match d.op {
            Op::Reciprocal | Op::ReciprocalInteger | Op::ReciprocalRoot => work.push((d.args[0], turns)),
            // One of its two zeros alone.
            Op::IsClass(which) if (which >> 5 ^ which >> 6) & 1 != 0 => work.push((d.args[0], turns)),
            Op::Access(a) => {
                use Atomic::{SignedMax, SignedMin, UnsignedMax, UnsignedMin};
                if let What::Atomic { op: SignedMax | SignedMin | UnsignedMax | UnsignedMin, data, .. } = p.access(a).what {
                    work.push((data, orders));
                }
            }
            // Without the bit of the sign.
            Op::And if d.args[..2].iter().any(|&a| p.constant(a).is_some_and(|m| m >> 31 == 0)) => {}
            _ if !moves(d.op) => work.extend(d.args.iter().filter(|&&a| bits(a)).map(|&a| (a, turns))),
            _ => {}
        }
    });
    let mut seen = vec![Sign::default(); p.values.len()];
    while let Some((v, by)) = work.pop() {
        let old = &mut seen[v.0 as usize];
        let new = Sign { turns: old.turns | by.turns, orders: old.orders | by.orders };
        if *old == new || known.of(v).never_zero() && p.ty(v).scalar.is_float() {
            continue;
        }
        *old = new;
        match p.def(v).op {
            Op::Join(Join(j)) => work.extend(sets[j as usize].iter().map(|&v| (v, by))),
            op if moves(op) => work.extend(signed(p, p.def(v), known).into_iter().map(|v| (v, by))),
            _ => {}
        }
    }
    seen
}

/// What each join is set to, anywhere.
pub(crate) fn sets(p: &Clean) -> Vec<Vec<Value>> {
    let mut sets = vec![Vec::new(); p.joins.len()];
    each_line(p, p.main, &mut |s| {
        if let Stmt::Set(j, v) = s {
            sets[j.0 as usize].push(v);
        }
    });
    sets
}

#[cfg(test)]
#[path = "uses_tests.rs"]
mod tests;
