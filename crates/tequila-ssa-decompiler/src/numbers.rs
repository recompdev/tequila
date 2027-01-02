//! Which numbers a value may be: below or above 0, 0 itself, an infinity, no
//! number at all. One answer for everyone who asks whether a product can be 0
//! times infinity.
//!
//! The engine's own data counts as valid ([`Resource::is_the_engines`]): what
//! constants, vertices and buffers that are only read hold is finite. What a
//! texture holds, or memory the program can write, may be anything, and so may
//! what the program makes of numbers itself. A finite sum or product stays finite
//! here: what overflows was never right. Computed when asked: a change of the
//! program makes it stale.
//!
//! [`Resource::is_the_engines`]: crate::clean::Resource::is_the_engines

use std::cell::Cell;

use crate::clean::{AccessId, Bound, Class, Clean, Element, Join, Op, Scalar, Scan, Stmt, Ty, Value, What, each_line};
use crate::functions::over_length;
use crate::range::{stays, top};

/// Ten sorts of number as a set, a bit for each. Those that have an order are
/// in it: -infinity, below -1, -1, between, 0, between, 1, above 1, infinity;
/// the last bit is no number.
///
/// Of a whole number `ZERO` alone means what it says; the bits of a float it
/// may have come out of memory with are `WILD`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Numbers(u16);

const SORTS: usize = 10;
const NAN: usize = 9;

/// The ends of the finite sorts from the second on. A sort with two ends has
/// neither of them.
const ENDS: [(f32, f32); 7] =
    [(f32::NEG_INFINITY, -1.0), (-1.0, -1.0), (-1.0, 0.0), (0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, f32::INFINITY)];

type Table = [[Numbers; SORTS]; SORTS];
const SUMS: Table = table(false);
const PRODUCTS: Table = table(true);

impl Numbers {
    const ZERO: Self = Self(1 << 4);
    const ONE: Self = Self(1 << 6);
    const BELOW: Self = Self(0b00_0000_1110);
    const ABOVE: Self = Self(0b00_1110_0000);
    const INFINITIES: Self = Self(0b01_0000_0001);
    const NOT_ONE: Self = Self(1 << NAN);
    const WILD: Self = Self::INFINITIES.or(Self::NOT_ONE);
    const FINITE: Self = Self::BELOW.or(Self::ZERO).or(Self::ABOVE);
    const ALL: Self = Self::FINITE.or(Self::WILD);
    /// From 0 to 1.
    const SHARE: Self = Self(0b00_0111_0000);
    /// From -1 to 1.
    const SIGNED_SHARE: Self = Self(0b00_0111_1100);

    /// Whether it is never a zero, nor a number that counts as one.
    pub fn never_zero(self) -> bool {
        !self.any(Self::ZERO)
    }

    /// Whether it is not above 0; it may be no number.
    pub fn never_above(self) -> bool {
        !self.any(Self::ABOVE.or(Self(1 << 8)))
    }

    /// Whether it is not below 0; it may be no number.
    pub fn never_below(self) -> bool {
        !self.any(Self::BELOW.or(Self(1)))
    }

    /// Whether it is below 0, or no number.
    pub fn below_zero(self) -> bool {
        self.never_above() && self.never_zero()
    }

    /// Whether it may be an infinity or no number.
    pub fn infinite(self) -> bool {
        self.any(Self::WILD)
    }

    /// Whether it may be no number.
    pub fn no_number(self) -> bool {
        self.any(Self::NOT_ONE)
    }

    const fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    const fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    const fn any(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// `then` if it may be one of `of`.
    fn where_any(self, of: Self, then: Self) -> Self {
        if self.any(of) { then } else { Self::default() }
    }

    fn constant(of: Scalar, bits: u32) -> Self {
        let x = match of {
            Scalar::F32 => f32::from_bits(bits),
            // A half: its exponent is all ones, all zeros or neither.
            Scalar::F16 => {
                let size = match (bits >> 10 & 0x1F, bits & 0x3FF) {
                    (0, _) => 0.0,
                    (31, 0) => f32::INFINITY,
                    (31, _) => f32::NAN,
                    (exponent, part) => f32::from_bits((exponent + 112) << 23 | part << 13),
                };
                if bits & 0x8000 != 0 { -size } else { size }
            }
            _ if bits == 0 => 0.0,
            _ => return Self::FINITE.without(Self::ZERO),
        };
        let at = match x {
            _ if x.is_nan() => NAN,
            _ if x.abs() < f32::MIN_POSITIVE => 4,
            f32::NEG_INFINITY => 0,
            f32::INFINITY => 8,
            _ => 1 + ENDS.iter().position(|&(low, high)| low == x && high == x || low < x && x < high).expect("a sort"),
        };
        Self(1 << at)
    }

    /// The sorts in it.
    fn each(self) -> impl Iterator<Item = usize> {
        (0..SORTS).filter(move |n| self.0 >> n & 1 != 0)
    }

    /// Each pair of sorts through `f`; of one value with itself the equal ones.
    fn pairs(self, other: Self, same: bool, f: impl Fn(usize, usize) -> Self) -> Self {
        let mut out = Self::default();
        for a in self.each() {
            for b in other.each().filter(|&b| !same || a == b) {
                out = out.or(f(a, b));
            }
        }
        out
    }

    fn plus(self, other: Self) -> Self {
        if self.and(other) == Self::ALL { self } else { self.pairs(other, false, |a, b| SUMS[a][b]) }
    }

    /// 2 to the power of it. A fog of `1 - exp2(depth * k)` with a `k` of the
    /// wrong sign is infinite.
    fn power(self) -> Self {
        let far = Self(1 << 7 | 1 << 8);
        let up = self.where_any(Self::ABOVE.or(far), Self::ABOVE).or(self.where_any(far, Self(1 << 8)));
        let more = up.or(self.where_any(Self::NOT_ONE, Self::NOT_ONE));
        Self::SHARE.or(more)
    }

    /// `zero_wins`: 0 times anything is 0.
    fn times(self, other: Self, same: bool, zero_wins: bool) -> Self {
        let out = self.pairs(other, same, |a, b| PRODUCTS[a][b]);
        let zero_meets = self.any(Self::ZERO) && other.any(Self::WILD) || self.any(Self::WILD) && other.any(Self::ZERO);
        if zero_meets && !same && !zero_wins { out.or(Self::NOT_ONE) } else { out }
    }

    /// The smaller or the larger; what is no number gives the other one.
    fn pick(self, other: Self, larger: bool) -> Self {
        self.pairs(other, false, |a, b| {
            let n = match (a, b) {
                (NAN, n) | (n, NAN) => n,
                _ if larger => a.max(b),
                _ => a.min(b),
            };
            Self(1 << n)
        })
    }

    fn negated(self) -> Self {
        let turned = (self.0 & 0x1FF).reverse_bits() >> 7;
        Self(turned | self.0 & Self::NOT_ONE.0)
    }

    /// Without its sign.
    fn size(self) -> Self {
        let below = Self::BELOW.or(Self(1));
        self.without(below).or(self.and(below).negated())
    }

    /// Any number on the same side of 0, and 0: a rounding, a power of two.
    fn same_side(self) -> Self {
        let mut out = self;
        for side in [Self::BELOW, Self::ABOVE] {
            if self.any(side) {
                out = out.or(side).or(Self::ZERO);
            }
        }
        out
    }

    /// 0 to 1; what is no number is 0.
    fn saturated(self) -> Self {
        self.pick(Self::ZERO, true).pick(Self::ONE, false)
    }

    fn reciprocal(self) -> Self {
        self.through(|n| match n {
            0 | 8 => Self::ZERO,
            4 => Self::INFINITIES,
            NAN => Self::NOT_ONE,
            1..4 => Self(1 << (4 - n)),
            _ => Self(1 << (12 - n)),
        })
    }

    /// What is below 0 becomes no number: a root or a logarithm.
    fn not_below(self) -> Self {
        let below = Self::BELOW.or(Self(1));
        self.without(below).or(self.where_any(below, Self::NOT_ONE))
    }

    fn root(self) -> Self {
        // A root near 1 is rounded to it.
        let near = self.where_any(Self::ABOVE, Self::ONE);
        self.not_below().or(near)
    }

    fn logarithm(self) -> Self {
        self.not_below().through(|n| match n {
            4 => Self(1),
            5 => Self::BELOW,
            6 => Self::ZERO,
            7 => Self::ABOVE,
            _ => Self(1 << n),
        })
    }

    fn through(self, f: impl Fn(usize) -> Self) -> Self {
        self.each().fold(Self::default(), |out, n| out.or(f(n)))
    }

    /// A whole number as a float.
    fn whole(self, signed: bool) -> Self {
        // At least 1, or at most -1.
        let above = Self(0b00_1100_0000);
        let any = if signed { above.or(above.negated()) } else { above };
        any.or(self.and(Self::ZERO))
    }
}

/// What two sorts make: a sum or a product, where a zero beats what is wild.
const fn table(product: bool) -> Table {
    let mut out = [[Numbers(0); SORTS]; SORTS];
    let mut a = 0;
    while a < SORTS {
        let mut b = 0;
        while b < SORTS {
            out[a][b] = if product { product_of(a, b) } else { sum_of(a, b) };
            b += 1;
        }
        a += 1;
    }
    out
}

const fn sum_of(a: usize, b: usize) -> Numbers {
    match (a, b) {
        (NAN, _) | (_, NAN) | (0, 8) | (8, 0) => Numbers::NOT_ONE,
        (0, _) | (_, 0) => Numbers(1),
        (8, _) | (_, 8) => Numbers(1 << 8),
        _ => {
            let ((a, b), (c, d)) = (ENDS[a - 1], ENDS[b - 1]);
            between(a + c, b + d)
        }
    }
}

const fn product_of(a: usize, b: usize) -> Numbers {
    match (a, b) {
        (4, _) | (_, 4) => return Numbers::ZERO,
        (NAN, _) | (_, NAN) => return Numbers::NOT_ONE,
        (0 | 8, _) | (_, 0 | 8) => return Numbers(if (a < 4) == (b < 4) { 1 << 8 } else { 1 }),
        _ => {}
    }
    let turned = (a < 4) != (b < 4);
    let ((a_low, a_high), (b_low, b_high)) = (size_of(a), size_of(b));
    let mut out = between(a_low * b_low, a_high * b_high);
    // Two small numbers may make one that counts as 0.
    if a_low == 0.0 && b_low == 0.0 {
        out = out.or(Numbers::ZERO);
    }
    if turned {
        out = Numbers((out.0 & 0x1FF).reverse_bits() >> 7);
    }
    out
}

/// The ends of a finite sort without its sign.
const fn size_of(sort: usize) -> (f32, f32) {
    let (low, high) = ENDS[sort - 1];
    if sort < 4 { (-high, -low) } else { (low, high) }
}

/// The sorts of the numbers between two ends, or of the one number that both
/// are. A result is rounded to an end that is not 0, never to 0.
const fn between(low: f32, high: f32) -> Numbers {
    let mut out = 0;
    let mut n = 0;
    while n < ENDS.len() {
        let (from, to) = ENDS[n];
        let point = from == to;
        let is = if low == high {
            point && from == low || from < low && low < to
        } else if point {
            low < from && from < high || from != 0.0 && (from == low || from == high)
        } else {
            low < to && from < high
        };
        if is {
            out |= 1 << (n + 1);
        }
        n += 1;
    }
    Numbers(out)
}

/// The answer for each value of the program, and for each join.
pub(crate) struct Known {
    values: Vec<Numbers>,
}

impl Known {
    pub fn of(&self, v: Value) -> Numbers {
        self.values[v.0 as usize]
    }
}

pub(crate) fn numbers(p: &Clean) -> Known {
    with(p, Numbers::ALL)
}

/// The same where the rest of memory too holds numbers that are finite: an
/// infinity and no number at all are then what the program itself makes.
pub(crate) fn own_numbers(p: &Clean) -> Known {
    with(p, Numbers::FINITE)
}

/// `memory`: what a float of it may be.
fn with(p: &Clean, memory: Numbers) -> Known {
    let mut known = vec![Numbers::default(); p.values.len()];
    for (known, d) in known.iter_mut().zip(&p.values) {
        // These have no line.
        match d.op {
            Op::Constant(bits) => *known = Numbers::constant(d.ty.scalar, bits),
            Op::Input(_) | Op::Undefined => *known = Numbers::FINITE,
            _ => {}
        }
    }
    let mut joins = vec![Numbers::default(); p.joins.len()];
    // What a line has read in this walk. A set that grows behind its reader, as
    // in a loop, asks for another walk; one that nobody has read yet does not,
    // for the next walk would find every line as this one left it.
    let read_values = vec![Cell::new(false); p.values.len()];
    let read_joins = vec![Cell::new(false); p.joins.len()];
    // A set only grows, so the turns of a loop come to an end.
    loop {
        let mut again = false;
        read_values.iter().chain(&read_joins).for_each(|read| read.set(false));
        each_line(p, p.main, &mut |s| {
            let (is, to, read) = match s {
                Stmt::Let(v) if p.ty(v).scalar != Scalar::Bool => {
                    let value = |v: Value| {
                        read_values[v.0 as usize].set(true);
                        known[v.0 as usize]
                    };
                    let join = |Join(j)| {
                        read_joins[j as usize].set(true);
                        joins[j as usize]
                    };
                    let is = made(p, v, memory, value, join);
                    (is, &mut known[v.0 as usize], &read_values[v.0 as usize])
                }
                Stmt::Set(Join(j), v) => {
                    read_values[v.0 as usize].set(true);
                    (known[v.0 as usize], &mut joins[j as usize], &read_joins[j as usize])
                }
                _ => return,
            };
            let new = to.or(is);
            again |= new != *to && read.get();
            *to = new;
        });
        if !again {
            return Known { values: known };
        }
    }
}

/// What the operation of `v` makes of its operands.
fn made(p: &Clean, v: Value, memory: Numbers, of: impl Fn(Value) -> Numbers, join: impl Fn(Join) -> Numbers) -> Numbers {
    const ZERO: Numbers = Numbers::ZERO;
    let d = p.def(v);
    let arg = |n: usize| of(d.args[n]);
    let args = || d.args.iter().filter(|&&a| a != Value::NONE).map(|&a| of(a));
    let same = d.args[0] == d.args[1];
    let not_zero = || Numbers::FINITE.without(ZERO);
    // A whole number that does not wrap.
    let fits = || d.ty == Ty::U32 && stays(p, v);
    match d.op {
        Op::Access(a) => accessed(p, a, memory),
        Op::Join(j) => join(j),
        Op::Vector => args().fold(Numbers::default(), Numbers::or),
        Op::Select => arg(1).or(arg(2)),
        Op::Part(_) | Op::FirstLane | Op::QuadSwizzle(_) | Op::Reduce(Scan::FloatMin | Scan::FloatMax) => arg(0),
        // A lane that does not run has a 0.
        Op::LaneAt | Op::LaneSwizzle { .. } => arg(0).or(ZERO),
        Op::Reduce(Scan::FloatAdd) => arg(0).or(arg(0).plus(arg(0))),
        Op::ScanBelow(Scan::FloatAdd) => arg(0).or(arg(0).plus(arg(0))).or(ZERO),

        // A 0 only where the other number is this very one below 0.
        Op::FloatAdd if d.args[..2].iter().any(|&a| least(p, a)) => arg(0).plus(arg(1)).without(ZERO),
        Op::FloatAdd => arg(0).plus(arg(1)),
        Op::FloatMul => arg(0).times(arg(1), same, false),
        // At most 1, but for the rounding.
        Op::FloatMulZero if let Some(sum) = over_length(p, d) => Numbers::FINITE.or(of(sum).and(Numbers::NOT_ONE)),
        Op::FloatMulZero => arg(0).times(arg(1), same, true),
        Op::Fused | Op::MulAdd => arg(0).times(arg(1), same, false).plus(arg(2)),
        Op::FusedZero | Op::MulAddZero => arg(0).times(arg(1), same, true).plus(arg(2)),
        Op::FloatNeg => arg(0).negated(),
        Op::FloatAbs => arg(0).size(),
        Op::Saturate => arg(0).saturated(),
        Op::FloatMin => arg(0).pick(arg(1), false),
        Op::FloatMax => arg(0).pick(arg(1), true),
        Op::FloatMedian => median([arg(0), arg(1), arg(2)]),
        Op::Reciprocal | Op::ReciprocalInteger => arg(0).reciprocal(),
        Op::ReciprocalRoot => arg(0).root().reciprocal(),
        Op::Root => arg(0).root(),
        Op::Log2 => arg(0).logarithm(),
        Op::Exp2 => arg(0).power(),
        Op::Sin | Op::Cos | Op::SinTurns | Op::CosTurns => {
            Numbers::SIGNED_SHARE.or(arg(0).where_any(Numbers::WILD, Numbers::NOT_ONE))
        }
        Op::Fraction => Numbers::SHARE.or(arg(0).where_any(Numbers::WILD, Numbers::NOT_ONE)),
        Op::Floor | Op::Ceil | Op::Truncate | Op::RoundEven | Op::ScaleExact(_) | Op::ScaleByPower => {
            arg(0).same_side()
        }
        Op::ToHalf | Op::FromHalf => arg(0).same_side(),

        Op::UnsignedToFloat => arg(0).whole(false),
        Op::SignedToFloat => arg(0).whole(true),
        // The lowest byte of a number that has no other.
        Op::ByteToFloat(0) if top(p, d.args[0]) <= 0xFF => arg(0).whole(false),
        Op::ByteToFloat(_) => ZERO.whole(false),
        Op::FloatToUnsigned | Op::FloatToSigned | Op::FloorToSigned => Numbers::FINITE,
        Op::Or | Op::UnsignedMax if arg(0).never_zero() || arg(1).never_zero() => not_zero(),
        Op::IntAdd if (arg(0).never_zero() || arg(1).never_zero()) && fits() => not_zero(),
        Op::IntMul if arg(0).never_zero() && arg(1).never_zero() && fits() => not_zero(),
        Op::ShiftLeft if arg(0).never_zero() && fits() => not_zero(),
        // This lane is one of them.
        Op::CountLanes if p.constant(d.args[0]) == Some(1) => not_zero(),

        _ if args().any(Numbers::infinite) => Numbers::ALL,
        _ => Numbers::FINITE,
    }
}

/// A number that somebody adds for what is made of 0 alone: 1e-30, not 0.001.
fn least(p: &Clean, v: Value) -> bool {
    let size = |k| f32::from_bits(k).abs();
    p.ty(v).scalar == Scalar::F32 && p.constant(v).is_some_and(|k| (f32::MIN_POSITIVE..1e-28).contains(&size(k)))
}

/// The middle of three; with one that is no number the smaller of the others.
fn median([a, b, c]: [Numbers; 3]) -> Numbers {
    let mut out = a.pick(b, true).pick(c, false).pick(a.pick(b, false), true);
    for (x, y, z) in [(a, b, c), (b, a, c), (c, a, b)] {
        out = out.or(x.where_any(Numbers::NOT_ONE, y.pick(z, false)));
    }
    out
}

fn accessed(p: &Clean, a: AccessId, memory: Numbers) -> Numbers {
    let a = p.access(a);
    let Some(on) = a.on else { return memory };
    let r = &p.resources[on.resource.0 as usize];
    match a.what {
        // What is bound has a size.
        What::Size { .. } => Numbers::FINITE.without(Numbers::ZERO),
        What::Lod { .. } => Numbers::FINITE,
        What::Sample { how, .. } | What::Gather { how, .. } if how.against.is_some() => Numbers::SHARE,
        _ if r.class == Class::Constants => Numbers::FINITE,
        // An array of the program; a word may be read as either kind.
        _ if let Bound::Held(words) = &r.bound => {
            let one = |ty, &word| Numbers::constant(ty, word);
            words.iter().map(|w| one(Scalar::F32, w).or(one(Scalar::U32, w))).fold(Numbers::default(), Numbers::or)
        }
        _ => match r.element {
            Element::None | Element::Float | Element::Long if r.is_the_engines() => Numbers::FINITE,
            Element::None | Element::Float | Element::Long => memory,
            Element::Normal => Numbers::SIGNED_SHARE,
            Element::Unsigned | Element::Signed => Numbers::FINITE,
        },
    }
}

#[cfg(test)]
#[path = "numbers_tests.rs"]
mod tests;
