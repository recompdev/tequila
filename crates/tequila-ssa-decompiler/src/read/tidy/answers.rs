//! A condition that went through a register as 1 or 0 and is asked again there.

use crate::clean::{Clean, Compare, Op, Ty, Value};

/// `(c ? 1 : 0) != 0` is `c`, and so on for any two numbers.
pub(super) fn answers(p: &mut Clean) -> bool {
    let asked = |v: Value| {
        let d = p.def(v);
        let same = match d.op {
            Op::Compare(Compare::IntEq) => true,
            Op::Compare(Compare::IntNe) => false,
            _ => return None,
        };
        let choice = p.def(d.args[0]);
        if choice.op != Op::Select {
            return None;
        }
        let k = p.constant(d.args[1])?;
        let holds = |arm: Value| Some((p.constant(arm)? == k) == same);
        match (holds(choice.args[1])?, holds(choice.args[2])?) {
            (true, false) => Some((choice.args[0], true)),
            (false, true) => Some((choice.args[0], false)),
            _ => None,
        }
    };
    let found: Vec<_> = (0..p.values.len() as u32).map(Value).map(asked).collect();
    let mut changed = false;
    for (v, f) in found.iter().enumerate() {
        if let Some((of, false)) = *f {
            let d = &mut p.values[v];
            (d.op, d.ty, d.args) = (Op::BoolNot, Ty::BOOL, [of, Value::NONE, Value::NONE, Value::NONE]);
            changed = true;
        }
    }
    super::replace(p, |v| found.get(v.0 as usize).copied().flatten().filter(|f| f.1).map(|f| f.0)) || changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Build;
    use crate::clean::Stmt;

    #[test]
    fn a_condition_kept_as_a_number_is_the_condition() {
        for (how, of, want) in [(Compare::IntNe, 0, true), (Compare::IntEq, 0, false), (Compare::IntEq, 1, true)] {
            let mut b = Build::new([1; 3]);
            let c = b.make(Op::IsFirstLane, Ty::BOOL, &[]);
            let (one, zero, of) = (b.u32(1), b.u32(0), b.u32(of));
            let kept = b.make(Op::Select, Ty::U32, &[c, one, zero]);
            let again = b.make(Op::Compare(how), Ty::BOOL, &[kept, of]);
            let last = b.make(Op::BoolNot, Ty::BOOL, &[again]);
            let mut p = b.finish();
            assert!(answers(&mut p));
            let from = p.def(last).args[0];
            assert!(if want { from == c } else { p.def(from).op == Op::BoolNot && p.def(from).args[0] == c });
            assert!(want != p.body(p.main).contains(&Stmt::Let(again)));
            assert!(!answers(&mut p));
        }
    }
}
