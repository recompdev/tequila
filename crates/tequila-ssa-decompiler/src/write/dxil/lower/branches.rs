//! No branch hangs on a negated condition: the AMD driver gets it wrong. The
//! arms change places instead.

use crate::clean::{Clean, Op, Stmt};
use crate::edit::each_line;
use crate::write::dxil::Options;

pub(super) fn run(p: &mut Clean, _: &Options) -> bool {
    each_line(p, |e, line| {
        let Stmt::If { when, then, other } = line else { return false };
        if e.p.def(*when).op != Op::BoolNot {
            return false;
        }
        *when = e.p.def(*when).args[0];
        std::mem::swap(then, other);
        true
    })
}
