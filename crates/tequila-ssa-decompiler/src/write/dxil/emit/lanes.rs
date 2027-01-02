//! What a lane asks of the others in its wave.

use super::Emit;
use crate::clean::{Op, Scalar, Scan};
use crate::write::dxil::format::{Attr, Bin, Pred, Ty, V};

impl Emit<'_> {
    /// The operation between lanes on operands of one component; `None` for one
    /// that has no rule.
    pub fn between_lanes(&mut self, op: Op, of: Scalar, to: Ty, args: &[V]) -> Option<V> {
        let o = &mut self.o;
        o.across = true;
        let (name, attr, code) = match op {
            Op::IsFirstLane => ("dx.op.waveIsFirstLane", Attr::NoUnwind, 110),
            Op::LaneIndex => ("dx.op.waveGetLaneIndex", Attr::ReadOnly, 111),
            Op::AnyLane => ("dx.op.waveAnyTrue", Attr::NoUnwind, 113),
            Op::LaneAt => (typed(&LANE_AT, of), Attr::NoUnwind, 117),
            Op::FirstLane => (typed(&FIRST_LANE, of), Attr::NoUnwind, 118),
            Op::CountLanes => ("dx.op.waveAllOp", Attr::NoUnwind, 135),
            Op::CountBelow => ("dx.op.wavePrefixOp", Attr::NoUnwind, 136),
            Op::LaneRuns => return Some(self.runs(args[0])),
            Op::Ballot(word) => return Some(self.ballot(args[0], word.into())),
            Op::Reduce(how) => return self.fold(how, false, of, to, args[0]),
            Op::ScanBelow(how) => return self.fold(how, true, of, to, args[0]),
            _ => return None,
        };
        Some(o.op(name, to, attr, code, args))
    }

    /// Word `word` of the lanes that run here and have `on`.
    fn ballot(&mut self, on: V, word: u32) -> V {
        let o = &mut self.o;
        let four = o.m.named_struct("dx.types.fouri32", vec![o.t.i32; 4]);
        let mask = o.op("dx.op.waveActiveBallot", four, Attr::NoUnwind, 116, &[on]);
        o.m.extract(mask, word)
    }

    /// The bit of lane `lane` in the mask of the lanes that run here.
    fn runs(&mut self, lane: V) -> V {
        let here = self.o.m.bool(true);
        let mut word = self.ballot(here, 0);
        let [zero, one, last, half] = [0, 1, 31, 32].map(|k| self.o.m.i32(k));
        if self.p.wave > 32 {
            let high = self.ballot(here, 1);
            let low = self.o.m.cmp(Pred::IUlt, lane, half);
            word = self.o.m.select(low, word, high);
        }
        let m = &mut *self.o.m;
        let count = m.bin(Bin::And, lane, last);
        let bit = m.bin(Bin::Shl, one, count);
        let bit = m.bin(Bin::And, word, bit);
        m.cmp(Pred::Ne, bit, zero)
    }

    /// All running lanes together, or those with a lower number. DXIL has only
    /// the sum of the lanes below.
    fn fold(&mut self, how: Scan, below: bool, of: Scalar, to: Ty, x: V) -> Option<V> {
        const SIGNED: u8 = 0;
        const UNSIGNED: u8 = 1;
        let bits = match how {
            Scan::And => Some(0),
            Scan::Or => Some(1),
            Scan::Xor => Some(2),
            _ => None,
        };
        let o = &mut self.o;
        if let Some(how) = bits {
            let how = o.m.i8(how);
            return (!below).then(|| o.op(typed(&FOLD_BITS, of), to, Attr::NoUnwind, 120, &[x, how]));
        }
        let (how, sign) = match how {
            Scan::IntAdd => (0, UNSIGNED),
            Scan::UnsignedMin => (2, UNSIGNED),
            Scan::UnsignedMax => (3, UNSIGNED),
            Scan::FloatMin | Scan::SignedMin => (2, SIGNED),
            Scan::FloatMax | Scan::SignedMax => (3, SIGNED),
            _ => (0, SIGNED),
        };
        if below && how != 0 {
            return None;
        }
        let args = [x, o.m.i8(how), o.m.i8(sign)];
        let (name, code) = if below { (typed(&SUM_BELOW, of), 121) } else { (typed(&FOLD, of), 119) };
        Some(o.op(name, to, Attr::NoUnwind, code, &args))
    }
}

/// The functions of one operation: on bool, 16 and 32 bits, floats of both.
macro_rules! by_type {
    ($name:literal) => {
        [
            concat!("dx.op.", $name, ".i1"),
            concat!("dx.op.", $name, ".i16"),
            concat!("dx.op.", $name, ".i32"),
            concat!("dx.op.", $name, ".f16"),
            concat!("dx.op.", $name, ".f32"),
        ]
    };
}

const LANE_AT: [&str; 5] = by_type!("waveReadLaneAt");
const FIRST_LANE: [&str; 5] = by_type!("waveReadLaneFirst");
const FOLD: [&str; 5] = by_type!("waveActiveOp");
const FOLD_BITS: [&str; 5] = by_type!("waveActiveBit");
const SUM_BELOW: [&str; 5] = by_type!("wavePrefixOp");

fn typed(names: &[&'static str; 5], of: Scalar) -> &'static str {
    names[match of {
        Scalar::Bool => 0,
        Scalar::U16 | Scalar::I16 => 1,
        Scalar::U32 | Scalar::I32 => 2,
        Scalar::F16 => 3,
        Scalar::F32 => 4,
    }]
}
