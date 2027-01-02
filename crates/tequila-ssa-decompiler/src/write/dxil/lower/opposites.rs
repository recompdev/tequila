//! `!(a != b)` is `a == b`: a negated compare is the opposite one.
//!
//! The AMD driver does not see through the negation. A loop that ends on one is
//! no counted loop to it, and it writes the body out several times.
//!
//! Only opposites that answer the same for a NaN: less and not less are both
//! false for one, so an order of floats keeps its negation.

use crate::clean::{Clean, Compare, Op, Stmt};
use crate::edit::each_line;
use crate::write::dxil::Options;

/// The compare that is true where `how` is not, and whether its operands
/// change places.
pub(super) fn opposite(how: Compare) -> Option<(Compare, bool)> {
    Some(match how {
        Compare::IntEq => (Compare::IntNe, false),
        Compare::IntNe => (Compare::IntEq, false),
        Compare::FloatEq => (Compare::FloatNe, false),
        Compare::FloatNe => (Compare::FloatEq, false),
        Compare::UnsignedLt => (Compare::UnsignedLe, true),
        Compare::UnsignedLe => (Compare::UnsignedLt, true),
        Compare::SignedLt => (Compare::SignedLe, true),
        Compare::SignedLe => (Compare::SignedLt, true),
        Compare::FloatLt | Compare::FloatLe | Compare::FloatLtGt | Compare::FloatOrdered => return None,
    })
}

pub(super) fn run(p: &mut Clean, _: &Options) -> bool {
    each_line(p, |e, line| {
        let &mut Stmt::Let(v) = line else { return false };
        let d = *e.p.def(v);
        if d.op != Op::BoolNot {
            return false;
        }
        let of = *e.p.def(d.args[0]);
        let Op::Compare(how) = of.op else { return false };
        let Some((how, turned)) = opposite(how) else { return false };
        let [a, b, ..] = of.args;
        e.p.values[v.0 as usize] = e.def(Op::Compare(how), d.ty, &if turned { [b, a] } else { [a, b] }, v);
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Build;
    use crate::clean::{Input, Scalar, Ty};
    use crate::compute::compute;
    use crate::rules::tests::BITS;

    const ALL: [Compare; 12] = [
        Compare::FloatLt,
        Compare::FloatLe,
        Compare::FloatEq,
        Compare::FloatNe,
        Compare::FloatLtGt,
        Compare::FloatOrdered,
        Compare::SignedLt,
        Compare::SignedLe,
        Compare::UnsignedLt,
        Compare::UnsignedLe,
        Compare::IntEq,
        Compare::IntNe,
    ];

    /// Of every pair, NaNs and both zeros among them.
    #[test]
    fn an_opposite_is_true_where_the_other_is_not() {
        for how in ALL {
            let float = matches!(
                how,
                Compare::FloatLt | Compare::FloatLe | Compare::FloatEq | Compare::FloatNe | Compare::FloatLtGt | Compare::FloatOrdered
            );
            let of = if float { Scalar::F32 } else { Scalar::U32 };
            let ask = |how, a, b| compute(Op::Compare(how), of, Scalar::Bool, &[a, b]).unwrap();
            let Some((other, turned)) = opposite(how) else {
                assert!(float, "{how:?} has an opposite");
                continue;
            };
            for a in BITS {
                for b in BITS {
                    let (x, y) = if turned { (b, a) } else { (a, b) };
                    assert_eq!(ask(how, a, b) ^ 1, ask(other, x, y), "{how:?} of {a:#x} and {b:#x}");
                }
            }
        }
    }

    #[test]
    fn a_negated_compare_becomes_the_opposite_and_an_order_of_floats_stays() {
        let left = |how, scalar| {
            let mut b = Build::new([1; 3]);
            let x = b.input(Input::GroupIndex, Ty::U32);
            let x = if scalar == Scalar::F32 { b.make(Op::Bits, Ty::F32, &[x]) } else { x };
            let y = b.constant(scalar, 3);
            let is = b.make(Op::Compare(how), Ty::BOOL, &[x, y]);
            let not = b.make(Op::BoolNot, Ty::BOOL, &[is]);
            let mut p = b.finish();
            let changed = run(&mut p, &crate::write::dxil::tests::OPTIONS);
            let d = *p.def(not);
            (changed, d.op, d.args[0] == x)
        };
        assert_eq!(left(Compare::IntNe, Scalar::U32), (true, Op::Compare(Compare::IntEq), true));
        assert_eq!(left(Compare::UnsignedLt, Scalar::U32), (true, Op::Compare(Compare::UnsignedLe), false));
        assert_eq!(left(Compare::FloatEq, Scalar::F32), (true, Op::Compare(Compare::FloatNe), true));
        assert_eq!(left(Compare::FloatLt, Scalar::F32).1, Op::BoolNot);
    }
}
