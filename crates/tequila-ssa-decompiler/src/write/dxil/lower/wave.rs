//! How many lanes the host's wave must have.
//!
//! A program that says nothing gets the size the driver likes. Its lanes can
//! tell the console's size from another in three ways: an operation between
//! lanes; group memory without a barrier, where one wave is the whole group;
//! a lane that reads what another one stored, because the console runs a store
//! for all lanes before it runs the next line.

use super::super::Options;
use crate::clean::{Body, Class, Clean, Lanes, Level, Op, Sampling, Stage, Stmt, Value, What, each_line};

/// The size to name, `None` to leave it to the driver. An error names what no
/// wave of the card can do.
pub(super) fn size(p: &Clean, options: &Options) -> Result<Option<u8>, String> {
    let Some(threads) = p.stage.threads() else { return unnamed(p, options) };
    let group = threads.iter().product::<u32>();
    let one_wave = group <= u32::from(p.wave) && p.group_bytes > 0;
    // In a group of 32 threads no lane is in the upper half.
    let in_order = p.wave == 64 && group > 32 && reads_a_store(p, p.main, &mut Written::default(), true);
    let waves = options.waves;
    if matches!(p.stage, Stage::Mesh { .. }) {
        if u32::from(waves.least) < group.min(p.wave.into()) && (one_wave || in_order) {
            return Err(format!("a mesh whose threads count on one wave of {} lanes", p.wave));
        }
        return unnamed(p, options);
    }
    if p.looks_across() || one_wave || in_order {
        if !(waves.least..=waves.most).contains(&p.wave) {
            return Err(format!("waves of {} lanes on a card of {} to {}", p.wave, waves.least, waves.most));
        }
        return Ok(Some(p.wave));
    }
    // Its quad is made of lanes by number, and its threads are then numbered
    // by the lanes (`threads`). That is right in waves of any size, but only
    // with the size named may that pass take a group for one wave.
    let named = asks_its_quad(p) && (waves.least..=waves.most).contains(&p.wave);
    Ok((named || p.wave == 32 && waves.name_32).then_some(p.wave))
}

/// Whether a compute program takes a difference or a level from its quad: the
/// passes `levels` and `quads` make reads of lanes of it.
fn asks_its_quad(p: &Clean) -> bool {
    let from_quad = |how: &Sampling| matches!(how.level, Level::Implicit | Level::Bias(_));
    p.values.iter().any(|d| match d.op {
        Op::Access(a) => p.access(a).sampling().is_some_and(from_quad),
        op => op.lanes() == Some(Lanes::Quad),
    })
}

/// D3D12 names no wave of a pixel, vertex or mesh program: the driver chooses.
/// What such a program asks of all lanes that run a line holds for any size, and
/// so does the place of a pixel in its quad; the number of a lane does not.
fn unnamed(p: &Clean, options: &Options) -> Result<Option<u8>, String> {
    let waves = options.waves;
    let numbers = |op: Op| match op {
        // Another lane of the same four: every wave has whole ones.
        Op::LaneSwizzle { and, or, xor } => and & 0x1C != 0x1C || or > 3 || xor > 3,
        Op::LaneIndex => !(matches!(p.stage, Stage::Pixel { .. }) && only_the_quad(p)),
        op => matches!(op, Op::LaneRuns | Op::LaneAt | Op::Ballot(_)),
    };
    let mut asked = false;
    each_line(p, p.main, &mut |s| asked |= matches!(s, Stmt::Let(v) if numbers(p.def(v).op)));
    if (waves.least, waves.most) != (p.wave, p.wave) && asked {
        return Err(format!("the number of a lane in a stage whose wave of {} lanes nobody can name", p.wave));
    }
    Ok(None)
}

/// Whether the lines take of the lane's number its two lowest bits alone. The
/// quads of a console wave stand one behind another, upper left, upper right,
/// lower left, lower right: those bits are the pixel's place in its quad, which
/// `quad_place` gives where the card numbers its lanes otherwise.
pub(super) fn only_the_quad(p: &Clean) -> bool {
    // For each value, how many of its low bits some line asks for.
    let mut asked = vec![0; p.values.len()];
    let mut more = true;
    while more {
        more = false;
        let mut ask = |v: Value, bits: u32| {
            let old = &mut asked[v.0 as usize];
            more |= *old < bits;
            *old = bits.max(*old);
            *old
        };
        each_line(p, p.main, &mut |s| match s {
            Stmt::Let(v) | Stmt::Do(v) => {
                let d = p.def(v);
                let of = ask(v, 0);
                let k = |n: usize| p.constant(d.args[n]);
                let below = match d.op {
                    op if op.pure() && of == 0 => 0,
                    Op::IntAdd | Op::IntSub | Op::IntMul | Op::Or | Op::Xor | Op::Not | Op::ShiftLeft => of,
                    Op::And => [k(0), k(1)].into_iter().flatten().fold(of, |of, k| of.min(32 - k.leading_zeros())),
                    Op::ShiftRight => k(1).map_or(32, |k| (of + (k & 31)).min(32)),
                    Op::UnsignedField => k(1).zip(k(2)).map_or(32, |(at, n)| ((at & 31) + of.min(n & 31)).min(32)),
                    _ => 32,
                };
                // The count of a shift is asked for whole.
                let shifts = matches!(d.op, Op::ShiftLeft | Op::ShiftRight | Op::UnsignedField);
                let mut n = 0;
                p.each_arg(v, |a| {
                    ask(a, if shifts && n > 0 && below > 0 { 32 } else { below });
                    n += 1;
                });
            }
            Stmt::Set(_, v) | Stmt::If { when: v, .. } => {
                ask(v, 32);
            }
            _ => {}
        });
    }
    p.values.iter().zip(&asked).all(|(d, &bits)| d.op != Op::LaneIndex || bits <= 2)
}

/// What some lane may have done since the group last met.
#[derive(Default, Clone, Copy)]
struct Written {
    store: bool,
    atomic: bool,
}

/// Whether some line reads a view that a line before it wrote, with no meeting
/// of the group between them. Two views may show the same bytes, so any
/// written view counts for any other. `all`: every lane of the group comes by
/// this body.
fn reads_a_store(p: &Clean, b: Body, w: &mut Written, all: bool) -> bool {
    for &line in p.body(b) {
        match line {
            Stmt::Let(v) | Stmt::Do(v) => match p.def(v).op {
                Op::GroupBarrier { meets: true } if all => *w = Written::default(),
                Op::Access(a) => {
                    let a = p.access(a);
                    let writes = |on: crate::clean::Binding| p.resources[on.resource.0 as usize].class == Class::Write;
                    if !a.on.is_some_and(writes) {
                        continue;
                    }
                    match a.what {
                        What::Store { .. } => w.store = true,
                        What::Atomic { .. } if w.store => return true,
                        What::Atomic { .. } => w.atomic = true,
                        What::Size { .. } => {}
                        _ if w.store || w.atomic => return true,
                        _ => {}
                    }
                }
                _ => {}
            },
            Stmt::If { then, other, .. } => {
                let mut o = *w;
                if reads_a_store(p, then, w, false) || reads_a_store(p, other, &mut o, false) {
                    return true;
                }
                *w = Written { store: w.store || o.store, atomic: w.atomic || o.atomic };
            }
            // Twice: a turn reads what the one before it wrote.
            Stmt::Loop { body, .. } => {
                if (0..2).any(|_| reads_a_store(p, body, w, false)) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Build, bytes, whole};
    use crate::clean::*;
    use crate::write::dxil::Waves;

    const CARD: Waves = crate::write::dxil::tests::OPTIONS.waves;

    fn named(p: &Clean, waves: Waves) -> Result<Option<u8>, String> {
        size(p, &Options { waves, ..crate::write::dxil::tests::OPTIONS })
    }

    /// A store by its own number, then a read by another, `meet` between them.
    fn neighbour(threads: [u32; 3], meet: bool) -> Clean {
        let mut b = Build::new(threads);
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
        let n = b.input(Input::GroupIndex, Ty::U32);
        let four = b.u32(4);
        let own = b.make(Op::IntMul, Ty::U32, &[n, four]);
        b.store(whole(out), bytes(own, 0), n);
        if meet {
            b.effect(Op::GroupBarrier { meets: true });
        }
        b.load(whole(out), bytes(own, 4), Ty::U32);
        b.finish()
    }

    #[test]
    fn a_wave_is_named_where_a_lane_can_tell() {
        assert_eq!(named(&neighbour([64, 1, 1], false), CARD), Ok(Some(64)));
        assert_eq!(named(&neighbour([64, 1, 1], true), CARD), Ok(None));
        assert_eq!(named(&neighbour([32, 1, 1], false), CARD), Ok(None));
        let mut p = neighbour([64, 1, 1], true);
        p.group_bytes = 4;
        assert_eq!(named(&p, CARD), Ok(Some(64)));
        let mut p = neighbour([128, 1, 1], true);
        p.group_bytes = 4;
        assert_eq!(named(&p, CARD), Ok(None));
        p.wave = 32;
        assert_eq!(named(&p, CARD), Ok(Some(32)));
        assert_eq!(named(&p, Waves { name_32: false, ..CARD }), Ok(None));
        let mut b = Build::new([256, 1, 1]);
        b.make(Op::LaneIndex, Ty::U32, &[]);
        let p = b.finish();
        assert_eq!(named(&p, CARD), Ok(Some(64)));
        assert_eq!(named(&p, Waves { most: 32, ..CARD }), Err("waves of 64 lanes on a card of 32 to 32".into()));
    }

    /// A program that asks its quad alone gets lane reads from the passes behind
    /// this question: the module has to name the size they count on.
    #[test]
    fn a_wave_is_named_where_a_group_asks_its_quad() {
        let mut b = Build::new([8, 8, 1]);
        let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
        let n = b.input(Input::GroupIndex, Ty::U32);
        let x = b.make(Op::UnsignedToFloat, Ty::F32, &[n]);
        let slope = b.make(Op::CoarseDx, Ty::F32, &[x]);
        let four = b.u32(4);
        let own = b.make(Op::IntMul, Ty::U32, &[n, four]);
        b.store(whole(out), bytes(own, 0), slope);
        let p = b.finish();
        assert!(!p.looks_across());
        assert_eq!(named(&p, CARD), Ok(Some(64)));
        // A card without that size tells the waves of the group apart.
        assert_eq!(named(&p, Waves { most: 32, ..CARD }), Ok(None));
        // What the module says is what the pass that numbers the threads hears.
        let mut after = p.clone();
        assert!(crate::write::pc_forms::quads(&mut after));
        assert!(after.looks_across());
        assert_eq!(named(&after, CARD), named(&p, CARD));
    }

    /// `((lane + frame) >> 1) & mask`: a pattern over the quad, where the mask
    /// leaves the place of the pixel in it, and over the wave, where it does not.
    #[test]
    fn a_pixel_may_ask_its_place_in_the_quad() {
        for (mask, fits) in [(1, true), (3, false)] {
            let mut b = Build::new([1; 3]);
            b.p.stage = Stage::Pixel { early_depth: false };
            b.p.wave = 64;
            let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
            let frame = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
            let [zero, one, mask] = [0, 1, mask].map(|k| b.u32(k));
            let me = b.make(Op::LaneIndex, Ty::U32, &[]);
            let n = b.make(Op::IntAdd, Ty::U32, &[me, frame]);
            let row = b.make(Op::ShiftRight, Ty::U32, &[n, one]);
            let row = b.make(Op::And, Ty::U32, &[row, mask]);
            b.store(whole(out), bytes(zero, 0), row);
            let named = named(&b.finish(), CARD);
            if fits { assert_eq!(named, Ok(None)) } else { assert!(named.is_err()) }
        }
    }
}
