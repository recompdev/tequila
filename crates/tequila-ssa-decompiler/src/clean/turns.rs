//! Every line of a body, and of the bodies inside it.

use super::{Body, Clean, Stmt};

/// Calls `f` with every line of `b` and of the bodies inside it.
pub fn each_line(p: &Clean, b: Body, f: &mut impl FnMut(Stmt)) {
    for &s in p.body(b) {
        f(s);
        match s {
            Stmt::If { then, other, .. } => {
                each_line(p, then, f);
                each_line(p, other, f);
            }
            Stmt::Loop { body, .. } => each_line(p, body, f),
            _ => {}
        }
    }
}
