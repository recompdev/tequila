//! `SV_DispatchThreadID` from the group's number and the thread's in it, and
//! `SV_GroupIndex` from the thread's.

use crate::hash::Map as HashMap;

use crate::clean::{Clean, Def, Input, Op, Stmt, Ty, Value};

pub(super) fn starts(p: &mut Clean) -> bool {
    let Some(threads) = p.stage.threads() else { return false };
    let mut made: HashMap<Input, Value> = HashMap::default();
    let lines = p.bodies.iter().flatten().filter_map(|s| if let Stmt::Let(v) = *s { Some(v) } else { None });
    let lines: Vec<Value> = lines.collect();
    let is_id = |p: &Clean, v: Value| matches!(p.def(v).op, Op::Input(Input::DispatchThread(_)));
    // Where a group is one thread deep its number is the thread's too, and a
    // source that uses the other components takes this one from there.
    let ids = lines.iter().any(|&v| {
        let mut any = thread(p, v).is_some();
        p.each_arg(v, |a| any |= is_id(p, a));
        any
    });
    let same = |v: Value| match p.def(v).op {
        Op::Input(Input::GroupId(c)) if ids && threads[usize::from(c)] == 1 => Some((v, Input::DispatchThread(c))),
        _ => None,
    };
    let mut found: Vec<(Value, Input)> = (0..p.values.len() as u32).map(Value).filter_map(same).collect();
    for v in lines {
        if let Some(c) = thread(p, v) {
            found.push((v, Input::DispatchThread(c)));
        } else if index(p, v, threads) {
            found.push((v, Input::GroupIndex));
        }
    }
    let mut other: HashMap<Value, Value> = HashMap::default();
    for (v, i) in found {
        let args = [Value::NONE; 4];
        let id = *made.entry(i).or_insert_with(|| {
            p.add(Def { op: Op::Input(i), ty: Ty::U32, args, uniform: false, precise: false, place: u32::MAX })
        });
        other.insert(v, id);
    }
    super::replace(p, |v| other.get(&v).copied())
}

/// Whether `v` is the thread's number in its group: `y * width + x`.
fn index(p: &Clean, v: Value, threads: [u32; 3]) -> bool {
    let d = p.def(v);
    let inside = |v: Value, c: u8| p.def(v).op == Op::Input(Input::ThreadInGroup(c));
    let row = |v: Value| {
        let d = p.def(v);
        let by = |k: Value| p.constant(k);
        let factor = match d.op {
            Op::ShiftLeft => by(d.args[1]).and_then(|k| 1u32.checked_shl(k)),
            Op::IntMul | Op::UnsignedMul24 => by(d.args[1]),
            _ => None,
        };
        factor == Some(threads[0]) && inside(d.args[0], 1)
    };
    let [a, b, ..] = d.args;
    d.op == Op::IntAdd && threads[2] == 1 && threads[1] > 1 && (row(a) && inside(b, 0) || row(b) && inside(a, 0))
}

/// The component of the thread's number that `v` computes.
fn thread(p: &Clean, v: Value) -> Option<u8> {
    let threads = p.stage.threads()?;
    let d = p.def(v);
    if d.op != Op::IntAdd {
        return None;
    }
    let group = |v: Value| match p.def(v).op {
        Op::Input(Input::GroupId(c)) => Some(c),
        _ => None,
    };
    let scaled = |v: Value| {
        let d = p.def(v);
        let factor = match d.op {
            Op::Input(_) => return group(v).filter(|&c| threads[usize::from(c)] == 1),
            Op::ShiftLeft => 1u32.checked_shl(p.constant(d.args[1])?)?,
            Op::IntMul | Op::UnsignedMul24 => p.constant(d.args[1])?,
            _ => return None,
        };
        group(d.args[0]).filter(|&c| threads[usize::from(c)] == factor)
    };
    let inside = |v: Value| match p.def(v).op {
        Op::Input(Input::ThreadInGroup(c)) => Some(c),
        _ => None,
    };
    let [a, b, ..] = d.args;
    let (g, t) = scaled(a).zip(inside(b)).or_else(|| scaled(b).zip(inside(a)))?;
    (g == t).then_some(g)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Build;

    #[test]
    fn a_group_and_a_thread_in_it_are_one_number() {
        for (shift, axis, found) in [(3, 0, true), (2, 0, false), (3, 1, false)] {
            let mut b = Build::new([8, 8, 1]);
            let g = b.input(Input::GroupId(0), Ty::U32);
            let t = b.input(Input::ThreadInGroup(axis), Ty::U32);
            let k = b.u32(shift);
            let s = b.make(Op::ShiftLeft, Ty::U32, &[g, k]);
            let sum = b.make(Op::IntAdd, Ty::U32, &[s, t]);
            let not = b.make(Op::Not, Ty::U32, &[sum]);
            let mut p = b.finish();
            assert_eq!(starts(&mut p), found);
            let from = p.def(p.def(not).args[0]).op;
            assert_eq!(from == Op::Input(Input::DispatchThread(0)), found);
        }
    }
}
