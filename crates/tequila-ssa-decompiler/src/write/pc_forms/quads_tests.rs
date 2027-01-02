use super::*;
use crate::build::{Build, bytes, whole};
use crate::clean::check::check;
use crate::clean::*;
use crate::run::{Memory, run as execute};

const OPS: [Op; 4] = [Op::CoarseDx, Op::CoarseDy, Op::FineDx, Op::FineDy];

/// Every lane writes its four differences of `n * n`; if `some`, two of three.
fn program(threads: u32, some: bool) -> Clean {
    let mut b = Build::new([threads, 1, 1]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    let n = b.input(Input::GroupIndex, Ty::U32);
    let [sixteen, thirds, limit] = [16, 0x5555_5556, 0xAAAA_AAAA].map(|k| b.u32(k));
    let to = b.make(Op::IntMul, Ty::U32, &[n, sixteen]);
    let lines = |b: &mut Build| {
        let square = b.make(Op::IntMul, Ty::U32, &[n, n]);
        let x = b.make(Op::UnsignedToFloat, Ty::F32, &[square]);
        for (k, op) in (0..).zip(OPS) {
            let v = b.make(op, Ty::F32, &[x]);
            b.store(whole(out), bytes(to, 4 * k), v);
        }
    };
    if some {
        let part = b.make(Op::IntMul, Ty::U32, &[n, thirds]);
        let on = b.less(part, limit);
        b.choose(on, lines, |_| {});
    } else {
        lines(&mut b);
    }
    b.finish()
}

#[test]
fn a_difference_is_taken_between_the_lanes_of_a_quad() {
    for (threads, some) in [(64, false), (64, true), (6, false)] {
        let mut p = program(threads, some);
        let new = || Memory { buffers: vec![vec![7; 4 * threads as usize]], ..Memory::default() };
        let (mut a, mut b) = (new(), new());
        execute(&p, [1; 3], &mut a).unwrap();
        assert!(run(&mut p));
        check(&p).unwrap();
        assert!(p.values.iter().all(|d| ends(d.op).is_none()));
        execute(&p, [1; 3], &mut b).unwrap();
        assert_eq!(a, b, "{threads} threads, some: {some}");
        let asks = p.values.iter().any(|d| d.op == Op::LaneRuns);
        assert_eq!(asks, some || threads % 4 != 0);
    }
}
