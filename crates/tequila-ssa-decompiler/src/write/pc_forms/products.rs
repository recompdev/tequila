//! Products and sums: which are fused, and which are guarded against a zero
//! times infinity. [`uses`] says where a value goes; nothing else decides.
//!
//! The title's source has ordinary products. Its compiler for this console
//! took the multiply where a zero beats an infinity and a NaN, which the source
//! did not ask for, so a plain product is written. Care is taken only where a
//! factor may be infinite while the other may be 0 ([`numbers`]), and the NaN
//! would lead the program elsewhere ([`uses::steers`]): into another arm, or to
//! another depth. That factor is 0 where the other one is, for this product
//! alone: whoever else reads it sees the infinity, as on the console. Where nothing else can make the product no
//! number, a 0 in place of no number is the same and cheaper ([`number`]). A
//! guard is on the product itself, not on what is made of it: `(u + 5) * w` with
//! `u` such a product is `5 * w`.
//! Everywhere else the product is plain, and no NaN of it is written
//! ([`stored`]), nor is a bound put in its place ([`bounds`]); a colour or a pick
//! made with one differs from the console's.
//!
//! A sum the console rounds twice is a product and a sum where its author wrote
//! `precise`, where a whole number is made of it, and on the way to a position
//! or a depth, which another pass computes too, unless [`super::sums`] gave it
//! one form before; else a `mad`: the driver may round once.

use super::{bounds, stored};
use crate::clean::{Clean, Compare, Def, Input, Interpolation, Op, Scalar, Stmt, Ty, Value};
use crate::edit::{Edit, each_line};
use crate::functions::{Readers, is_pow};
use crate::numbers::{Known, Numbers, numbers, own_numbers};
use crate::rules::{A, B, C, Term, op, put, real};
use crate::uses::{self, Sign};
use crate::hash::Map as HashMap;

const PRODUCT: Term = op(Op::FloatMul, &[A, B]);
const FUSED: Term = op(Op::Fused, &[A, B, C]);
/// A product with no -0. A question on its bits: a sum with +0, which would do
/// by the rules of DXIL, a driver takes away.
const PLUS: Term = {
    const BITS: Term = Term::Op(Op::Bits, Some(Scalar::U32), &[PRODUCT]);
    const MINUS: Term = Term::Op(Op::Compare(Compare::IntEq), Some(Scalar::Bool), &[BITS, Term::Bits(Scalar::U32, 1 << 31)]);
    op(Op::Select, &[MINUS, real(0.0), PRODUCT])
};
/// Rounded twice.
const APART: Term = op(Op::FloatAdd, &[PRODUCT, C]);

pub(super) fn gone(d: &Def) -> bool {
    matches!(d.op, Op::FloatMulZero | Op::MulAdd | Op::MulAddZero | Op::FusedZero)
}

/// What `v` is without a sign.
fn size(p: &Clean, mut v: Value) -> Value {
    while let Def { op: Op::FloatNeg | Op::FloatAbs, args: [x, ..], .. } = p.def(v) {
        v = *x;
    }
    v
}

/// Whether `d` is a product, or has one, in which a 0 beats an infinity. The
/// console has these for 32 bits alone.
pub(super) fn wins(d: &Def) -> bool {
    matches!(d.op, Op::FloatMulZero | Op::FusedZero | Op::MulAddZero) && d.ty.scalar == Scalar::F32
}

/// Which factor of a product, in which 0 beats an infinity, may be wild while
/// the other is 0. A number times itself is 0 only where both are.
pub(super) fn wild(p: &Clean, d: &Def, known: &Known) -> [bool; 2] {
    let [a, b, ..] = d.args;
    let one = |x: Value, other: Value| known.of(x).infinite() && !known.of(other).never_zero();
    if wins(d) && size(p, a) != size(p, b) { [one(a, b), one(b, a)] } else { [false; 2] }
}

/// `1 - x`, or another constant less `x`, of a flat input `x`: a number the
/// engine keeps for a whole object, which no program holds in 0..1.
fn less_a_flat_one(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    let [a, b, ..] = d.args;
    let flat = |x: &Def| match x.op {
        Op::Input(Input::Parameter { number, .. }) => p.interface.inputs[usize::from(number)].interpolation == Interpolation::Flat,
        _ => false,
    };
    let is = |one: Value, less: Value| {
        let less = p.def(less);
        p.constant(one).is_some() && less.op == Op::FloatNeg && flat(p.def(less.args[0]))
    };
    d.op == Op::FloatAdd && (is(a, b) || is(b, a))
}

/// Whether a product may be -0 where the console has +0: which factor may be 0
/// while the other is below it.
fn minus(d: &Def, known: &Known) -> [bool; 2] {
    let [a, b, ..] = d.args;
    if d.op != Op::FloatMulZero || a == b {
        return [false; 2];
    }
    let may = |x: Value, y: Value| !known.of(x).never_zero() && !known.of(y).never_below();
    [may(a, b), may(b, a)]
}

/// Whether the 0 of a product has to be the console's, which is +0. A plain one
/// is -0 where the other factor is below 0.
///
/// Mostly nobody divides by a 0 on purpose, and a driver takes its sign as free.
/// But times a constant below 0 the 0 of an empty texel is -0 every time, and
/// one over it the other infinity; and as bits in memory -0 is no least number.
/// Numbers of the engine alone do it too: a product that is one for the whole
/// wave, or a factor that is [`less_a_flat_one`]. A 0 there is one of a whole
/// object, not of a pixel here and there, and nothing says that the other factor
/// is not below 0.
fn plus(p: &Clean, d: &Def, sign: Sign, known: &Known) -> bool {
    let [a, b, ..] = d.args;
    let may = minus(d, known);
    let does = |y: Value| known.of(y).below_zero() || d.uniform || less_a_flat_one(p, y);
    sign.turns && (may[0] && does(b) || may[1] && does(a)) || sign.orders && may.contains(&true)
}

/// `x != 0` for a product `x`, where the console asks whether its word has a bit
/// set: there a 0 has none, and here -0 has one. Free, and what the author wrote.
fn questions(p: &mut Clean) {
    each_line(p, |e, line| {
        let &mut Stmt::Let(v) = line else { return false };
        let d = *e.p.def(v);
        let asks = match d.op {
            Op::Compare(Compare::IntEq) => Compare::FloatEq,
            Op::Compare(Compare::IntNe) => Compare::FloatNe,
            _ => return false,
        };
        let [a, b, ..] = d.args;
        let Some(word) = [(a, b), (b, a)].into_iter().find_map(|(k, w)| (e.p.constant(k) == Some(0)).then_some(w)) else { return false };
        let of = *e.p.def(word);
        if of.op != Op::Bits || e.p.def(of.args[0]).op != Op::FloatMulZero {
            return false;
        }
        let zero = e.constant(Scalar::F32, 0);
        e.p.values[v.0 as usize] = e.def(Op::Compare(asks), d.ty, &[zero, of.args[0]], v);
        true
    });
}

/// The guards of a body.
#[derive(Default)]
struct Guards {
    body: usize,
    /// Whether a value is 0: one question for all products with it, the three
    /// channels of a colour.
    zeros: HashMap<Value, Value>,
    held: HashMap<[Value; 2], Value>,
    /// Of a product that [`Asks::on`] has: the values of which one being 0 makes
    /// it 0 on the console, whatever it says itself.
    late: HashMap<Value, Vec<Value>>,
}

impl Guards {
    /// Whether `a` is 0.
    fn zero(&mut self, e: &mut Edit, a: Value, v: Value) -> Value {
        let ty = Ty::of(Scalar::Bool, e.p.ty(v).width);
        *self.zeros.entry(a).or_insert_with(|| {
            let zero = e.constant(Scalar::F32, 0);
            e.make(Op::Compare(Compare::FloatEq), ty, &[a, zero], v)
        })
    }

    /// `b`, and 0 where `a` is 0.
    fn held(&mut self, e: &mut Edit, a: Value, b: Value, v: Value) -> Value {
        if let Some(&held) = self.held.get(&[a, b]) {
            return held;
        }
        let is = self.zero(e, a, v);
        let zero = e.constant(Scalar::F32, 0);
        let held = e.make(Op::Select, e.p.ty(v), &[is, zero, b], v);
        self.held.insert([a, b], held);
        held
    }

    /// Whether one of `all` is 0. Those that nobody else asks about share a
    /// question: whether the smallest is.
    fn any_zero(&mut self, e: &mut Edit, all: &[Value], asked: &HashMap<Value, usize>, v: Value) -> Value {
        let ty = e.p.ty(v);
        let (alone, shared): (Vec<Value>, Vec<Value>) = all.iter().partition(|a| asked.get(a) == Some(&1));
        let sizes: Vec<Value> = match alone[..] {
            [_, _, ..] => alone.iter().map(|&a| e.make(Op::FloatAbs, ty, &[a], v)).collect(),
            _ => alone,
        };
        let least = sizes.into_iter().reduce(|a, b| e.make(Op::FloatMin, ty, &[a, b], v));
        let is: Vec<Value> = shared.into_iter().chain(least).map(|a| self.zero(e, a, v)).collect();
        let ty = Ty::of(Scalar::Bool, ty.width);
        is.into_iter().reduce(|a, b| e.make(Op::BoolOr, ty, &[a, b], v)).expect("a guard has a reason")
    }
}

/// `made`, and 0 where it is no number, of a value that may be `side`. The
/// smaller of no number and 0 is the 0, and so is the larger; of a number and
/// the smaller of it and 0 the larger is the number itself. One instruction of a
/// card that has both in one, two of another, and neither a question nor a mask;
/// where the sign is known one is enough anywhere.
pub(super) fn number(e: &mut Edit, made: Value, side: Numbers, v: Value) -> Def {
    let ty = e.p.ty(v);
    let zero = e.constant(ty.scalar, 0);
    if side.never_above() && !side.never_below() {
        return e.def(Op::FloatMin, ty, &[made, zero], v);
    }
    let least = if side.never_below() { zero } else { e.make(Op::FloatMin, ty, &[made, zero], v) };
    e.def(Op::FloatMax, ty, &[made, least], v)
}

/// What the products ask, for the whole program.
struct Asks {
    /// Which factor needs a guard.
    wild: Vec<[bool; 2]>,
    /// The products that would need one and have none.
    plain: Vec<bool>,
    /// How many products ask whether a value is 0.
    zeros: HashMap<Value, usize>,
    /// The guarded products that only go into others in the same body: one
    /// choice at the end does for all of them, for a 0 stays one.
    on: Vec<bool>,
    /// The products whose 0 has to be +0 ([`plus`]).
    plus: Vec<bool>,
    /// The products that [`number`] is right for. They are no number for one
    /// reason alone, a 0 times an infinity: the program itself makes no factor
    /// that is none. One in memory counts as 0 then, so not where the
    /// program asks for it ([`uses::doubted`]). And nobody sees whether their 0 is +0.
    sure: Vec<bool>,
}

impl Asks {
    fn new(p: &Clean, known: &Known, own: &Known) -> Self {
        let mut wild: Vec<_> = p.values.iter().map(|d| wild(p, d, known)).collect();
        let mut plain: Vec<_> = wild.iter().map(|w| w.contains(&true)).collect();
        let mut steers = uses::steers(p, known, &uses::spread(p, &plain));
        let left: Vec<bool> = plain.iter().zip(&steers).map(|(plain, steers)| *plain && !steers).collect();
        // An infinity of the program's own is gone by now, and one in memory rare:
        // only what the program makes no number is asked for.
        let none = |d: &Def| d.args[..2].iter().any(|&a| a != Value::NONE && own.of(a).no_number());
        let needed = bounds::needed(p, known, own, &left);
        steers.iter_mut().zip(needed).zip(&p.values).for_each(|((steers, needed), d)| *steers |= needed && none(d));
        let readers = p.values.iter().any(|d| d.op == Op::Log2).then(|| Readers::new(p));
        for (((wild, plain), steers), v) in wild.iter_mut().zip(&mut plain).zip(steers).zip((0..).map(Value)) {
            // pow(0, 0) is 1, and two lines make it so.
            let steers = steers || readers.as_ref().is_some_and(|readers| is_pow(p, readers, v));
            *plain &= !steers;
            if !steers {
                *wild = [false; 2];
            }
        }
        let signs = uses::signs(p, known);
        let plus = p.values.iter().zip(&signs).map(|(d, &sign)| plus(p, d, sign, known)).collect();
        let ends = |v: Value| wild[v.0 as usize].contains(&true) && p.def(v).op == Op::FloatMulZero;
        let mut zeros = HashMap::default();
        let mut on = vec![false; p.values.len()];
        let mut body = vec![usize::MAX; p.values.len()];
        for (b, lines) in p.bodies.iter().enumerate() {
            for s in lines {
                if let Stmt::Let(v) = *s {
                    body[v.0 as usize] = b;
                    on[v.0 as usize] = ends(v);
                    let [first, second] = wild[v.0 as usize];
                    let [x, y, ..] = p.def(v).args;
                    [(y, first), (x, second)].into_iter().filter(|a| a.1).for_each(|(a, _)| *zeros.entry(a).or_insert(0) += 1);
                }
            }
        }
        for (b, lines) in p.bodies.iter().enumerate() {
            for s in lines {
                let mut sees = |v: Value| on[v.0 as usize] = false;
                match *s {
                    Stmt::Let(v) | Stmt::Do(v) => {
                        let d = p.def(v);
                        let ends = ends(v);
                        let args = d.args.iter().filter(|&&a| a != Value::NONE);
                        args.filter(|a| !ends || body[a.0 as usize] != b).for_each(|&a| sees(a));
                        if let Op::Access(a) = d.op {
                            p.access(a).each_value(sees);
                        }
                    }
                    Stmt::Set(_, v) | Stmt::If { when: v, .. } => sees(v),
                    _ => {}
                }
            }
        }
        let doubted = uses::doubted(p);
        let sure = |(n, d): (usize, &Def)| {
            let seen = (signs[n].turns || signs[n].orders) && minus(d, known).contains(&true);
            let number = !d.args[..2].iter().any(|&a| a == Value::NONE || own.of(a).no_number());
            gone(d) && number && !seen && !doubted[n]
        };
        let sure = p.values.iter().enumerate().map(sure).collect();
        Asks { wild, plain, zeros, on, plus, sure }
    }
}

pub(super) fn run(p: &mut Clean) -> bool {
    if !p.values.iter().any(gone) {
        return false;
    }
    questions(p);
    let known = numbers(p);
    let goes = uses::goes(p, &known);
    let own = own_numbers(p);
    let asks = Asks::new(p, &known, &own);
    bounds::one_clamp(p, &asks.plain, &own);
    let places = stored::places(p, &asks.plain, &known, &own);
    let mut guards = Guards::default();
    each_line(p, |e, line| {
        let &mut Stmt::Let(v) = line else { return false };
        let mut d = *e.p.def(v);
        if !gone(&d) {
            return false;
        }
        if guards.body != e.body {
            guards = Guards { body: e.body, ..Guards::default() };
        }
        let goes = goes[v.0 as usize];
        let [a, b, ..] = d.args;
        let wild = asks.wild[v.0 as usize];
        let on = asks.on[v.0 as usize];
        // With one factor to doubt the choice stands in front of the product,
        // which the driver may then fuse with a sum.
        let sure = asks.sure[v.0 as usize] && wild.contains(&true);
        if on || d.op == Op::FloatMulZero && (sure || wild == [true; 2]) || [a, b].iter().any(|x| guards.late.contains_key(x)) {
            let mut all: Vec<Value> = [(a, wild[1]), (b, wild[0])].into_iter().filter(|x| x.1).map(|x| x.0).collect();
            all.extend([a, b].iter().filter_map(|x| guards.late.get(x)).flatten());
            all.sort_unstable();
            all.dedup();
            if on {
                guards.late.insert(v, all);
                put(e, &PRODUCT, v, &d.args);
                return true;
            }
            let mut product = e.make(Op::FloatMul, d.ty, &[a, b], v);
            if sure {
                e.p.values[v.0 as usize] = number(e, product, known.of(v), v);
                return true;
            }
            let zero = e.constant(Scalar::F32, 0);
            if asks.plus[v.0 as usize] {
                let word = e.make(Op::Bits, Ty::of(Scalar::U32, d.ty.width), &[product], v);
                let minus = e.constant(Scalar::U32, 1 << 31);
                let minus = e.make(Op::Compare(Compare::IntEq), Ty::of(Scalar::Bool, d.ty.width), &[word, minus], v);
                product = e.make(Op::Select, d.ty, &[minus, zero, product], v);
            }
            let is = guards.any_zero(e, &all, &asks.zeros, v);
            e.p.values[v.0 as usize] = e.def(Op::Select, d.ty, &[is, zero, product], v);
            return true;
        }
        if wild[0] {
            d.args[0] = guards.held(e, b, a, v);
        }
        if wild[1] {
            d.args[1] = guards.held(e, a, b, v);
        }
        let form = match d.op {
            Op::FloatMulZero if asks.plus[v.0 as usize] => &PLUS,
            Op::FloatMulZero => &PRODUCT,
            Op::MulAdd | Op::MulAddZero if d.precise || goes.place || goes.position => &APART,
            _ => &FUSED,
        };
        put(e, form, v, &d.args);
        true
    });
    stored::run(p, &places, &known);
    true
}

#[cfg(test)]
#[path = "products_tests.rs"]
mod tests;
