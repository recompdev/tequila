//! Division of whole numbers, which the console has no line for: by a number
//! of the run through a reciprocal that is corrected twice, by a constant
//! through the high half of a product. One of signed numbers divides them
//! without their signs and puts the sign on afterwards.

use crate::clean::{Clean, Compare, Op, Stmt, Ty, Value};
use crate::edit::{Edit, each_line};
use crate::range::top;

pub(super) fn division(p: &mut Clean) -> bool {
    each_line(p, |e, line| {
        let &mut Stmt::Let(v) = line else { return false };
        let made = corrected(e.p, v).or_else(|| by_constant(e.p, v)).or_else(|| signed(e.p, v)).or_else(|| rest(e.p, v));
        let Some(made) = made else { return false };
        let (op, x, by) = made;
        let by = match by {
            By::Value(n) => n,
            By::Constant(n) => e.constant(e.p.ty(v).scalar, n),
        };
        put(e, v, op, x, by);
        true
    })
}

fn put(e: &mut Edit, v: Value, op: Op, x: Value, by: Value) {
    let def = e.def(op, e.p.ty(v), &[x, by], v);
    e.p.values[v.0 as usize] = def;
}

enum By {
    Value(Value),
    Constant(u32),
}

/// The operands of `v` where it is `op`.
fn args(p: &Clean, v: Value, op: Op) -> Option<[Value; 2]> {
    let d = p.def(v);
    (d.op == op).then_some([d.args[0], d.args[1]])
}

/// The other operand of `v = op(x, ?)`, in either order.
fn other(p: &Clean, v: Value, op: Op, x: Value) -> Option<Value> {
    let [a, b] = args(p, v, op)?;
    if a == x { Some(b) } else { (b == x).then_some(a) }
}

/// The operand beside the constant `k`, in either order.
fn beside(p: &Clean, v: Value, op: Op, k: u32) -> Option<Value> {
    let [a, b] = args(p, v, op)?;
    if p.constant(b) == Some(k) { Some(a) } else { (p.constant(a) == Some(k)).then_some(b) }
}

/// `x / n` or `x % n` where `v` is the second correction of a guess.
fn corrected(p: &Clean, v: Value) -> Option<(Op, Value, By)> {
    let (q, r) = (step(p, v, true), step(p, v, false));
    let (x, n, op) = match (q, r) {
        (Some((one, over, n)), _) => {
            // `over` is what is left after the first step.
            let (q, first, m) = step(p, one, true)?;
            let (left, again, k) = step(p, over, false)?;
            ((m == n && k == n && first == left && again == left).then(|| guess(p, q, left, n))??, n, Op::UnsignedDiv)
        }
        (_, Some((one, over, n))) => {
            let (left, first, m) = step(p, one, false)?;
            if one != over || m != n || first != left {
                return None;
            }
            let [_, product] = args(p, left, Op::IntSub)?;
            let q = other(p, product, Op::IntMul, n)?;
            (guess(p, q, left, n)?, n, Op::UnsignedRem)
        }
        _ => return None,
    };
    Some((op, x, By::Value(n)))
}

/// `left >= n ? q + 1 : q`, or `left >= n ? q - n : q`: `q`, `left` and `n`.
fn step(p: &Clean, v: Value, counts: bool) -> Option<(Value, Value, Value)> {
    let d = p.def(v);
    let [when, more, q, _] = d.args;
    if d.op != Op::Select {
        return None;
    }
    let [n, left] = args(p, when, Op::Compare(Compare::UnsignedLe))?;
    let right = if counts {
        beside(p, more, Op::IntAdd, 1) == Some(q)
    } else {
        args(p, more, Op::IntSub) == Some([q, n])
    };
    right.then_some((q, left, n))
}

/// Whether `q` is the first guess of `x / n` and `left` is `x - q * n`: `x`.
fn guess(p: &Clean, q: Value, left: Value, n: Value) -> Option<Value> {
    let [x, product] = args(p, left, Op::IntSub)?;
    if other(p, product, Op::IntMul, n)? != q {
        return None;
    }
    let near = other(p, q, Op::UnsignedMulHigh, x)?;
    // One step of Newton on the reciprocal in 32 bits.
    let [a, b] = args(p, near, Op::IntAdd)?;
    let (first, error) = if p.def(a).op == Op::FloatToUnsigned { (a, b) } else { (b, a) };
    let wrong = other(p, error, Op::UnsignedMulHigh, first)?;
    let minus = other(p, wrong, Op::IntMul, first)?;
    let scaled = p.def(first).args[0];
    let d = p.def(scaled);
    if p.def(first).op != Op::FloatToUnsigned || !matches!(d.op, Op::FloatMul | Op::FloatMulZero) {
        return None;
    }
    // The largest float below 2^32.
    let one = beside(p, scaled, d.op, 0x4F7F_FFFE)?;
    let one = p.def(one);
    let reciprocal = matches!(one.op, Op::ReciprocalInteger | Op::Reciprocal);
    (reciprocal && is_minus(p, minus, n) && is_real(p, one.args[0], n)).then_some(x)
}

/// Whether `v` is `-n`, each made in its own way: `!m` and `m + 1`, or `6 - 6 * m`
/// and `6 * m - 6`.
fn is_minus(p: &Clean, v: Value, n: Value) -> bool {
    let mut sum = Sum::default();
    sum.add(p, v, 1, SUM) && sum.add(p, n, 1, SUM) && sum.one == 0 && sum.terms.iter().all(|t| t.1 == 0)
}

/// How many operations a sum is followed back.
const SUM: u32 = 4;

/// Products with constants, and a constant, modulo 2^32.
#[derive(Default)]
struct Sum {
    /// A value, the bits of it that count, and the factor.
    terms: Vec<((Value, u32), u32)>,
    one: u32,
}

impl Sum {
    /// Adds `v * by`; whether there was room for it.
    fn add(&mut self, p: &Clean, v: Value, by: u32, depth: u32) -> bool {
        let d = p.def(v);
        let [a, b, c, _] = d.args;
        let known = |v: Value| p.constant(v);
        if let Some(k) = known(v) {
            self.one = self.one.wrapping_add(k.wrapping_mul(by));
            return true;
        }
        if let Some(depth) = depth.checked_sub(1).filter(|_| d.ty == Ty::U32) {
            let short = |v: Value| top(p, v) < 1 << 24;
            match d.op {
                Op::IntAdd => return self.add(p, a, by, depth) && self.add(p, b, by, depth),
                Op::IntSub => return self.add(p, a, by, depth) && self.add(p, b, by.wrapping_neg(), depth),
                Op::Not => {
                    self.one = self.one.wrapping_sub(by);
                    return self.add(p, a, by.wrapping_neg(), depth);
                }
                Op::ShiftLeft if let Some(k) = known(b) => return self.add(p, a, by << (k & 31), depth),
                Op::IntMul | Op::UnsignedMul24 if d.op == Op::IntMul || short(a) && short(b) => match (known(a), known(b)) {
                    (_, Some(k)) => return self.add(p, a, by.wrapping_mul(k), depth),
                    (Some(k), _) => return self.add(p, b, by.wrapping_mul(k), depth),
                    _ => {}
                },
                _ => {}
            }
        }
        let of = match d.op {
            Op::And if let Some(mask) = known(b) => (a, mask),
            Op::And if let Some(mask) = known(a) => (b, mask),
            Op::UnsignedField if known(b) == Some(0) && known(c).is_some_and(|c| c < 32) => (a, (1 << known(c).unwrap_or(0)) - 1),
            _ => (v, u32::MAX),
        };
        match self.terms.iter_mut().find(|t| t.0 == of) {
            Some(t) => t.1 = t.1.wrapping_add(by),
            None => self.terms.push((of, by)),
        }
        self.terms.len() <= 4
    }
}

/// Whether the float `v` is the whole number `n`.
fn is_real(p: &Clean, v: Value, n: Value) -> bool {
    let d = p.def(v);
    let low = |mask: u32| beside(p, d.args[0], Op::And, mask) == Some(n) && top(p, n) <= mask;
    match d.op {
        Op::UnsignedToFloat => d.args[0] == n || low(0xFF) || low(0xFFFF),
        Op::ByteToFloat(0) => d.args[0] == n && top(p, n) <= 0xFF,
        _ => false,
    }
}

/// `x * m >> 32 + s` where `m` is `2^(32 + s) / d` rounded up, near enough for
/// every `x`.
fn by_constant(p: &Clean, v: Value) -> Option<(Op, Value, By)> {
    let d = p.def(v);
    if d.op == Op::IntAdd {
        // A signed one adds 1 where the product is negative.
        for (a, b) in [(d.args[0], d.args[1]), (d.args[1], d.args[0])] {
            let Some([h, k]) = args(p, b, Op::ShiftRight) else { continue };
            let (high, s) = match args(p, a, Op::ShiftRightSigned) {
                Some([h, s]) => (h, p.constant(s)?),
                None => (a, 0),
            };
            if p.constant(k) != Some(31) || h != high && h != a {
                continue;
            }
            let (x, m) = product(p, high, Op::SignedMulHigh)?;
            if m >> 31 == 0 {
                return divisor(m, s, 1 << (s + 1)).map(|n| (Op::SignedDiv, x, By::Constant(n)));
            }
        }
        return None;
    }
    let (high, s) = match args(p, v, Op::ShiftRight) {
        Some([h, s]) => (h, p.constant(s).filter(|&s| s < 32)?),
        None => (v, 0),
    };
    let (mut x, m) = product(p, high, Op::UnsignedMulHigh)?;
    let mut n = divisor(m, s, 1 << s)?;
    // An even divisor is halved first.
    if let Some([y, k]) = args(p, x, Op::ShiftRight)
        && let Some(k) = p.constant(k)
        && let Some(whole) = n.checked_mul(1u32.checked_shl(k)?)
    {
        (x, n) = (y, whole);
    }
    Some((Op::UnsignedDiv, x, By::Constant(n)))
}

fn product(p: &Clean, v: Value, op: Op) -> Option<(Value, u32)> {
    let [a, b] = args(p, v, op)?;
    p.constant(b).map(|m| (a, m)).or_else(|| p.constant(a).map(|m| (b, m)))
}

/// The number `m` divides by in `x * m >> 32 + s`, where the error may be up
/// to `most`.
fn divisor(m: u32, s: u32, most: u64) -> Option<u32> {
    let whole = 1u128 << (32 + s);
    let n = whole / u128::from(m.max(1)) + 1;
    [n - 1, n].into_iter().find_map(|n| {
        let over = (u128::from(m) * n).checked_sub(whole)?;
        (n > 2 && !n.is_power_of_two() && over > 0 && over <= u128::from(most)).then(|| u32::try_from(n).ok())?
    })
}

/// `(q ^ s) - s` where `q` is the quotient of the numbers without their signs
/// and `s` is all ones where one of the two is negative; for what is left `s`
/// is the sign of the first.
fn signed(p: &Clean, v: Value) -> Option<(Op, Value, By)> {
    let [turned, s] = args(p, v, Op::IntSub)?;
    let q = other(p, turned, Op::Xor, s)?;
    let d = p.def(q);
    let op = match d.op {
        Op::UnsignedDiv => Op::SignedDiv,
        Op::UnsignedRem => Op::SignedRem,
        _ => return None,
    };
    let ((x, of_x), (n, of_n)) = (size(p, d.args[0])?, size(p, d.args[1])?);
    let right = match (of_x, of_n) {
        (Some(a), _) if op == Op::SignedRem => s == a,
        (Some(a), Some(b)) => other(p, s, Op::Xor, a) == Some(b),
        (one, two) => one.or(two) == Some(s) && (op == Op::SignedDiv || one.is_some()),
    };
    right.then_some((op, x, By::Value(n)))
}

/// `(x + s) ^ s` with `s = x >> 31`: `x` and `s`. A constant that is not
/// negative is its own size and has no `s`.
fn size(p: &Clean, v: Value) -> Option<(Value, Option<Value>)> {
    if p.constant(v).is_some_and(|k| k >> 31 == 0) {
        return Some((v, None));
    }
    let [a, b] = args(p, v, Op::Xor)?;
    [(a, b), (b, a)].into_iter().find_map(|(sum, s)| {
        let [x, k] = args(p, s, Op::ShiftRightSigned)?;
        (p.constant(k) == Some(31) && other(p, sum, Op::IntAdd, x) == Some(s)).then_some((x, Some(s)))
    })
}

/// `x - x / n * n`.
fn rest(p: &Clean, v: Value) -> Option<(Op, Value, By)> {
    let [x, whole] = args(p, v, Op::IntSub)?;
    let [a, b] = args(p, whole, Op::IntMul)?;
    for (q, n) in [(a, b), (b, a)] {
        for (div, rem) in [(Op::UnsignedDiv, Op::UnsignedRem), (Op::SignedDiv, Op::SignedRem)] {
            let same = |m: Value| m == n || p.constant(m).is_some() && p.constant(m) == p.constant(n);
            if args(p, q, div).is_some_and(|[y, m]| y == x && same(m)) {
                return Some((rem, x, By::Value(n)));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Build;
    use crate::clean::{Input, check, text};
    use crate::run::{Memory, run};

    /// A division of signed numbers as the console does it; `sign` picks the
    /// one that is put on from those of the first, of the second and of both.
    fn by_hand(op: Op, sign: usize) -> (Clean, Value, [Value; 2]) {
        let mut b = Build::new([64, 1, 1]);
        let [x, n] = [Input::GroupIndex, Input::DispatchThread(0)].map(|i| b.input(i, Ty::U32));
        let last = b.u32(31);
        let [a, c] = [x, n].map(|v| b.make(Op::ShiftRightSigned, Ty::U32, &[v, last]));
        let sizes = [(x, a), (n, c)].map(|(v, s)| {
            let sum = b.make(Op::IntAdd, Ty::U32, &[s, v]);
            b.make(Op::Xor, Ty::U32, &[s, sum])
        });
        let both = b.make(Op::Xor, Ty::U32, &[a, c]);
        let q = b.make(op, Ty::U32, &sizes);
        let s = [a, c, both][sign];
        let turned = b.make(Op::Xor, Ty::U32, &[s, q]);
        let v = b.make(Op::IntSub, Ty::U32, &[turned, s]);
        (b.finish(), v, [x, n])
    }

    #[test]
    fn a_division_with_its_signs_is_one_of_signed_numbers() {
        for (op, sign, made) in [
            (Op::UnsignedDiv, 2, Some(Op::SignedDiv)),
            (Op::UnsignedRem, 0, Some(Op::SignedRem)),
            // The sign of something else is not a division's.
            (Op::UnsignedDiv, 0, None),
            (Op::UnsignedDiv, 1, None),
            (Op::UnsignedRem, 1, None),
            (Op::UnsignedRem, 2, None),
        ] {
            let (mut p, v, [x, n]) = by_hand(op, sign);
            division(&mut p);
            let d = p.def(v);
            match made {
                Some(made) => assert_eq!((d.op, d.args[0], d.args[1]), (made, x, n)),
                None => assert_eq!(d.op, Op::IntSub),
            }
        }
    }

    /// What the lines compute is the division, for both signs of both.
    #[test]
    fn the_lines_of_a_signed_division_give_it() {
        let sign = |x: i32| (x >> 31) as u32;
        let size = |x: i32| (x as u32).wrapping_add(sign(x)) ^ sign(x);
        for x in [0, 1, 7, 8, -1, -7, -8, 1000, i32::MAX, -i32::MAX, i32::MIN] {
            for n in [1, 2, 7, -1, -2, -7, i32::MAX, i32::MIN] {
                let (s, q, r) = (sign(x) ^ sign(n), size(x) / size(n), size(x) % size(n));
                assert_eq!((q ^ s).wrapping_sub(s) as i32, x.wrapping_div(n), "{x} / {n}");
                assert_eq!((r ^ sign(x)).wrapping_sub(sign(x)) as i32, x.wrapping_rem(n), "{x} % {n}");
            }
        }
    }

    #[test]
    fn a_factor_tells_its_divisor() {
        // 2^33 / 3, 2^35 / 10 and 2^33 / 9 rounded up.
        assert_eq!(divisor(0xAAAA_AAAB, 1, 2), Some(3));
        assert_eq!(divisor(0xCCCC_CCCD, 3, 8), Some(10));
        assert_eq!(divisor(0x38E3_8E39, 1, 4), Some(9));
        // Too far off for the largest numbers, and no division at all.
        assert_eq!(divisor(0xAAAA_AAAD, 1, 2), None);
        assert_eq!(divisor(0x8000_0000, 0, 1), None);
    }

    #[test]
    fn a_divisor_found_is_right_for_every_edge() {
        for s in 0..6 {
            for n in 3u32..2000 {
                let m = ((1u64 << (32 + s)) / u64::from(n) + 1) as u32;
                let fits = (1u64 << (32 + s)) / u64::from(n) < u64::from(u32::MAX);
                if fits && divisor(m, s, 1 << s) == Some(n) {
                    for x in [0, 1, n - 1, n, n + 1, u32::MAX / n * n - 1, u32::MAX / n * n, u32::MAX - 1, u32::MAX] {
                        assert_eq!(((u64::from(x) * u64::from(m)) >> (32 + s)) as u32, x / n, "{x} / {n}");
                    }
                }
            }
        }
    }

    /// Whether the division is seen in a program that makes the divisor, its
    /// negative and its float by these lines, from the number `%2`; its quotients
    /// and rests are the same before and after for each of `numbers`.
    fn seen(made: &str, numbers: &[u32]) -> bool {
        let store = |to: &str, v: &str| format!("do Access({{ on: {{ resource: r0 }}, at: Bytes(at {to}), what: Store {{ mask: 1, data: {v} }} }}) : u32\n");
        let body = format!(
            "program {{ stage: Compute {{ threads: [64, 1, 1] }}, wave: 64 }}
            r0 = {{ class: Write, shape: Bytes, element: None, channels: 0, bound: Root {{ slot: 0 }} }}
            %0 = Input(GroupIndex) : u32
            {{ %1 = IntMul %0 68174085u : u32
            %3 = ShiftLeft %0 2u : u32
            %4 = IntAdd %3 256u : u32
            %2 = Access({{ on: {{ resource: r0 }}, at: Bytes(0), what: Load {{ mask: 1 }} }}) : u32
            {made}
            %20 = ReciprocalInteger %12 : f32
            %21 = FloatMulZero 4294966800.0f %20 : f32
            %22 = FloatToUnsigned %21 : u32
            %23 = IntMul %11 %22 : u32
            %24 = UnsignedMulHigh %22 %23 : u32
            %25 = IntAdd %22 %24 : u32
            %26 = UnsignedMulHigh %1 %25 : u32
            %27 = IntMul %26 %10 : u32
            %28 = IntSub %1 %27 : u32
            %29 = Compare(UnsignedLe) %10 %28 : bool
            %30 = IntAdd 1u %26 : u32
            %31 = Select %29 %30 %26 : u32
            %32 = IntSub %28 %10 : u32
            %33 = Select %29 %32 %28 : u32
            %34 = Compare(UnsignedLe) %10 %33 : bool
            %35 = IntAdd 1u %31 : u32
            %36 = Select %34 %35 %31 : u32
            %37 = IntSub %33 %10 : u32
            %38 = Select %34 %37 %33 : u32
            {}{} }}",
            store("%3", "%36"),
            store("%4", "%38"),
        );
        let before = text::parse(&body).unwrap();
        check::check(&before).unwrap();
        let mut after = before.clone();
        let changed = division(&mut after);
        check::check(&after).unwrap();
        for &n in numbers {
            let [a, b] = [&before, &after].map(|p| {
                let mut memory = Memory { buffers: vec![vec![n; 128]], ..Memory::default() };
                run(p, [1; 3], &mut memory).unwrap();
                memory.buffers.remove(0)
            });
            assert_eq!(a, b, "{n:#x}");
        }
        let has = |op: Op| after.values.iter().any(|d| d.op == op);
        assert_eq!((has(Op::UnsignedDiv), has(Op::UnsignedRem)), (changed, changed));
        changed
    }

    /// The compiler makes the negative of a divisor from what the divisor is made
    /// of, and the float from its low byte where it has no more.
    #[test]
    fn a_divisor_and_its_negative_may_be_made_apart() {
        let all = [0, 1, 2, 5, 126, 127, 128, 255, 0x1234_5678, u32::MAX];
        let plain = "%10 = Or %2 1u : u32 %11 = IntSub 0u %10 : u32 %12 = UnsignedToFloat %10 : f32";
        assert!(seen(plain, &all));
        let byte = "%5 = And %2 127u : u32 %10 = IntAdd %5 1u : u32 %11 = Not %5 : u32 %12 = ByteToFloat(0) %10 : f32";
        assert!(seen(byte, &all));
        let product = "%5 = And 255u %2 : u32 %6 = UnsignedField %2 0u 8u : u32 %7 = UnsignedMul24 6u %6 : u32
            %8 = UnsignedMul24 %5 6u : u32 %10 = IntAdd %8 4294967290u : u32 %11 = IntSub 6u %7 : u32
            %12 = UnsignedToFloat %10 : f32";
        assert!(seen(product, &[0, 2, 3, 5, 126, 127, 128, 255, 0x1234_5678, u32::MAX]));
    }

    #[test]
    fn another_number_is_no_divisor() {
        // Not the negative, and a byte of a number that has more.
        let other = "%5 = And %2 127u : u32 %10 = IntAdd %5 1u : u32 %11 = Not %2 : u32 %12 = ByteToFloat(0) %10 : f32";
        assert!(!seen(other, &[1]));
        let more = "%5 = And %2 255u : u32 %10 = IntAdd %5 1u : u32 %11 = Not %5 : u32 %12 = ByteToFloat(0) %10 : f32";
        assert!(!seen(more, &[1]));
        let twice = "%5 = And %2 127u : u32 %10 = IntAdd %5 1u : u32 %11 = Not %5 : u32 %6 = ShiftLeft %10 1u : u32 %12 = UnsignedToFloat %6 : f32";
        assert!(!seen(twice, &[1]));
    }
}
