use super::*;
use crate::build::{Build, bytes, entry, whole};
use crate::clean::check::check;
use crate::clean::{Class, Compare, Input, Shape};
use crate::run::{Memory, run as execute};
use crate::swizzles;

fn asks(p: &Clean) -> bool {
    p.values.iter().any(|d| d.op == Op::LaneRuns)
}

#[test]
fn a_pattern_reads_the_lane_it_names() {
    for (threads, wave) in [(64, 64), (64, 32), (128, 64), (40, 64), (6, 64)] {
        for some in [false, true] {
            let before = swizzles::program(threads, wave, some);
            let mut after = before.clone();
            // A partner that skips the reads made the value before them.
            assert_eq!(super::super::early(&mut after), some);
            assert!(run(&mut after));
            check(&after).unwrap();
            assert!(!after.values.iter().any(|d| gone(&after, d)));
            // Asked where a lane may be off: in an arm, or never started.
            assert_eq!(asks(&after), some || threads % 32 != 0);
            let new = || Memory { buffers: vec![vec![7; threads as usize * swizzles::PATTERNS.len()]], ..Memory::default() };
            let (mut a, mut b) = (new(), new());
            execute(&before, [1; 3], &mut a).unwrap();
            execute(&after, [1; 3], &mut b).unwrap();
            assert_eq!(a, b);
        }
    }
}

/// Of a partner that never made the value there is nothing to read: the lane
/// goes on with its own, not with a 0 that darkens what is smoothed.
#[test]
fn a_partner_without_the_value_leaves_the_own() {
    let side = Op::QuadSwizzle(0b10_11_00_01);
    let mut b = Build::new([4, 1, 1]);
    let out = b.resource(Class::Write, Shape::Bytes, entry(0));
    let n = b.input(Input::GroupIndex, Ty::U32);
    let four = b.u32(4);
    let at = b.make(Op::IntMul, Ty::U32, &[n, four]);
    let zero = b.u32(0);
    let on = b.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[n, zero]);
    b.choose(
        on,
        |b| {
            let made = b.make(Op::Not, Ty::U32, &[n]);
            let v = b.make(side, Ty::U32, &[made]);
            b.store(whole(out), bytes(at, 0), v);
        },
        |_| {},
    );
    let before = b.finish();
    let mut after = before.clone();
    super::super::early(&mut after);
    assert!(run(&mut after));
    check(&after).unwrap();
    for p in [before, after] {
        let mut memory = Memory { buffers: vec![vec![7; 4]], ..Memory::default() };
        execute(&p, [1; 3], &mut memory).unwrap();
        assert_eq!(memory.buffers[0], [7, !1, !3, !2]);
    }
}

#[test]
fn a_quad_pattern_is_made_of_bits_where_it_can_be() {
    for pairs in 0..=u8::MAX {
        let Some(Pattern { keep, or, xor }) = by_bits(pairs) else { continue };
        for lane in 0..64 {
            let partner = lane & !3 | u32::from(pairs) >> (2 * (lane & 3)) & 3;
            assert_eq!((lane & keep | or) ^ xor, partner, "{pairs:#010b}, lane {lane}");
        }
    }
    // Four answers for each of two bits.
    assert_eq!((0..=u8::MAX).filter(|&pairs| by_bits(pairs).is_some()).count(), 16);
}

/// A number that may be past the wave is asked whether it is: the bit of the mask
/// alone is another lane's then. One that cannot be costs nothing.
#[test]
fn a_lane_past_the_wave_does_not_run() {
    let program = |last: Option<u32>| {
        let mut b = Build::new([64, 1, 1]);
        let out = b.resource(Class::Write, Shape::Bytes, entry(0));
        let n = b.input(Input::GroupIndex, Ty::U32);
        let (four, five) = (b.u32(4), b.u32(5));
        let at = b.make(Op::IntMul, Ty::U32, &[n, four]);
        let mut lane = b.make(Op::IntMul, Ty::U32, &[n, five]);
        if let Some(last) = last {
            let last = b.u32(last);
            lane = b.make(Op::And, Ty::U32, &[lane, last]);
        }
        let data = b.make(Op::Not, Ty::U32, &[n]);
        let v = b.make(Op::LaneAt, Ty::U32, &[data, lane]);
        b.store(whole(out), bytes(at, 0), v);
        b.finish()
    };
    for (last, asked) in [(None, 1), (Some(127), 1), (Some(63), 0)] {
        let before = program(last);
        let mut after = before.clone();
        assert!(run(&mut after));
        check(&after).unwrap();
        assert!(asks(&after));
        let bounds = after.values.iter().filter(|d| d.op == Op::Compare(Compare::UnsignedLt)).count();
        assert_eq!(bounds, asked, "{last:?}");
        let [a, b] = [&before, &after].map(|p| {
            let mut memory = Memory { buffers: vec![vec![7; 64]], ..Memory::default() };
            execute(p, [1; 3], &mut memory).unwrap();
            memory
        });
        assert_eq!(a, b);
        assert_eq!(a.buffers[0][13], if last == Some(63) { !1 } else { 0 });
    }
}
