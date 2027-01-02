//! The place of a pixel in its quad, where its program takes it from the number
//! of its lane.
//!
//! A pattern over the quad, `(lane + frame) & 3`, counts on the console's order
//! of lanes ([`only_the_quad`]). D3D12 does not promise that order. It promises
//! which pixel each index of `QuadReadLaneAt` names, 0 upper left, 1 upper right,
//! 2 lower left, 3 lower right, and that the read is good for helper lanes too:
//! the index under which a lane finds its own number is its place.
//!
//! The parity of `SV_Position` would be shorter, but it is no promise either: the
//! grid of the quads may start anywhere, and a coarse pixel of 2x2 has the same
//! parity as its neighbours. Sources: the wave intrinsics of the HLSL compiler's
//! wiki, "Quad-Wide Shuffle Operations"; the specification of variable rate
//! shading, "Positioning of the Coarse Pixel Grid".

use super::wave::only_the_quad;
use crate::clean::{Clean, Compare, Def, Op, Scalar, Stage, Stmt, Ty, Value};
use crate::write::dxil::Options;

pub(super) fn run(p: &mut Clean, options: &Options) -> bool {
    let asks = |s: &Stmt| matches!(*s, Stmt::Let(v) if p.def(v).op == Op::LaneIndex);
    if options.quads_in_line
        || !matches!(p.stage, Stage::Pixel { .. })
        || !p.bodies.iter().flatten().any(asks)
        || !only_the_quad(p)
    {
        return false;
    }
    let numbers: Vec<usize> = (0..p.values.len()).filter(|&v| p.values[v].op == Op::LaneIndex).collect();
    let mut lines = Vec::new();
    // In front of everything: all four lanes are there, and none was killed.
    let mut make = |p: &mut Clean, op: Op, ty: Ty, from: &[Value]| {
        let mut args = [Value::NONE; 4];
        args[..from.len()].copy_from_slice(from);
        let v = p.add(Def { op, ty, args, uniform: false, precise: false, place: u32::MAX });
        lines.push(Stmt::Let(v));
        v
    };
    let constant = |p: &mut Clean, k: u32| {
        p.add(Def { op: Op::Constant(k), ty: Ty::one(Scalar::U32), args: [Value::NONE; 4], uniform: true, precise: false, place: u32::MAX })
    };
    let me = make(p, Op::LaneIndex, Ty::U32, &[]);
    let mut at = constant(p, 0);
    for k in 1..4 {
        let there = make(p, Op::QuadSwizzle(k * 0b01_01_01_01), Ty::U32, &[me]);
        let mine = make(p, Op::Compare(Compare::IntEq), Ty::BOOL, &[there, me]);
        let k = constant(p, k.into());
        at = make(p, Op::Select, Ty::U32, &[mine, k, at]);
    }
    for v in numbers {
        let d = &mut p.values[v];
        (d.op, d.args[0]) = (Op::Bits, at);
    }
    // A read of the quad needs its helper lanes.
    p.helpers = true;
    p.bodies[p.main.0 as usize].splice(0..0, lines);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clean::check;
    use crate::run::{Memory, Shaded, shade};
    use crate::write::dxil::stage_tests::stages;
    use crate::write::dxil::tests::OPTIONS;

    const ANY: Options = Options { quads_in_line: false, ..OPTIONS };

    fn count(p: &Clean, op: fn(Op) -> bool) -> usize {
        p.bodies.iter().flatten().filter(|s| matches!(s, Stmt::Let(v) if op(p.def(*v).op))).count()
    }

    #[test]
    fn a_place_in_the_quad_is_asked_of_the_quad() {
        let before = stages::place_in_quad();
        let mut after = before.clone();
        assert!(run(&mut after, &ANY));
        check::check(&after).unwrap();
        // One number to compare, and the reads of the other three places.
        assert_eq!(count(&after, |op| op == Op::LaneIndex), 1);
        assert_eq!(count(&after, |op| matches!(op, Op::QuadSwizzle(0x55 | 0xAA | 0xFF))), 3);
        let made = [&before, &after].map(|p| {
            let inputs = p.interface.inputs.iter().map(|_| vec![[0; 4]; 4]).collect();
            let given = Shaded { live: vec![true, false, true, true], inputs, ..Shaded::default() };
            shade(p, 4, given, &mut Memory::default()).unwrap().outputs
        });
        assert_eq!(made[0], made[1]);
    }

    #[test]
    fn a_card_whose_quads_stand_in_line_and_a_program_without_a_number_stay() {
        let p = stages::place_in_quad();
        for (mut p, options) in [(p, &OPTIONS), (stages::killed(), &ANY)] {
            let before = format!("{p:?}");
            assert!(!run(&mut p, options));
            assert_eq!(format!("{p:?}"), before);
        }
    }

    /// The number itself is no place: it is left for `wave` to refuse or name.
    #[test]
    fn a_number_that_is_asked_for_whole_stays() {
        let mut p = stages::pixel(vec![], vec![stages::target(0, Ty::U32)], |b| {
            let me = b.make(Op::LaneIndex, Ty::U32, &[]);
            b.write(Op::Output(0), &[me]);
        });
        assert!(!run(&mut p, &ANY));
    }
}
