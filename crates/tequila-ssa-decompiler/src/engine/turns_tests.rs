//! No program reaches a card with a loop that may go on for ever: on the way
//! the host takes, each stage and each driver gets the limit of turns.

#[allow(dead_code, reason = "shared with the tests that draw")]
#[path = "../../tests/common/stages.rs"]
mod stages;

use super::super::*;
use crate::build::{Build, begin, bytes, whole};
use crate::clean::*;

/// What a loop's end is known by.
#[derive(Debug, Clone, Copy)]
enum End {
    Never,
    /// A word of memory, read again in each turn.
    Word,
    /// A count, up to a number out of memory.
    Count,
}

/// `p` with a loop in front that adds to memory in each turn.
fn with_loop(p: Clean, end: End) -> Clean {
    let mut b = Build::new([1; 3]);
    let lines = p.bodies[0].clone();
    b.p = p;
    let [out, list] = [(Class::Write, 8), (Class::Read, 9)].map(|(class, slot)| b.resource(class, Shape::Bytes, Bound::Root { slot }));
    let (zero, one) = (b.u32(0), b.u32(1));
    let bound = b.load(whole(list), bytes(None, 0), Ty::U32);
    let n = b.join(zero);
    b.turns(|b, name| {
        let k = b.read(n);
        let more = match end {
            End::Never => None,
            End::Word => {
                let word = b.load(whole(list), bytes(None, 4), Ty::U32);
                Some(b.less(word, one))
            }
            End::Count => Some(b.less(k, bound)),
        };
        if let Some(more) = more {
            b.choose(more, |_| {}, |b| b.line(Stmt::Break(name)));
        }
        let made = b.atomic(whole(out), bytes(None, 0), Atomic::Add, one, None);
        b.line(Stmt::Do(made));
        let next = b.make(Op::IntAdd, Ty::U32, &[k, one]);
        b.line(Stmt::Set(n, next));
    });
    for line in lines {
        b.line(line);
    }
    b.finish()
}

fn cards() -> [Card; 3] {
    [Driver::Amd, Driver::Radv, Driver::Other].map(|driver| Card { driver, lanes: (32, 64), fused_by_name: false, last_view: None, points_cut: false, savings: Savings::ALL })
}

/// The most turns of each loop of `p` as it is written for `card`.
fn turns(p: &Clean, card: Card) -> Vec<u32> {
    let mut writer = Writer::default();
    own(p.clone(), card, &mut writer).unwrap();
    writer.turns().expect("each loop has an end or a limit")
}

#[test]
fn every_stage_of_every_driver_gets_the_limit() {
    let all = [begin().0.finish(), stages::vertex(), stages::geometry(), stages::mesh(), stages::inputs()];
    for (p, end) in all.iter().flat_map(|p| [End::Word, End::Count].map(|end| (p, end))) {
        let p = with_loop(p.clone(), end);
        let most = if matches!(p.stage, Stage::Compute { .. }) { 1 << 16 } else { 1 << 12 };
        for card in cards() {
            let turns = turns(&p, card);
            // `turns` counts the first and the last look at the bound too.
            assert!(!turns.is_empty() && turns.iter().all(|&n| n <= most + 2), "{:?} {end:?} {card:?}: {turns:?}", p.stage);
        }
    }
}

/// A limit would hide what we read wrong.
#[test]
fn no_stage_is_written_with_a_loop_that_nothing_leaves() {
    for p in [begin().0.finish(), stages::vertex(), stages::geometry(), stages::mesh(), stages::inputs()] {
        for card in cards() {
            let stopped = own(with_loop(p.clone(), End::Never), card, &mut Writer::default()).unwrap_err();
            assert!(stopped.why.contains("a loop with neither an end nor a limit"), "{stopped:?}");
        }
    }
}

/// The walk of a ray has no limit of ours: it ends with the triangles of the
/// scene. A loop in front of it in the same program has one.
#[test]
fn a_ray_walk_ends_with_its_scene_and_no_other_loop_does() {
    let walk = crate::queries::program(true, None, false);
    for card in cards() {
        assert_eq!(turns(&walk, card), [u32::MAX]);
        let both = turns(&with_loop(walk.clone(), End::Word), card);
        assert!(both.len() == 2 && both[0] <= (1 << 16) + 2 && both[1] == u32::MAX, "{card:?}: {both:?}");
    }
}
