//! A question about whole numbers that the program has answered already goes,
//! and so does a limit that never holds anything back.
//!
//! Most of them are limits of the passes before this one: a place in a buffer is
//! held low although the title asks itself whether the index is below its count.
//! The driver knows less of it than [`crate::range`]: it does not follow a number
//! through a loop, nor from what a branch asks back to what it was made of.

use crate::clean::{Body, Clean, Op, Stmt, Value, each_line};
use crate::edit::replace;
use crate::range::{OURS, Same, decided, limit};

pub(super) fn run(p: &mut Clean) -> bool {
    let mut same = decided(p);
    let (bounds, ways_out) = (bounds(p), ways_out(p));
    // An operand of another type is not the same value to a reader.
    same.retain(|&v, s| match *s {
        Same::Side(side) => p.ty(side) == p.ty(v) && !bounds[v.0 as usize],
        // Every loop keeps its limit, whatever else ends it.
        Same::Answer(_) => !(ways_out[v.0 as usize] && holds_a_loop(p, v)),
    });
    if same.is_empty() {
        return false;
    }
    for lines in &mut p.bodies {
        lines.retain(|s| !matches!(s, Stmt::Let(v) if matches!(same.get(v), Some(Same::Answer(_)))));
    }
    for (v, s) in &same {
        if let Same::Answer(yes) = *s {
            let d = &mut p.values[v.0 as usize];
            (d.op, d.args, d.uniform) = (Op::Constant(yes.into()), [Value::NONE; 4], true);
        }
    }
    replace(p, |v| match same.get(&v) {
        Some(&Same::Side(side)) => Some(side),
        _ => None,
    });
    true
}

/// What the questions are made of. A limit in it may be the one that ends a
/// loop, which has to stand in the lines ([`super::ended`]).
fn bounds(p: &Clean) -> Vec<bool> {
    let mut open = vec![];
    each_line(p, p.main, &mut |s| {
        if let Stmt::Let(v) = s
            && let Op::Compare(_) = p.def(v).op
        {
            open.push(v);
        }
    });
    let mut bounds = vec![false; p.values.len()];
    while let Some(v) = open.pop() {
        if !std::mem::replace(&mut bounds[v.0 as usize], true) && p.def(v).op.pure() {
            p.each_arg(v, |a| open.push(a));
        }
    }
    bounds
}

/// Whether the compare `v` looks like the one `turns` ends a loop with: a count
/// against a limit, or a bound of the title's with a limit in it.
fn holds_a_loop(p: &Clean, v: Value) -> bool {
    let bound = |v: Value| {
        let d = p.def(v);
        limit(p, v) || matches!(d.op, Op::IntAdd | Op::IntSub) && d.args[..2].iter().any(|&a| limit(p, a))
    };
    let [a, b, ..] = p.def(v).args;
    let counted = |count: Value, k: Value| matches!(p.def(count).op, Op::Join(_)) && p.constant(k).is_some_and(|k| (OURS..1 << 31).contains(&k));
    bound(a) || bound(b) || counted(a, b) || counted(b, a)
}

/// What the ways out of the loops hang on, through the flags the program puts
/// between a question and its `if`.
fn ways_out(p: &Clean) -> Vec<bool> {
    let mut open = vec![];
    // Each join with what it is set to and the conditions round that.
    let mut sets: Vec<Vec<Value>> = vec![vec![]; p.joins.len()];
    guards(p, p.main, &mut vec![], &mut sets, &mut open);
    let mut found = vec![false; p.values.len()];
    while let Some(v) = open.pop() {
        if std::mem::replace(&mut found[v.0 as usize], true) {
            continue;
        }
        let d = p.def(v);
        match d.op {
            Op::BoolAnd | Op::BoolOr | Op::BoolNot | Op::Select => p.each_arg(v, |a| open.push(a)),
            // A flag against the constant it is asked for.
            Op::Compare(_) if d.args[..2].iter().any(|&a| p.constant(a).is_some()) => open.extend(&d.args[..2]),
            Op::Join(j) => open.append(&mut sets[j.0 as usize]),
            _ => {}
        }
    }
    found
}

/// The conditions round the breaks in `b`, and round what its joins are set to.
fn guards(p: &Clean, b: Body, round: &mut Vec<Value>, sets: &mut [Vec<Value>], open: &mut Vec<Value>) {
    for &line in p.body(b) {
        match line {
            Stmt::Set(j, v) => {
                sets[j.0 as usize].push(v);
                sets[j.0 as usize].extend(&*round);
            }
            Stmt::Break(_) => open.extend(&*round),
            Stmt::If { when, then, other } => {
                round.push(when);
                guards(p, then, round, sets, open);
                guards(p, other, round, sets, open);
                round.pop();
            }
            Stmt::Loop { body, .. } => guards(p, body, round, sets, open),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clean::{check, text};
    use crate::run::{Memory, run as compute};

    const HEAD: &str = "
program { stage: Compute { threads: [64, 1, 1] }, wave: 64 }
r0 = { class: Write, shape: Bytes, element: None, channels: 0, bound: Root { slot: 0 } }
j0 : u32
j1 : u32
%0 = Input(GroupIndex) : u32
";

    /// The compares, minima and maxima left in the lines, which leave the same
    /// memory as all of them. `%9` is kept for each thread.
    fn left(body: &str) -> usize {
        let store = "do Access({ on: { resource: r0 }, at: Bytes(at %1), what: Store { mask: 1, data: %9 } }) : u32";
        let before = text::parse(&format!("{HEAD}{{ %1 = ShiftLeft %0 2u : u32\n{} }}", body.replace("KEEP", store))).unwrap();
        check::check(&before).unwrap();
        let mut after = before.clone();
        run(&mut after);
        check::check(&after).unwrap();
        let mut a = Memory { buffers: vec![vec![0; 64]], ..Memory::default() };
        let mut b = a.clone();
        compute(&before, [1; 3], &mut a).unwrap();
        compute(&after, [1; 3], &mut b).unwrap();
        assert_eq!(a, b, "{}", text::print(&after));
        let mut left = 0;
        each_line(&after, after.main, &mut |s| {
            use Op::{Compare, SignedMax, SignedMin, UnsignedMax, UnsignedMin};
            if let Stmt::Let(v) = s
                && matches!(after.def(v).op, Compare(_) | UnsignedMin | UnsignedMax | SignedMin | SignedMax)
            {
                left += 1;
            }
        });
        left
    }

    #[test]
    fn what_a_branch_asked_is_not_asked_again() {
        let within = |k: u32, again: &str| {
            left(&format!("%2 = Compare(UnsignedLt) %0 {k}u : bool\nif %2 {{ {again} KEEP }}"))
        };
        let limit = "%3 = ShiftLeft %0 3u : u32\n%9 = UnsignedMin %3 72u : u32\n";
        assert_eq!([10, 11].map(|k| within(k, limit)), [1, 2]);
        let question = "%3 = Compare(SignedLe) %0 20u : bool\n%9 = Select %3 %0 7u : u32\n";
        assert_eq!([21, 22].map(|k| within(k, question)), [1, 2]);
        // Behind the branch nothing is known.
        assert_eq!(left(&format!("%2 = Compare(UnsignedLt) %0 10u : bool\nif %2 {{ %4 = Not %0 : u32 }} {limit} KEEP")), 2);
    }

    #[test]
    fn a_limit_past_the_last_turn_goes_but_not_that_of_the_loop() {
        let counted = |last: u32| {
            left(&format!(
                "j0 <- 0u loop L0 {{
                    %2 = Join(j0) : u32
                    %5 = UnsignedMin %0 63u : u32
                    %3 = Compare(UnsignedLt) %2 12u : bool
                    %6 = Compare(UnsignedLt) %2 %5 : bool
                    %7 = BoolAnd %3 %6 : bool
                    if %7 {{ }} else {{ break L0 }}
                    %9 = UnsignedMin %2 {last}u : u32
                    KEEP
                    %4 = IntAdd %2 1u : u32
                    j0 <- %4
                }}"
            ))
        };
        assert_eq!([11, 10].map(counted), [3, 4]);
    }

    /// The title ends it after 12 turns, so a limit of 300 never does; and it
    /// stays all the same.
    #[test]
    fn a_loop_keeps_a_limit_it_never_meets() {
        let ends = |limit: &str| {
            left(&format!(
                "j0 <- 0u loop L0 {{
                    %2 = Join(j0) : u32
                    %3 = Compare(UnsignedLt) %2 12u : bool
                    if %3 {{ }} else {{ break L0 }}
                    {limit}
                    if %7 {{ }} else {{ break L0 }}
                    %9 = Not %2 : u32
                    KEEP
                    %4 = IntAdd %2 1u : u32
                    j0 <- %4
                }}"
            ))
        };
        assert_eq!(ends("%7 = Compare(UnsignedLt) %2 300u : bool"), 2);
        // The title's own question goes.
        assert_eq!(ends("%7 = Compare(UnsignedLt) %2 20u : bool"), 1);
    }

    /// The same where a flag stands between the question and the way out.
    #[test]
    fn a_limit_behind_a_flag_stays_too() {
        let ends = |limit: u32| {
            left(&format!(
                "j0 <- 0u loop L0 {{
                    %2 = Join(j0) : u32
                    j1 <- 0u
                    %3 = Compare(UnsignedLt) %2 12u : bool
                    if %3 {{
                        %7 = Compare(UnsignedLt) %2 {limit}u : bool
                        %8 = Select %7 1u 0u : u32
                        j1 <- %8
                    }}
                    %5 = Join(j1) : u32
                    %6 = Compare(IntEq) %5 1u : bool
                    if %6 {{ }} else {{ break L0 }}
                    %9 = Not %2 : u32
                    KEEP
                    %4 = IntAdd %2 1u : u32
                    j0 <- %4
                }}"
            ))
        };
        assert_eq!([300, 20].map(ends), [3, 2]);
    }

    /// A number between 0 and 63 that came to be so by going round 2^32 keeps
    /// the limit of an address; one that did not go round has none.
    #[test]
    fn a_sum_that_goes_round_keeps_its_limit() {
        let limited = |sum: &str| left(&format!("{sum} %9 = UnsignedMin %3 4096u : u32 KEEP"));
        assert_eq!(limited("%3 = IntAdd %0 4u : u32"), 0);
        assert_eq!(limited("%4 = IntSub %0 100u : u32 %3 = IntAdd %4 100u : u32"), 1);
        assert_eq!(limited("%4 = IntSub %0 100u : u32 %5 = ShiftRight %4 26u : u32 %3 = ShiftRight %5 6u : u32"), 0);
    }
}
