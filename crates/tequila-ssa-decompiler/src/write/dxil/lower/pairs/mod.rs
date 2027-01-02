// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! A console wave of 64 lanes on a card whose waves have 32.
//!
//! - A group of up to 32 threads is one wave there and here.
//! - A program that asks nothing of the wave but who runs beside it, and whose
//!   lanes do not see each other's stores before they meet, runs in waves of 32
//!   as it stands.
//!   A vote that only spares the lanes a branch none of them takes asks
//!   nothing: see [`saves_work`]; nor does a question about a value the whole
//!   group has the same of ([`own_answers`]).
//! - Where asked for, a program runs in waves of 32 that meet wherever the
//!   console's wave is in step, if it has such a form ([`meet`]).
//! - Any other runs in pairs: lane `n` of the card runs lanes `n` and `n + 32`
//!   of the console, line for line, so that the wave of the card holds all of
//!   the console's. What the lanes ask each other is put together of the two
//!   halves, exactly. What a line of a branch does, each half does where it
//!   runs that line; a body that asks nothing of the other half and shares
//!   nothing with it is there twice, once for each half.
//!
//! As much work as on a card of 64 lanes, by half as many lanes: a lane holds
//! the registers of two.

mod flow;
mod lanes;
mod lines;
mod make;
mod meet;
mod order;
pub(super) mod plan;
mod runs;
mod steps;

use super::super::Options;
use super::turns::Limits;
use crate::clean::{Body, Clean, Input, Lanes, Op, Scan, Stage, Stmt, Value, What, each_line};
use crate::savings::Saving;
use crate::write::pc_forms;
use order::{Ask, Order};
use plan::Plan;

/// Lanes of the card's wave, and of one half of the console's.
const HALF: u32 = 32;

/// A question to the quad where one lane of a pair may be off: its partner has
/// a value there that it would not have on the console.
const QUAD: &str = "a read across the quad on a way that not every lane goes";

/// What the passes behind this one have to know of what it made.
#[derive(Default)]
pub(super) struct Done {
    /// The limits the loops keep of the console's form, for `turns`.
    pub limits: Limits,
    /// Of waves that meet, what the whole group has the same of.
    pub plan: Option<Plan>,
}

/// An error names what has no such form.
pub(super) fn run(p: &mut Clean, options: &Options) -> Result<Done, String> {
    let Stage::Compute { threads } = p.stage else { return Ok(Done::default()) };
    let has = |lanes: u8| (options.waves.least..=options.waves.most).contains(&lanes);
    if p.wave != 64 || has(64) || !has(32) {
        return Ok(Done::default());
    }
    let group = threads.iter().product::<u32>();
    if group <= HALF {
        p.wave = 32;
        return Ok(Done::default());
    }
    let ask = if group <= 64 { Ask::Both } else { Ask::StoreThenRead };
    let (own, order) = (saves_work(p), Order::new(p, ask).counts());
    if stands(p, &own, order) {
        return Ok(Done::default());
    }
    if options.savings.has(Saving::Apart) {
        let plan = Plan::of_halves(p);
        let (own, order) = (own_answers(p, &plan), Order::by(p, plan).counts());
        if stands(p, &own, order) {
            return Ok(Done::default());
        }
    }
    if options.savings.has(Saving::Meetings)
        && let Some(plan) = meet::run(p, group)
    {
        crate::uniform::uniform(p);
        return Ok(Done { plan: Some(plan), ..Done::default() });
    }
    let halves = match flow::halves(p, threads) {
        // Then each asks its neighbours by number, as `FIRST` would have it in
        // a while, and what a lane by number has is asked of both halves.
        Err(why) if why == QUAD => {
            _ = pc_forms::early(p) | pc_forms::levels(p) | pc_forms::quads(p) | pc_forms::lanes(p);
            crate::uniform::uniform(p);
            flow::halves(p, threads)
        }
        halves => halves,
    };
    let limits;
    (*p, limits) = halves?;
    crate::dead::dead(p);
    crate::uniform::uniform(p);
    Ok(Done { limits, plan: None })
}

/// Makes `p` one in waves of 32 where it may run so as it stands: it asks
/// nothing but what each half may answer by itself (`own`), and no lane sees what
/// another one stores before they meet.
fn stands(p: &mut Clean, own: &[bool], order: bool) -> bool {
    if order || asks(p, own) {
        return false;
    }
    ask_half(p, own);
    true
}

/// Leaves of the questions to the wave those each half answers by itself.
fn ask_half(p: &mut Clean, own: &[bool]) {
    for (d, _) in p.values.iter_mut().zip(own).filter(|(d, own)| crosses(d.op) && !**own) {
        // What a line that is gone would have asked.
        d.op = Op::Undefined;
        d.args = [Value::NONE; 4];
    }
    p.wave = 32;
}

/// The questions each half of the wave answers by itself as the whole wave
/// would: those of [`saves_work`], and those about a value that the whole group
/// has the same of.
fn own_answers(p: &Clean, plan: &Plan) -> Vec<bool> {
    use Scan::{And, FloatMax, FloatMin, Or, SignedMax, SignedMin, UnsignedMax, UnsignedMin};
    let mut own = saves_work(p);
    for (own, d) in own.iter_mut().zip(&p.values) {
        // The same of one lane as of many that have the same.
        let of_any = match d.op {
            Op::AnyLane | Op::FirstLane => true,
            Op::Reduce(how) => matches!(how, And | Or | FloatMin | FloatMax | SignedMin | SignedMax | UnsignedMin | UnsignedMax),
            _ => false,
        };
        *own |= of_any && plan.one[d.args[0].0 as usize];
    }
    own
}

/// Whether it asks lanes of the other half, or for a number that tells them
/// apart. An exchange in 32 lanes does not.
fn crosses(op: Op) -> bool {
    op.lanes() == Some(Lanes::Wave) && !matches!(op, Op::LaneSwizzle { .. })
}

fn asks(p: &Clean, own: &[bool]) -> bool {
    let mut asks = false;
    each_line(p, p.main, &mut |s| asks |= matches!(s, Stmt::Let(v) | Stmt::Do(v) if crosses(p.def(v).op) && !own[v.0 as usize]));
    asks
}

/// The votes that only save work: `if some lane has c { if c { .. } }`, with
/// nothing beside the inner branch but lines that make a value and do nothing.
/// A lane that has `c` is one of those asked, so the vote lets it in whoever
/// shares its wave; one that has not does nothing in there, and nobody outside
/// reads what it made, in the quad either. So each lane does the same in a
/// wave of 64, in one of 32 and alone: the vote may be asked of the 32.
fn saves_work(p: &Clean) -> Vec<bool> {
    let mut read = vec![false; p.values.len()];
    for v in (0..p.values.len() as u32).map(Value) {
        p.each_arg(v, |a| read[a.0 as usize] = true);
    }
    let mut saves = vec![false; p.values.len()];
    each_line(p, p.main, &mut |s| match s {
        Stmt::Set(_, v) => read[v.0 as usize] = true,
        Stmt::If { when, then, other } => match p.def(when).op {
            Op::AnyLane if p.body(other).is_empty() && idle_without(p, then, p.def(when).args[0]) => saves[when.0 as usize] = true,
            _ => read[when.0 as usize] = true,
        },
        _ => {}
    });
    saves.iter_mut().zip(&read).for_each(|(saves, &read)| *saves &= !read);
    saves
}

/// Whether a lane without `c` leaves no trace of having run `b`, and no lane in
/// it asks another what it has there.
fn idle_without(p: &Clean, b: Body, c: Value) -> bool {
    let mut alone = true;
    each_line(p, b, &mut |s| alone &= !matches!(s, Stmt::Let(v) | Stmt::Do(v) if p.def(v).op.lanes().is_some()));
    alone && p.body(b).iter().all(|&s| match s {
        Stmt::If { when, other, .. } => when == c && p.body(other).is_empty(),
        Stmt::Let(v) => {
            let reads = |a| matches!(p.access(a).what, What::Load { .. } | What::Sample { .. } | What::Gather { .. } | What::Size { .. });
            match p.def(v).op {
                Op::Access(a) => reads(a),
                op => op.pure(),
            }
        }
        _ => false,
    })
}

/// Whether it is another number in each thread of a group.
fn of_thread(i: Input) -> bool {
    matches!(i, Input::ThreadInGroup(_) | Input::DispatchThread(_) | Input::GroupIndex)
}

#[cfg(test)]
#[path = "../pairs_tests.rs"]
mod tests;
