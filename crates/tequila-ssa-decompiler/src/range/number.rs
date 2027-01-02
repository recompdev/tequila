//! What a whole number of 32 bits may be: its ends, and the bits every run has
//! the same. Whole numbers go round at 2^32, so the ends are those of a piece
//! of a circle: -1 to 5 and `u32::MAX` to 5 are one piece, and who asks says
//! whether he reads it with a sign or without.
//!
//! The arithmetic is that of LLVM's known bits and constant ranges and of the
//! range analysis of Mesa's NIR, written anew.

/// No run gives less than the first nor more than the second, but for a
/// multiple of 2^32: -1 and `u32::MAX` are one number.
pub(crate) type Span = (i64, i64);

pub(super) const ROUND: i64 = 1 << 32;
/// The least number with a sign.
pub(super) const LEAST: i64 = -ROUND / 2;
const ANY: Span = (0, ROUND - 1);

/// A set of whole numbers: those of a span that have some bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Range {
    span: Span,
    /// The bits that are 0 in every run, and those that are 1.
    zeros: u32,
    ones: u32,
}

impl Range {
    pub const ANY: Self = Self { span: ANY, zeros: 0, ones: 0 };

    pub fn exact(k: u32) -> Self {
        let n = i64::from(k as i32);
        Self { span: (n, n), zeros: !k, ones: k }
    }

    /// From `low` to `high`, both in it.
    pub fn new(low: i64, high: i64) -> Self {
        Self { span: (low, high), zeros: 0, ones: 0 }.settled()
    }

    fn of(span: Span, zeros: u32, ones: u32) -> Self {
        Self { span, zeros, ones }.settled()
    }

    pub fn bits(zeros: u32, ones: u32) -> Self {
        Self::of(ANY, zeros, ones)
    }

    /// Up to `high`, without a sign.
    pub fn up_to(high: u32) -> Self {
        Self::new(0, high.into())
    }

    pub fn span(self) -> Span {
        self.span
    }

    /// The least and the greatest number, read without a sign.
    pub fn unsigned(self) -> (u32, u32) {
        let (low, high) = read_from(self.span, 0);
        (low as u32, high as u32)
    }

    /// The same, read with one.
    pub fn signed(self) -> (i32, i32) {
        let (low, high) = read_from(self.span, LEAST);
        (low as i32, high as i32)
    }

    pub fn is(self) -> Option<u32> {
        (self.span.0 == self.span.1).then_some(self.span.0 as u32)
    }

    /// Whether `x` is one of them.
    pub fn holds(self, x: u32) -> bool {
        let (low, high) = read_from(self.span, self.span.0);
        let x_from = low + (i64::from(x) - low).rem_euclid(ROUND);
        x_from <= high && x & self.zeros == 0 && !x & self.ones == 0
    }

    /// The bits that may be 1.
    pub fn may(self) -> u32 {
        !self.zeros
    }

    /// The bits that always are.
    pub fn must(self) -> u32 {
        self.ones
    }

    /// How many low bits are 0 in every run.
    pub fn low_zeros(self) -> u32 {
        self.zeros.trailing_ones()
    }

    pub fn has_zero(self) -> bool {
        self.ones == 0 && self.unsigned().0 == 0
    }

    pub fn full(self) -> bool {
        full(self.span)
    }

    /// What the ends say of the bits, and the bits of the ends. Where the two
    /// leave no number no run comes, and anything will do.
    fn settled(self) -> Self {
        let Self { span, mut zeros, mut ones } = self;
        if zeros & ones != 0 {
            return Self { span: middle(span), zeros: 0, ones: 0 };
        }
        let mut span = middle(span);
        for _ in 0..2 {
            // Every bit above the first one the two ends have apart.
            let (low, high) = read_from(span, 0);
            let (low, high) = (low as u32, high as u32);
            let same = !below(low ^ high);
            if (!low & same) & ones != 0 || low & same & zeros != 0 {
                return Self { span, zeros: 0, ones: 0 };
            }
            zeros |= !low & same;
            ones |= low & same;
            let sign = 1 << 31;
            let whole = (i64::from(ones), i64::from(!zeros));
            // With a sign its bit is worth the other way.
            let signed = |low: u32, high: u32| (i64::from(low as i32), i64::from(high as i32));
            let with_sign = if (zeros | ones) & sign == 0 { signed(ones | sign, !zeros & !sign) } else { signed(ones, !zeros) };
            let Some(new) = cut(span, whole).and_then(|span| cut(span, with_sign)) else {
                return Self { span, zeros: 0, ones: 0 };
            };
            // The low bits that are known say which numbers near an end there are.
            let known = (zeros | ones).trailing_ones().min(31);
            let step = 1i64 << known;
            let last = i64::from(ones) & (step - 1);
            let up = (new.0 + (last - new.0).rem_euclid(step), new.1 - (new.1 - last).rem_euclid(step));
            if up.0 > up.1 {
                return Self { span, zeros: 0, ones: 0 };
            }
            span = if full(new) { ANY } else { up };
        }
        if span.0 == span.1 { Self::exact(span.0 as u32) } else { Self { span: middle(span), zeros, ones } }
    }

    /// In both. Where nothing is, no run comes, and either will do.
    pub fn meet(self, other: Self) -> Self {
        let (zeros, ones) = (self.zeros | other.zeros, self.ones | other.ones);
        match cut(self.span, other.span) {
            Some(span) if zeros & ones == 0 => Self::of(span, zeros, ones),
            _ => self,
        }
    }

    /// In one of them.
    pub fn or_else(self, other: Self) -> Self {
        Self::of(either(self.span, other.span), self.zeros & other.zeros, self.ones & other.ones)
    }

    /// Without the one number `k`, where that is an end of it.
    pub fn but(self, k: Self) -> Self {
        let is = |end: i64| (end - k.span.0) % ROUND == 0;
        let (low, high) = self.span;
        match k.is() {
            Some(_) if low == high => self,
            // A whole turn begins behind any number.
            Some(_) if self.full() => Self::new(k.span.0 + 1, k.span.0 + ROUND - 1),
            Some(_) if is(low) => Self::of((low + 1, high), self.zeros, self.ones),
            Some(_) if is(high) => Self::of((low, high - 1), self.zeros, self.ones),
            _ => self,
        }
    }

    pub fn not(self) -> Self {
        Self::of((-1 - self.span.1, -1 - self.span.0), self.ones, self.zeros)
    }

    pub fn and(self, other: Self) -> Self {
        // All bits that may be there pass the mask.
        for (x, mask) in [(self, other), (other, self)] {
            if x.may() & !mask.ones == 0 {
                return x;
            }
        }
        let high = self.unsigned().1.min(other.unsigned().1);
        Self::of((0, high.into()), self.zeros | other.zeros, self.ones & other.ones)
    }

    pub fn or(self, other: Self) -> Self {
        for (x, more) in [(self, other), (other, self)] {
            if more.may() & !x.ones == 0 {
                return x;
            }
        }
        let (a, b) = (self.unsigned(), other.unsigned());
        let high = i64::from(a.1) + i64::from(b.1);
        let made = Self::of((a.0.max(b.0).into(), high.min(ROUND - 1)), self.zeros & other.zeros, self.ones | other.ones);
        // No bit is in both: it is their sum.
        if self.may() & other.may() == 0 { made.meet(self.plus(other)) } else { made }
    }

    pub fn xor(self, other: Self) -> Self {
        match (self.is(), other.is()) {
            (Some(u32::MAX), _) => return other.not(),
            (_, Some(u32::MAX)) => return self.not(),
            _ => {}
        }
        if self.may() & other.may() == 0 {
            return self.or(other);
        }
        let zeros = self.zeros & other.zeros | self.ones & other.ones;
        let ones = self.zeros & other.ones | self.ones & other.zeros;
        let high = i64::from(self.unsigned().1) + i64::from(other.unsigned().1);
        Self::of((0, high.min(ROUND - 1)), zeros, ones)
    }

    pub fn plus(self, other: Self) -> Self {
        let (zeros, ones) = summed(self, other, 0);
        Self::of((self.span.0 + other.span.0, self.span.1 + other.span.1), zeros, ones)
    }

    pub fn minus(self, other: Self) -> Self {
        // `a - b` is `a + !b + 1`.
        let turned = Self { span: other.span, zeros: other.ones, ones: other.zeros };
        let (zeros, ones) = summed(self, turned, 1);
        Self::of((self.span.0 - other.span.1, self.span.1 - other.span.0), zeros, ones)
    }

    pub fn times(self, other: Self) -> Self {
        // The low bits of a product hang on the low bits alone, and a 0 below
        // them in one makes one more of the other count.
        let known = |r: Self| (r.zeros | r.ones).trailing_ones();
        let (a, b) = (self.low_zeros().min(known(self)), other.low_zeros().min(known(other)));
        let count = (known(self) - a).min(known(other) - b).saturating_add(a + b).min(32);
        let mask = u32::MAX.checked_shr(32 - count).unwrap_or(0);
        let low = self.ones.wrapping_mul(other.ones) & mask;
        Self::of(times(self.span, other.span), !low & mask, low)
    }

    /// The high half of the product.
    pub fn times_high(self, other: Self, signed: bool) -> Self {
        let least = if signed { LEAST } else { 0 };
        let (a, b) = (read_from(self.span, least), read_from(other.span, least));
        let all = [a.0, a.1].into_iter().flat_map(|x| [b.0, b.1].map(|y| (i128::from(x) * i128::from(y) >> 32) as i64));
        let (low, high) = all.fold((i64::MAX, i64::MIN), |s, n| (s.0.min(n), s.1.max(n)));
        Self::new(low, high)
    }

    /// The low `bits` of it, 0 to 31.
    pub fn low(self, bits: u32) -> Self {
        self.and(Self::exact((1 << bits) - 1))
    }

    /// The low `bits` of it, 1 to 32, as a number with a sign.
    pub fn with_sign(self, bits: u32) -> Self {
        let half = 1i64 << (bits - 1);
        let (low, high) = read_from(self.span, LEAST);
        if low >= -half && high < half {
            return self;
        }
        let by = Self::exact(32 - bits);
        self.left(by).right_signed(by)
    }

    /// A count of a shift: its low five bits.
    fn count(self) -> (u32, u32) {
        self.low(5).unsigned()
    }

    pub fn left(self, by: Self) -> Self {
        let (few, many) = by.count();
        if few == many {
            return self.times(Self::exact(1 << few));
        }
        let made = times(self.span, (1 << few, 1 << many));
        let low = (self.low_zeros() + few).min(31);
        Self::of(made, (1 << low) - 1, 0)
    }

    pub fn right(self, by: Self) -> Self {
        let ((few, many), (low, high)) = (by.count(), self.unsigned());
        let made = Self::new((low >> many).into(), (high >> few).into());
        if few != many {
            return made;
        }
        made.meet(Self::bits(!(!self.zeros >> few), self.ones >> few))
    }

    pub fn right_signed(self, by: Self) -> Self {
        let ((few, many), (low, high)) = (by.count(), self.signed());
        let made = Self::new((low >> few).min(low >> many).into(), (high >> few).max(high >> many).into());
        if few != many {
            return made;
        }
        // The sign fills them, known or not.
        let moved = |bits: u32| (bits as i32 >> few) as u32;
        made.meet(Self::bits(moved(self.zeros), moved(self.ones)))
    }

    /// The smaller or the larger of two.
    pub fn pick(self, other: Self, larger: bool, signed: bool) -> Self {
        let least = if signed { LEAST } else { 0 };
        let (a, b) = (read_from(self.span, least), read_from(other.span, least));
        let (first, second) = if larger { (b, a) } else { (a, b) };
        if first.1 <= second.0 {
            return self;
        }
        if second.1 <= first.0 {
            return other;
        }
        let f = if larger { i64::max } else { i64::min };
        Self::of((f(a.0, b.0), f(a.1, b.1)), self.zeros & other.zeros, self.ones & other.ones)
    }

    /// Nobody divides by 0, and what comes of it is anything.
    pub fn over(self, by: Self, signed: bool) -> Self {
        let least = if signed { LEAST } else { 0 };
        let (a, b) = (read_from(self.span, least), read_from(by.span, least));
        if b.0 < 1 {
            return Self::ANY;
        }
        // Towards 0, so the order stays.
        let ends = [a.0 / b.0, a.0 / b.1, a.1 / b.0, a.1 / b.1];
        Self::new(ends.into_iter().min().unwrap_or(a.0), ends.into_iter().max().unwrap_or(a.1))
    }

    pub fn rest(self, by: Self, signed: bool) -> Self {
        let least = if signed { LEAST } else { 0 };
        let (a, b) = (read_from(self.span, least), read_from(by.span, least));
        if b.0 < 1 {
            return Self::ANY;
        }
        if a.0 >= 0 && a.1 < b.0 {
            return self;
        }
        // Less than the divisor, on the side of what is divided.
        let most = b.1 - 1;
        Self::new(a.0.max(-most).min(0), a.1.min(most).max(0))
    }

    pub fn size(self) -> Self {
        let (low, high) = read_from(self.span, LEAST);
        match (low >= 0, high <= 0) {
            (true, _) => self,
            (_, true) => Self::new(-high, -low),
            _ => Self::new(0, high.max(-low)),
        }
    }

    pub fn reversed(self) -> Self {
        Self::bits(self.zeros.reverse_bits(), self.ones.reverse_bits())
    }

    /// How many bits are 1.
    pub fn counted(self) -> Self {
        Self::new(self.ones.count_ones().into(), self.may().count_ones().into())
    }

    /// The lowest bit that is 1; -1 for none.
    pub fn lowest(self) -> Self {
        let least = if self.has_zero() { -1 } else { i64::from(self.may().trailing_zeros()) };
        Self::new(least, self.ones.trailing_zeros().min(31).into())
    }

    /// How many zeros stand above the highest bit that is 1; -1 for none.
    pub fn leading(self) -> Self {
        let (low, high) = self.unsigned();
        let least = if self.has_zero() { -1 } else { i64::from(high.leading_zeros()) };
        Self::new(least, low.leading_zeros().min(31).into())
    }
}

/// The bits of `a + b + carry` that every run has the same: a bit of a sum is
/// known where both bits and what is carried to it are.
fn summed(a: Range, b: Range, carry: u32) -> (u32, u32) {
    let most = a.may().wrapping_add(b.may()).wrapping_add(carry);
    let least = a.ones.wrapping_add(b.ones).wrapping_add(carry);
    let carried_zero = !(most ^ a.zeros ^ b.zeros);
    let carried_one = least ^ a.ones ^ b.ones;
    let known = (a.zeros | a.ones) & (b.zeros | b.ones) & (carried_zero | carried_one);
    (!most & known, least & known)
}

/// Every bit up to the highest one of `top`.
pub(super) fn below(top: u32) -> u32 {
    u32::MAX.checked_shr(top.leading_zeros()).unwrap_or(0)
}

pub(super) fn full(a: Span) -> bool {
    a.1 - a.0 >= ROUND - 1
}

/// The same numbers, round 0.
pub(super) fn middle(a: Span) -> Span {
    let low = (a.0 + ROUND / 2).rem_euclid(ROUND) - ROUND / 2;
    if full(a) { ANY } else { (low, low + (a.1 - a.0)) }
}

/// The same numbers from `least` on, where none of them goes round.
pub(super) fn read_from(a: Span, least: i64) -> Span {
    let low = least + (a.0 - least).rem_euclid(ROUND);
    let high = low + (a.1 - a.0);
    if high < least + ROUND { (low, high) } else { (least, least + ROUND - 1) }
}

/// What is in both, if anything is: of two pieces what lies between them too.
fn cut(a: Span, b: Span) -> Option<Span> {
    if full(a) || full(b) {
        return Some(if full(a) { b } else { a });
    }
    let same = (-3..=3).map(|n| (a.0.max(b.0 + n * ROUND), a.1.min(b.1 + n * ROUND)));
    same.filter(|s| s.0 <= s.1).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

/// What is in one of them.
pub(super) fn either(a: Span, b: Span) -> Span {
    let b = near(a, b);
    (a.0.min(b.0), a.1.max(b.1))
}

/// `b` told the way that is closest to `a`.
pub(super) fn near(a: Span, b: Span) -> Span {
    let ways = (-3..=3).map(|n| (b.0 + n * ROUND, b.1 + n * ROUND));
    ways.min_by_key(|b| a.1.max(b.1) - a.0.min(b.0)).unwrap_or(b)
}

pub(super) fn times(a: Span, b: Span) -> Span {
    let of = |x: i64, y: i64| x.checked_mul(y);
    let (Some(a0), Some(a1), Some(b0), Some(b1)) = (of(a.0, b.0), of(a.0, b.1), of(a.1, b.0), of(a.1, b.1)) else {
        return ANY;
    };
    let (low, high) = (a0.min(a1).min(b0).min(b1), a0.max(a1).max(b0).max(b1));
    // Too far off to be told round 0.
    if high.checked_sub(low).is_none_or(|far| far >= ROUND - 1) { ANY } else { middle((low, high)) }
}

#[cfg(test)]
#[path = "number_tests.rs"]
mod tests;
