//! Differences across the quad: the console subtracts one lane's value from
//! its neighbour's.

use crate::clean::{Clean, Op, Stmt, Ty, Value};

pub(super) fn slopes(p: &mut Clean) -> bool {
    let lines: Vec<Value> =
        p.bodies.iter().flatten().filter_map(|s| if let Stmt::Let(v) = *s { Some(v) } else { None }).collect();
    let mut changed = false;
    for v in lines {
        if let Some((op, of)) = slope(p, v) {
            let d = &mut p.values[v.0 as usize];
            d.op = op;
            d.args = [of, Value::NONE, Value::NONE, Value::NONE];
            changed = true;
        }
    }
    changed
}

fn slope(p: &Clean, v: Value) -> Option<(Op, Value)> {
    let d = p.def(v);
    if d.op != Op::FloatAdd || d.ty != Ty::F32 {
        return None;
    }
    let quad = |v: Value| match p.def(v).op {
        Op::QuadSwizzle(lanes) => Some((lanes, p.def(v).args[0])),
        _ => None,
    };
    let less = |v: Value| if p.def(v).op == Op::FloatNeg { quad(p.def(v).args[0]) } else { None };
    let [a, b, ..] = d.args;
    let (high, low) = quad(a).zip(less(b)).or_else(|| quad(b).zip(less(a)))?;
    // Two bits per lane, lane 0 lowest: whose value each lane takes.
    let op = match (high.0, low.0) {
        (0x55, 0x00) => Op::CoarseDx,
        (0xAA, 0x00) => Op::CoarseDy,
        (0xF5, 0xA0) => Op::FineDx,
        (0xEE, 0x44) => Op::FineDy,
        _ => return None,
    };
    (high.1 == low.1).then_some((op, high.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Build;
    use crate::clean::{Input, Scalar};

    #[test]
    fn a_neighbour_less_this_lane_is_a_slope() {
        for (high, low, want) in [(0x55, 0, Op::CoarseDx), (0xEE, 0x44, Op::FineDy), (0x55, 0xAA, Op::FloatAdd)] {
            let mut b = Build::new([8, 8, 1]);
            let x = b.input(Input::GroupIndex, Ty::U32);
            let x = b.make(Op::Bits, Ty::one(Scalar::F32), &[x]);
            let (h, l) = (b.make(Op::QuadSwizzle(high), Ty::F32, &[x]), b.make(Op::QuadSwizzle(low), Ty::F32, &[x]));
            let l = b.make(Op::FloatNeg, Ty::F32, &[l]);
            let v = b.make(Op::FloatAdd, Ty::F32, &[l, h]);
            let mut p = b.finish();
            assert_eq!(slopes(&mut p), want != Op::FloatAdd);
            assert_eq!(p.def(v).op, want);
        }
    }
}
