// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! What the lanes of a wave ask each other, put together of its two halves.

use super::make::{HALVES, Make, On};
use super::HALF;
use crate::clean::{Compare, Def, Op, Scalar, Scan, Ty, Value};

impl Make<'_> {
    /// What `d` gives in each half, on a line both run where `on` says.
    pub(super) fn across(&mut self, d: &Def, on: On) -> Result<[Value; 2], String> {
        let args = |m: &mut Self, k: usize| m.of(d.args[k]);
        Ok(match d.op {
            Op::LaneIndex => {
                let me = self.make(Op::LaneIndex, d.ty, &[]);
                [me, self.u32(Op::IntAdd, me, HALF)]
            }
            Op::AnyLane => {
                let of = args(self, 0);
                let [a, b] = HALVES.map(|h| self.both(on[h], of[h]));
                let some = if a == b { a } else { self.bool(Op::BoolOr, &[a, b]) };
                [self.bool(Op::AnyLane, &[some]); 2]
            }
            Op::CountLanes => {
                let of = args(self, 0);
                let [a, b] = HALVES.map(|h| {
                    let of = self.both(on[h], of[h]);
                    self.make(Op::CountLanes, d.ty, &[of])
                });
                [self.make(Op::IntAdd, d.ty, &[a, b]); 2]
            }
            Op::CountBelow => {
                let of = args(self, 0);
                let of = HALVES.map(|h| self.both(on[h], of[h]));
                let [a, b] = of.map(|of| self.make(Op::CountBelow, d.ty, &[of]));
                let first = self.make(Op::CountLanes, d.ty, &[of[0]]);
                [a, self.make(Op::IntAdd, d.ty, &[first, b])]
            }
            Op::Ballot(word) => {
                let half = usize::from(word);
                let of = args(self, 0)[half];
                let of = self.both(on[half], of);
                [self.make(Op::Ballot(0), d.ty, &[of]); 2]
            }
            Op::IsFirstLane => {
                let Some(a) = on[0] else {
                    let none = self.constant(Scalar::Bool, 0);
                    return Ok([self.bool(Op::IsFirstLane, &[]), none]);
                };
                let some = self.bool(Op::AnyLane, &[a]);
                let no = self.bool(Op::BoolNot, &[some]);
                let zero = self.word(0);
                let first = on.map(|on| {
                    let on = self.whether(on);
                    let below = self.make(Op::CountBelow, Ty::U32, &[on]);
                    let none = self.bool(Op::Compare(Compare::IntEq), &[below, zero]);
                    self.bool(Op::BoolAnd, &[on, none])
                });
                [first[0], self.bool(Op::BoolAnd, &[no, first[1]])]
            }
            Op::FirstLane => {
                let [a, b] = args(self, 0);
                if a == b {
                    return Ok([a; 2]);
                }
                let Some(on_a) = on[0] else {
                    return Ok([self.make(Op::FirstLane, d.ty, &[a]); 2]);
                };
                let low = self.bool(Op::AnyLane, &[on_a]);
                let on_b = self.whether(on[1]);
                let [from_a, from_b] = [on_a, on_b].map(|on| self.make(Op::Ballot(0), Ty::U32, &[on]));
                let lanes = self.select(low, from_a, from_b);
                let lane = self.make(Op::LowestBit, Ty::U32, &[lanes]);
                let of = self.select(low, a, b);
                [self.make(Op::LaneAt, d.ty, &[of, lane]); 2]
            }
            Op::LaneRuns => {
                let lane = args(self, 0);
                let runs = self.running(on);
                self.each(lane, |m, lane| m.runs(runs, lane))
            }
            Op::LaneAt => {
                let (of, lane) = (args(self, 0), args(self, 1));
                let runs = self.running(on);
                let zero = self.constant(d.ty.scalar, 0);
                self.each(lane, |m, lane| {
                    let on = m.runs(runs, lane);
                    let within = m.u32(Op::And, lane, HALF - 1);
                    let found = if of[0] == of[1] {
                        m.make(Op::LaneAt, d.ty, &[of[0], within])
                    } else {
                        let [a, b] = of.map(|of| m.make(Op::LaneAt, d.ty, &[of, within]));
                        let high = m.in_high(lane);
                        m.make(Op::Select, d.ty, &[high, b, a])
                    };
                    m.make(Op::Select, d.ty, &[on, found, zero])
                })
            }
            Op::Reduce(how) => {
                let of = self.or_nothing(d, how, on);
                let of = self.make(fold(how), d.ty, &of);
                [self.make(d.op, d.ty, &[of]); 2]
            }
            Op::ScanBelow(how) => {
                let of = self.or_nothing(d, how, on);
                let [a, b] = of.map(|of| self.make(d.op, d.ty, &[of]));
                let first = self.make(Op::Reduce(how), d.ty, &[of[0]]);
                [a, self.make(fold(how), d.ty, &[first, b])]
            }
            op => return Err(format!("{} in a wave of two halves", op.info().name)),
        })
    }

    /// One answer where the halves ask one question.
    fn each(&mut self, of: [Value; 2], mut f: impl FnMut(&mut Self, Value) -> Value) -> [Value; 2] {
        let a = f(self, of[0]);
        [a, if of[0] == of[1] { a } else { f(self, of[1]) }]
    }

    /// The operand in each half, and what changes no fold where it is off.
    fn or_nothing(&mut self, d: &Def, how: Scan, on: On) -> [Value; 2] {
        let of = self.of(d.args[0]);
        let nothing = self.constant(d.ty.scalar, nothing(how, d.ty.scalar));
        HALVES.map(|h| match on[h] {
            None => of[h],
            Some(on) => self.make(Op::Select, d.ty, &[on, of[h], nothing]),
        })
    }

    /// The lanes that run the line, a word for each half.
    fn running(&mut self, on: On) -> [Value; 2] {
        on.map(|on| {
            let on = self.whether(on);
            self.make(Op::Ballot(0), Ty::U32, &[on])
        })
    }

    fn in_high(&mut self, lane: Value) -> Value {
        let high = self.u32(Op::And, lane, HALF);
        let zero = self.word(0);
        self.bool(Op::Compare(Compare::IntNe), &[high, zero])
    }

    /// Whether the console's lane `lane` is among them.
    fn runs(&mut self, [a, b]: [Value; 2], lane: Value) -> Value {
        let high = self.in_high(lane);
        let word = self.select(high, b, a);
        let bit = self.make(Op::ShiftRight, Ty::U32, &[word, lane]);
        let bit = self.u32(Op::And, bit, 1);
        let zero = self.word(0);
        let set = self.bool(Op::Compare(Compare::IntNe), &[bit, zero]);
        let all = self.word(2 * HALF);
        let there = self.bool(Op::Compare(Compare::UnsignedLt), &[lane, all]);
        self.bool(Op::BoolAnd, &[there, set])
    }
}

pub(super) fn fold(how: Scan) -> Op {
    match how {
        Scan::FloatAdd => Op::FloatAdd,
        Scan::FloatMin => Op::FloatMin,
        Scan::FloatMax => Op::FloatMax,
        Scan::IntAdd => Op::IntAdd,
        Scan::UnsignedMin => Op::UnsignedMin,
        Scan::UnsignedMax => Op::UnsignedMax,
        Scan::SignedMin => Op::SignedMin,
        Scan::SignedMax => Op::SignedMax,
        Scan::And => Op::And,
        Scan::Or => Op::Or,
        Scan::Xor => Op::Xor,
    }
}

/// The bits of the number that changes nothing of a fold.
pub(super) fn nothing(how: Scan, of: Scalar) -> u32 {
    let short = of.bits() == 16;
    let by_size = |word: u32, half: u32| if short { half } else { word };
    match how {
        // Of a sum, -0: +0 would make a sum of -0 another one.
        Scan::FloatAdd => by_size(0x8000_0000, 0x8000),
        Scan::FloatMin => by_size(0x7F80_0000, 0x7C00),
        Scan::FloatMax => by_size(0xFF80_0000, 0xFC00),
        Scan::IntAdd | Scan::UnsignedMax | Scan::Or | Scan::Xor => 0,
        Scan::UnsignedMin | Scan::And => by_size(!0, 0xFFFF),
        Scan::SignedMin => by_size(0x7FFF_FFFF, 0x7FFF),
        Scan::SignedMax => by_size(0x8000_0000, 0x8000),
    }
}
