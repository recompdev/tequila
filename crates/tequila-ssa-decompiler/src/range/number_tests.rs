use super::*;
use crate::build::Build;
use crate::clean::{Input, Op, Scalar, Ty};
use crate::compute::compute;
use crate::range::made::{Ask, Ends, made};
use crate::clean::{Clean, Value};

/// Numbers at the edges: of 2^32, of the sign, of 24 bits, of 16, and of one.
const EDGES: [u32; 25] = [
    0, 1, 2, 3, 5, 7, 8, 31, 32, 33, 0xFF, 0x7FFF, 0x8000, 0xFFFF, 0x1_0000, 0x7F_FFFF, 0x80_0000, 0xFF_FFFF, 0x100_0000, 0x7FFF_FFFE,
    0x7FFF_FFFF, 0x8000_0000, 0x8000_0001, 0xFFFF_FFFE, u32::MAX,
];

struct Chance(u64);

impl Chance {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        (self.0 >> 33) as u32
    }

    fn word(&mut self) -> u32 {
        let k = EDGES[self.next() as usize % EDGES.len()];
        match self.next() % 4 {
            0 => k.wrapping_add(self.next() % 9).wrapping_sub(4),
            1 => (self.next() << 1 ^ self.next()) >> (self.next() % 32),
            _ => k,
        }
    }

    /// Some numbers and a range that has them all: a piece of the circle, some
    /// bits they have the same, or both.
    fn numbers(&mut self) -> (Range, Vec<u32>) {
        let first = self.word();
        let far = [0, 1, 3, 8, 40, 0xFFFF, 0x7FFF_FFFF, u32::MAX][self.next() as usize % 8];
        let same = [0, 0, 3, 0xF, 0x8000_0000, 0xFFFF_0000, 0xFF00_00F0][self.next() as usize % 7];
        let mut all = vec![first];
        for n in 0..6 {
            let x = first.wrapping_add(if n == 0 { far } else { (u64::from(self.next() << 1) * u64::from(far) >> 32) as u32 });
            let x = x & !same | first & same;
            if x.wrapping_sub(first) <= far {
                all.push(x);
            }
        }
        let span = (i64::from(first), i64::from(first) + i64::from(far));
        let bits = Range::bits(!first & same, first & same);
        (if full(span) { bits } else { Range::new(span.0, span.1).meet(bits) }, all)
    }
}

fn holds(r: Range, x: u32) -> bool {
    let ends = (r.unsigned().0..=r.unsigned().1).contains(&x) && (r.signed().0..=r.signed().1).contains(&(x as i32));
    ends && r.holds(x)
}

/// The operands of one operation, and nothing else.
struct Given<'a> {
    p: &'a Clean,
    of: Vec<(Value, Range)>,
}

impl<'a> Ask<'a> for Given<'a> {
    fn program(&self) -> &'a Clean {
        self.p
    }

    fn whole(&mut self, v: Value) -> Range {
        self.of.iter().find(|o| o.0 == v).expect("an operand").1
    }

    fn real(&mut self, _: Value) -> Option<Ends> {
        None
    }
}

/// Every operation on whole numbers, on ranges of all kinds: what it makes of
/// numbers out of its operands' ranges is in the range it is said to have.
#[test]
fn no_operation_leaves_its_range() {
    let mut chance = Chance(1);
    let (mut asked, mut said) = (0, 0);
    let sixteen = |op| {
        matches!(
            op,
            Op::And | Op::Or | Op::Xor | Op::Not | Op::IntAdd | Op::IntSub | Op::IntMul | Op::ShiftLeft | Op::ShiftRight | Op::ShiftRightSigned
                | Op::UnsignedMin | Op::UnsignedMax | Op::SignedMin | Op::SignedMax | Op::Select
        )
    };
    let all = Op::plain().chain([Op::Half(0), Op::Half(1)]);
    for op in all.filter(|&op| op.pure() && op.arity().is_some_and(|n| n > 0)) {
        for half in [false, true].into_iter().filter(|&half| !half || sixteen(op)) {
            let (of, to) = match op {
                Op::Half(_) => (Scalar::U32, Scalar::U16),
                Op::PackHalves => (Scalar::U16, Scalar::U32),
                _ if half => (Scalar::U16, Scalar::U16),
                _ => (Scalar::U32, Scalar::U32),
            };
            let info = op.info();
            let whole = |k: &crate::clean::Kind| k.takes(of, to, of);
            if !info.takes[usize::from(op == Op::Select)..].iter().all(whole) || !info.gives.takes(to, to, of) || op == Op::Bits {
                continue;
            }
            let mut b = Build::new([1; 3]);
            let args: Vec<Value> = (0..op.arity().unwrap())
                .map(|n| {
                    let ty = if op == Op::Select && n == 0 { Ty::BOOL } else { Ty::one(of) };
                    b.input(Input::RootConstant { slot: 0, word: n as u8 }, ty)
                })
                .collect();
            let v = b.make(op, Ty::one(to), &args);
            let p = b.finish();
            for _ in 0..6_000 {
                let mut operands: Vec<(Range, Vec<u32>)> = args.iter().map(|_| chance.numbers()).collect();
                if op == Op::Select {
                    operands[0] = (Range::ANY, vec![0, 1]);
                }
                if of.bits() == 16 {
                    for (range, numbers) in &mut operands[usize::from(op == Op::Select)..] {
                        *range = range.low(16);
                        numbers.iter_mut().for_each(|x| *x &= 0xFFFF);
                    }
                }
                let mut ask = Given { p: &p, of: args.iter().copied().zip(operands.iter().map(|o| o.0)).collect() };
                let range = made(&mut ask, v);
                asked += 1;
                said += usize::from(!range.full());
                for _ in 0..8 {
                    let given: Vec<u32> = operands.iter().map(|o| o.1[chance.next() as usize % o.1.len()]).collect();
                    // Nobody divides by zero.
                    if let Some(x) = compute(op, if op == Op::Select { Scalar::Bool } else { of }, to, &given) {
                        assert!(holds(range, x), "{op:?} {given:x?} is {x:#x}, not in {range:x?}, of {:x?}", ask.of);
                    }
                }
            }
        }
    }
    assert!(3 * said > asked, "{said} of {asked}");
}

/// What is in both and in one, and without a number at an end.
#[test]
fn ranges_put_together_keep_their_numbers() {
    let mut chance = Chance(2);
    for _ in 0..200_000 {
        let ((a, xs), (b, ys)) = (chance.numbers(), chance.numbers());
        for &x in &xs {
            assert!(holds(a, x), "{x:#x} {a:x?}");
            assert!(holds(a.or_else(b), x) && holds(b.or_else(a), x), "{x:#x} {a:x?} {b:x?}");
            let k = [ys[0], a.unsigned().0, a.unsigned().1, a.signed().0 as u32][chance.next() as usize % 4];
            assert!(x == k || holds(a.but(Range::exact(k)), x), "{x:#x} {k:#x} {a:x?}");
            if holds(b, x) {
                assert!(holds(a.meet(b), x) && holds(b.meet(a), x), "{x:#x} {a:x?} {b:x?}");
            }
        }
    }
}

/// The edges by name: the wrap, the sign, shifts of 32, and a divisor that may
/// be 0.
#[test]
fn the_edges_are_told() {
    let of = Range::new;
    let [zero, one, any] = [Range::exact(0), Range::exact(1), Range::ANY];
    // -1 to 5: one piece, without a sign it is anything.
    let round = of(-1, 5);
    assert_eq!((round.signed(), round.unsigned()), ((-1, 5), (0, u32::MAX)));
    assert_eq!(round.plus(one).unsigned(), (0, 6));
    assert_eq!(zero.minus(one).unsigned(), (u32::MAX, u32::MAX));
    // The sum of two numbers with a sign may turn it.
    assert_eq!(of(0, i32::MAX.into()).plus(one).unsigned(), (1, 1 << 31));
    assert_eq!(of(0, i32::MAX.into()).plus(one).signed(), (i32::MIN, i32::MAX));
    assert_eq!(Range::exact(1 << 31).size().unsigned(), (1 << 31, 1 << 31));
    // A count of 32 is one of 0.
    assert_eq!(one.left(Range::exact(32)), one);
    assert_eq!(one.left(of(31, 32)).unsigned(), (1, 1 << 31));
    assert_eq!(of(0, 0xFF).right(of(4, 36)).unsigned(), (0, 0xFF));
    assert!(any.over(of(0, 7), false).full() && any.rest(of(0, 7), false).full());
    assert_eq!(any.over(of(16, 31), false).unsigned(), (0, u32::MAX / 16));
    assert_eq!(any.rest(of(1, 7), true).signed(), (-6, 6));
    assert_eq!(any.and(Range::exact(!3)).low_zeros(), 2);
    assert_eq!(any.and(Range::exact(!3)).unsigned().1, u32::MAX - 3);
    // The bits that are known say where the ends are.
    assert_eq!(of(5, 14).meet(Range::bits(3, 0)).unsigned(), (8, 12));
    assert_eq!(any.but(zero).unsigned(), (1, u32::MAX));
    assert_eq!(Range::bits(!8, 0).but(zero).is(), Some(8));
    assert_eq!((zero.lowest().signed(), any.lowest().signed()), ((-1, 31), (-1, 31)));
}
