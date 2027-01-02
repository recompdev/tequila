//! The one place that runs passes, for `read`, `improve` and `write`.
//!
//! A pass is a function from the program and the options of its part to "did it
//! change anything". What it wants to know of the program beyond its lines (the
//! readers of a value, how a loop ends) it computes when it needs it, in a
//! structure that borrows the program: a change drops it.

use crate::clean::{Clean, Def, Stmt, check, each_line};
use crate::savings::{Chosen, Saving};

pub(crate) struct Pass<O> {
    pub name: &'static str,
    pub run: fn(&mut Clean, &O) -> bool,
    /// The operations it lowers. None is left when its list has run.
    pub gone: fn(&Clean, &Def, &O) -> bool,
    /// What it is called where it may be left out.
    pub saving: Option<Saving>,
}

impl<O> Pass<O> {
    pub const fn new(name: &'static str, run: fn(&mut Clean, &O) -> bool) -> Self {
        Pass { name, run, gone: |_, _, _| false, saving: None }
    }

    pub const fn gone(self, gone: fn(&Clean, &Def, &O) -> bool) -> Self {
        Pass { gone, ..self }
    }

    /// It only makes programs cheaper: the options say whether it runs.
    pub const fn saves(self, saving: Saving) -> Self {
        Pass { saving: Some(saving), ..self }
    }
}

impl<O: Chosen> Pass<O> {
    fn runs(&self, options: &O) -> bool {
        self.saving.is_none_or(|s| options.savings().has(s))
    }
}

/// A pass that did wrong. An error of the crate, never of a program.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Broken {
    #[error("the clean program breaks a rule after {pass}: {broken}")]
    Rule { pass: &'static str, broken: check::Broken },
    #[error("{operation} is left after {pass}")]
    Left { pass: &'static str, operation: &'static str },
    #[error("{pass} finds something to do for ever")]
    Restless { pass: &'static str },
}

/// More rounds than any program needs: each pass leaves less to do.
const ROUNDS: u32 = 64;

/// Runs each pass once, in order.
pub(crate) fn once<O: Chosen>(p: &mut Clean, options: &O, passes: &[Pass<O>]) -> Result<bool, Broken> {
    let mut changed = false;
    for pass in passes.iter().filter(|pass| pass.runs(options)) {
        if (pass.run)(p, options) {
            changed = true;
            checked(p, pass.name)?;
        }
    }
    Ok(changed)
}

/// Runs the list again until no pass finds anything to do. What they lower is
/// gone then.
pub(crate) fn settle<O: Chosen>(p: &mut Clean, options: &O, passes: &[Pass<O>]) -> Result<(), Broken> {
    let mut last = "";
    for _ in 0..ROUNDS {
        let mut changed = false;
        for pass in passes.iter().filter(|pass| pass.runs(options)) {
            if (pass.run)(p, options) {
                (changed, last) = (true, pass.name);
                checked(p, pass.name)?;
            }
        }
        if !changed {
            return left(p, options, passes);
        }
    }
    Err(Broken::Restless { pass: last })
}

fn left<O>(p: &Clean, options: &O, passes: &[Pass<O>]) -> Result<(), Broken> {
    let mut found = Ok(());
    each_line(p, p.main, &mut |s| {
        if let Stmt::Let(v) | Stmt::Do(v) = s
            && found.is_ok()
        {
            let d = p.def(v);
            if let Some(pass) = passes.iter().find(|pass| (pass.gone)(p, d, options)) {
                found = Err(Broken::Left { pass: pass.name, operation: d.op.info().name });
            }
        }
    });
    found
}

/// In debug builds and tests: `pass` left a program that keeps its rules.
pub(crate) fn checked(p: &Clean, pass: &'static str) -> Result<(), Broken> {
    if cfg!(debug_assertions) {
        check::check(p).map_err(|broken| Broken::Rule { pass, broken })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Build;
    use crate::clean::{Op, Ty};
    use crate::savings::Savings;

    #[test]
    fn a_pass_that_only_saves_runs_where_it_is_asked_for() {
        let mut p = Build::new([1; 3]).finish();
        let runs = |p: &mut Clean, savings| {
            let list = [Pass::new("needed", |_, _| false), Pass::new("above", |_, _| true).saves(Saving::Above)];
            once(p, &savings, &list).unwrap()
        };
        assert!(runs(&mut p, Savings::ALL));
        assert!(!runs(&mut p, Savings::ALL.with("above", false).unwrap()));
    }

    #[test]
    fn a_pass_that_does_wrong_is_named() {
        let mut b = Build::new([1; 3]);
        let one = b.u32(1);
        b.make(Op::Not, Ty::U32, &[one]);
        let mut p = b.finish();
        let is_not: fn(&Clean, &Def, &()) -> bool = |_, d, _| d.op == Op::Not;
        let left = settle(&mut p, &(), &[Pass::new("lazy", |_, _| false).gone(is_not)]);
        assert_eq!(left, Err(Broken::Left { pass: "lazy", operation: "Not" }));
        assert_eq!(settle(&mut p, &(), &[Pass::new("restless", |_, _| true)]), Err(Broken::Restless { pass: "restless" }));
        let twice = |p: &mut Clean, _: &()| {
            let line = p.bodies[0][0];
            p.bodies[0].push(line);
            true
        };
        assert!(matches!(once(&mut p, &(), &[Pass::new("twice", twice)]), Err(Broken::Rule { pass: "twice", .. })));
    }
}
