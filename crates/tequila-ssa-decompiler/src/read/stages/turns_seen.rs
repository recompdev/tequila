//! Pixels only, on the finished program: whether helper lanes have to have
//! their own turns ([`Clean::helpers_count`]).
//!
//! A loop over what the wave holds takes the first lane's value in each turn
//! and does the lanes that have the same. On the console a helper lane can be
//! that first lane. On a PC it never is, unless it is counted: it leaves the
//! loop without its value, and a neighbour of the quad then reads that.

//!
//! What the author asks the wave is asked of the live lanes alone all the same.
//! On the console a mask says so, which [`super::live`] took away; here a helper
//! lane then gives what changes no answer.

use super::super::Refused;
use super::narrow::Asks;
use crate::clean::{Body, Clean, Compare, Def, Join, Lanes, Level, Op, Sampling, Scalar, Scan, Stmt, Ty, Value, What, each_line};
use crate::edit::{self, Edit};

/// Says of a program whether its helper lanes are counted, and keeps them out
/// of what the console asks of the live lanes: `asks` says where.
pub fn helpers_take_turns(p: &mut Clean, asks: impl FnOnce() -> Result<Vec<(u32, Asks)>, Refused>) -> Result<(), Refused> {
    p.helpers_count = quad_sees_turns(p);
    if !p.helpers_count {
        return Ok(());
    }
    let asks = asks()?;
    let asks = |place: u32| asks.binary_search_by_key(&place, |a| a.0).map_or(Asks::All, |k| asks[k].1);
    let mut refused = None;
    edit::each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        let d = *e.p.def(v);
        let asks = asks(d.place);
        let done = match d.op {
            Op::Reduce(scan) | Op::ScanBelow(scan) => live_alone(e, v, neutral(scan, d.ty), asks),
            Op::CountLanes | Op::CountBelow => live_alone(e, v, Some(0), asks),
            Op::AnyLane if asks != Asks::All => live_alone(e, v, Some(0), asks),
            Op::FirstLane if asks != Asks::All => first_live(e, v),
            Op::IsFirstLane => asks == Asks::All,
            Op::FirstLane | Op::AnyLane | Op::LaneAt | Op::LaneIndex => true,
            op => op.lanes() != Some(Lanes::Wave),
        };
        if !done {
            refused = Some(d.place);
        }
        true
    });
    match refused {
        Some(place) => Err(Refused::not_yet(place as usize, "a count or a sum over the wave where helper lanes take turns")),
        None => Ok(()),
    }
}

/// The lanes that count: the live ones. Helper lanes left alone, without a live
/// one, count where `alone` says so: they find their way out of a loop that way.
fn counted(e: &mut Edit, for_: Value, alone: bool) -> Value {
    let helper = of_wave(e, Op::IsHelper, Ty::BOOL, &[], for_);
    let live = e.make(Op::BoolNot, Ty::BOOL, &[helper], for_);
    if !alone {
        return live;
    }
    let some = of_wave(e, Op::AnyLane, Ty::BOOL, &[live], for_);
    e.p.values[some.0 as usize].uniform = true;
    let none = e.make(Op::BoolNot, Ty::BOOL, &[some], for_);
    e.make(Op::BoolOr, Ty::BOOL, &[live, none], for_)
}

/// What a lane gives that adds nothing; `None` for more than one component
/// and for 64 bits.
fn neutral(scan: Scan, ty: Ty) -> Option<u32> {
    let (ones, infinite) = match ty.scalar {
        Scalar::F32 | Scalar::U32 | Scalar::I32 => (u32::MAX, 0x7F80_0000),
        Scalar::F16 | Scalar::U16 | Scalar::I16 => (0xFFFF, 0x7C00),
        _ => return None,
    };
    let sign = ones ^ ones >> 1;
    let bits = match scan {
        Scan::FloatAdd | Scan::IntAdd | Scan::UnsignedMax | Scan::Or | Scan::Xor => 0,
        Scan::UnsignedMin | Scan::And => ones,
        Scan::SignedMin => ones ^ sign,
        Scan::SignedMax => sign,
        Scan::FloatMin => infinite,
        Scan::FloatMax => infinite | sign,
    };
    (ty.width == 1).then_some(bits)
}

/// Gives the operation `v` of the wave `bits` for a lane that does not count.
/// Where helper lanes run and the console masks them out, a wave of them alone
/// gets the answer of no lane there too.
fn live_alone(e: &mut Edit, v: Value, bits: Option<u32>, asks: Asks) -> bool {
    let Some(bits) = bits else { return false };
    let own = e.p.def(v).args[0];
    let ty = e.p.ty(own);
    if e.p.def(own).op == Op::Constant(bits) {
        return true;
    }
    let counts = counted(e, v, asks == Asks::Narrow);
    let given = if ty.scalar != Scalar::Bool {
        let nothing = e.constant(ty.scalar, bits);
        e.make(Op::Select, ty, &[counts, own, nothing], v)
    } else if e.p.constant(own) == Some(1) {
        counts
    } else {
        e.make(Op::BoolAnd, Ty::BOOL, &[own, counts], v)
    };
    e.p.values[v.0 as usize].args[0] = given;
    true
}

/// The value of the first lane that counts: all others give 0 to an `or`.
fn first_live(e: &mut Edit, v: Value) -> bool {
    let d = *e.p.def(v);
    if d.ty.width != 1 || d.ty.scalar == Scalar::Bool {
        return false;
    }
    let bits = if d.ty.scalar.bits() == 16 { Scalar::U16 } else { Scalar::U32 };
    let ty = Ty::one(bits);
    let counts = counted(e, v, true);
    let below = of_wave(e, Op::CountBelow, Ty::U32, &[counts], v);
    let nothing = e.constant(Scalar::U32, 0);
    let first = e.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[below, nothing], v);
    let first = e.make(Op::BoolAnd, Ty::BOOL, &[first, counts], v);
    let own = if d.ty == ty { d.args[0] } else { e.make(Op::Bits, ty, &[d.args[0]], v) };
    let nothing = e.constant(bits, 0);
    let own = e.make(Op::Select, ty, &[first, own, nothing], v);
    if d.ty == ty {
        let d = &mut e.p.values[v.0 as usize];
        (d.op, d.args[0]) = (Op::Reduce(Scan::Or), own);
    } else {
        let all = of_wave(e, Op::Reduce(Scan::Or), ty, &[own], v);
        e.p.values[all.0 as usize].uniform = true;
        let d = &mut e.p.values[v.0 as usize];
        (d.op, d.args[0]) = (Op::Bits, all);
    }
    true
}

/// An operation that asks more than its operands, in front of the line of
/// `for_`.
fn of_wave(e: &mut Edit, op: Op, ty: Ty, args: &[Value], for_: Value) -> Value {
    let mut all = [Value::NONE; 4];
    all[..args.len()].copy_from_slice(args);
    let place = e.p.def(for_).place;
    e.effect(Def { op, ty, args: all, uniform: false, precise: false, place })
}

/// Whether a value of the quad's other lanes is asked for in a loop with a lane
/// read, or of what such a loop made.
fn quad_sees_turns(p: &Clean) -> bool {
    if !p.helpers {
        return false;
    }
    let mut turns = vec![false; p.values.len()];
    let mut sets: Vec<Vec<(Value, bool)>> = vec![vec![]; p.joins.len()];
    walk(p, p.main, false, &mut turns, &mut sets);
    let (mut open, mut in_turn) = (Vec::new(), false);
    each_line(p, p.main, &mut |s| {
        if let Stmt::Let(v) = s
            && asks_the_quad(p, v)
        {
            in_turn |= turns[v.0 as usize];
            p.each_arg(v, |a| open.push(a));
        }
    });
    if in_turn {
        return true;
    }
    let mut seen = vec![false; p.values.len()];
    while let Some(v) = open.pop() {
        if std::mem::replace(&mut seen[v.0 as usize], true) || p.def(v).uniform {
            continue;
        }
        if turns[v.0 as usize] {
            return true;
        }
        p.each_arg(v, |a| open.push(a));
        if let Op::Join(Join(j)) = p.def(v).op {
            if sets[j as usize].iter().any(|s| s.1) {
                return true;
            }
            open.extend(sets[j as usize].iter().map(|s| s.0));
        }
    }
    false
}

fn asks_the_quad(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    let level = |how: &Sampling| matches!(how.level, Level::Implicit | Level::Bias(_));
    let samples = |a| p.access(a).sampling().is_some_and(level) && !matches!(p.access(a).what, What::Gather { .. });
    d.op.lanes() == Some(Lanes::Quad) || matches!(d.op, Op::Access(a) if samples(a))
}

/// Which lines, and which values given to a join, are in a loop with a lane
/// read.
fn walk(p: &Clean, b: Body, inside: bool, turns: &mut [bool], sets: &mut [Vec<(Value, bool)>]) {
    for &s in p.body(b) {
        match s {
            Stmt::Let(v) | Stmt::Do(v) => turns[v.0 as usize] = inside,
            Stmt::Set(j, v) => sets[j.0 as usize].push((v, inside)),
            Stmt::If { then, other, .. } => {
                walk(p, then, inside, turns, sets);
                walk(p, other, inside, turns, sets);
            }
            Stmt::Loop { body, .. } => {
                let mut picks = inside;
                each_line(p, body, &mut |s| {
                    picks |= matches!(s, Stmt::Let(v) if matches!(p.def(v).op, Op::FirstLane | Op::LaneAt | Op::IsFirstLane));
                });
                walk(p, body, picks, turns, sets);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Build;
    use crate::clean::{Input, Interface, Interpolation, Parameter, Semantic, Stage};

    /// A loop that takes the first lane's column in each turn; `after` gets the
    /// value a lane left with, `found`, and its own column.
    fn program(after: impl Fn(&mut Build, Value, Value)) -> Clean {
        let mut b = Build::new([1; 3]);
        b.p.stage = Stage::Pixel { early_depth: false };
        b.p.helpers = true;
        let position = Parameter {
            semantic: Semantic::Position,
            index: 0,
            ty: Ty::of(Scalar::F32, 4),
            interpolation: Interpolation::Smooth { perspective: false, at: crate::clean::At::Center },
            place: Some(crate::clean::Place { row: 0, column: 0 }),
        };
        b.p.interface = Interface { inputs: vec![position], outputs: vec![], primitives: vec![] };
        let (x, zero) = (b.input(Input::Position(0), Ty::F32), b.f32(0.0));
        let found = b.join(zero);
        b.turns(|b, name| {
            let first = b.make(Op::FirstLane, Ty::F32, &[x]);
            let mine = b.make(Op::Compare(Compare::FloatEq), Ty::BOOL, &[first, x]);
            let leave = |b: &mut Build| {
                b.line(Stmt::Set(found, first));
                b.line(Stmt::Break(name));
            };
            b.choose(mine, leave, |_| {});
        });
        let left = b.read(found);
        after(&mut b, left, x);
        b.finish()
    }

    #[test]
    fn helper_lanes_take_turns_where_the_quad_sees_one() {
        let of = |mut p: Clean| helpers_take_turns(&mut p, || Ok(vec![])).map(|()| p.helpers_count).map_err(|e| e.name());
        let slope = |b: &mut Build, v: Value| {
            let half = b.f32(0.5);
            let v = b.make(Op::FloatMul, Ty::F32, &[v, half]);
            b.make(Op::CoarseDx, Ty::F32, &[v])
        };
        let seen = program(|b, found, _| {
            slope(b, found);
        });
        assert_eq!(of(seen.clone()), Ok(true));
        assert_eq!(of(Clean { helpers: false, ..seen }), Ok(false));
        // A slope of something no turn made.
        let own = program(|b, _, x| {
            slope(b, x);
        });
        assert_eq!(of(own), Ok(false));
        let bits = program(|b, found, x| {
            slope(b, found);
            let near = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[found, x]);
            b.make(Op::Ballot(0), Ty::U32, &[near]);
        });
        assert_eq!(of(bits), Err("a count or a sum over the wave where helper lanes take turns".into()));
    }

    #[test]
    fn what_the_author_asks_the_wave_only_live_lanes_answer() {
        let yes = |b: &mut Build| b.constant(Scalar::Bool, 1);
        let mut p = program(|b, found, x| {
            b.make(Op::CoarseDx, Ty::F32, &[found]);
            b.make(Op::Reduce(Scan::FloatMin), Ty::F32, &[found]);
            let all = yes(b);
            b.make(Op::CountLanes, Ty::U32, &[all]);
            let zero = b.f32(0.0);
            let far = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[zero, x]);
            for place in [0, 4, 8] {
                for (op, of) in [(Op::AnyLane, far), (Op::FirstLane, x)] {
                    let v = b.make(op, b.p.ty(of), &[of]);
                    b.p.values[v.0 as usize].place = place;
                }
            }
        });
        helpers_take_turns(&mut p, || Ok(vec![(0, Asks::Live), (4, Asks::All), (8, Asks::Narrow)])).unwrap();
        assert_eq!(crate::clean::check::check(&p), Ok(()));
        let mut found = Vec::new();
        each_line(&p, p.main, &mut |s| {
            if let Stmt::Let(v) = s {
                let d = p.def(v);
                if d.args[0] != Value::NONE {
                    found.push((d.op, p.def(d.args[0]).op));
                }
            }
        });
        let of = |op| found.iter().filter(|f| f.0 == op).map(|f| f.1).collect::<Vec<_>>();
        assert_eq!((of(Op::Reduce(Scan::FloatMin)), of(Op::CountLanes)), (vec![Op::Select], vec![Op::BoolNot]));
        // Live lanes alone answer, all lanes, and live ones or, without any,
        // all. A first lane that counts asks for the same in front.
        let (only, all) = (Op::BoolAnd, Op::Compare(Compare::FloatLt));
        assert_eq!(of(Op::AnyLane), [only, Op::BoolNot, all, Op::BoolNot, only, Op::BoolNot]);
        // One of them is the loop's.
        assert_eq!((of(Op::FirstLane).len(), of(Op::CountBelow)), (2, vec![Op::BoolOr; 2]));
        assert_eq!(of(Op::Reduce(Scan::Or)), [Op::Select; 2]);
    }
}
