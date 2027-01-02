//! The thread a lane runs, where a compute program looks at lanes by number.
//!
//! The console starts the threads of a group in the order of their numbers,
//! one lane after the other: lane 5 of the first wave is thread 5, and its
//! programs count on it. A bit of a ballot is taken for the number of a thread,
//! a thread reads the lane of its neighbour's number, the first lane is the
//! thread with the lowest number. D3D12 says nothing of the order, and AMD's
//! compiler does not keep it: in a group of two or three axes it lays the
//! threads out in quads, so thread 2 runs in lane 4.
//!
//! A program has no need of the thread D3D12 names, only of a number for each
//! thread of the group that no other has. So where it looks at lanes by number
//! it takes the thread's number from the lane's: the wave's first thread and
//! the lane, what the console's program found in its registers. Every lane
//! operation stays the card's own. In a group that is one wave of the size the
//! program names the number is the lane alone; elsewhere one fold of the wave
//! finds its first thread.
//!
//! A driver that starts the threads of a group of one axis in the order of
//! their numbers ([`Options::threads_in_line`]) needs neither: D3D12's own
//! number is there the wave's first thread and the lane. A group of several
//! axes is declared for it with all its threads along x, and the places along
//! the console's axes are taken out of that number. Only where the rule
//! starts: a program that looks at no lane by number keeps its axes, and the
//! driver's quads with them.
//!
//! The first thread of a wave is the lowest of its threads. A group that is one
//! wave has 0 there in any order of lanes. Where a group is several waves, of
//! the size the program names or of one the driver chooses, the waves must be
//! told apart, and D3D12 has no number for a wave: every driver known fills a
//! wave with the threads it starts one after the other, so the lowest place in
//! the driver's order is the wave's first. That order is the plain one, or
//! AMD's quads ([`Options::threads_in_quads`]).
//!
//! Held to be so, and not checked here: the lanes that run at the start of a
//! program are the first ones of the wave, with no gap.

use crate::clean::{Clean, Def, Input, Op, Scalar, Scan, Stage, Stmt, Ty, Value};
use crate::edit::replace;
use crate::write::dxil::Options;

/// Whether the operation is another with another order of lanes.
fn by_number(op: Op) -> bool {
    matches!(
        op,
        Op::LaneIndex
            | Op::CountBelow
            | Op::Ballot(_)
            | Op::FirstLane
            | Op::IsFirstLane
            | Op::LaneRuns
            | Op::LaneAt
            | Op::LaneSwizzle { .. }
            | Op::QuadSwizzle(_)
            | Op::ScanBelow(_)
    )
}

/// Whether some operation by the number of a lane gives another value with
/// another order of lanes. A read of the first lane does not where the value
/// is one for the wave. A lane asked whether its own value is the first
/// lane's gets another answer with another first lane, so that starts the
/// rule like any other read: no program of the title has it in a form where
/// the order is proven not to matter.
fn order_matters(p: &Clean) -> bool {
    p.values.iter().any(|d| match d.op {
        Op::FirstLane => !p.def(d.args[0]).uniform,
        op => by_number(op),
    })
}

fn of_thread(op: Op) -> Option<Input> {
    match op {
        Op::Input(input @ (Input::ThreadInGroup(_) | Input::DispatchThread(_) | Input::GroupIndex)) => Some(input),
        _ => None,
    }
}

/// The lines at the start of the program, as they are made.
struct Start<'a> {
    p: &'a mut Clean,
    lines: Vec<Stmt>,
}

impl Start<'_> {
    fn value(&mut self, op: Op, args: &[Value], uniform: bool) -> Value {
        let mut all = [Value::NONE; 4];
        all[..args.len()].copy_from_slice(args);
        self.p.add(Def { op, ty: Ty::U32, args: all, uniform, precise: false, place: u32::MAX })
    }

    fn make(&mut self, op: Op, args: &[Value]) -> Value {
        let uniform = args.iter().all(|&a| self.p.def(a).uniform);
        let v = self.value(op, args, uniform);
        self.lines.push(Stmt::Let(v));
        v
    }

    fn word(&mut self, bits: u32) -> Value {
        let ty = Ty::one(Scalar::U32);
        self.p.add(Def { op: Op::Constant(bits), ty, args: [Value::NONE; 4], uniform: true, precise: false, place: u32::MAX })
    }

    /// Where a driver that starts threads in quads has this thread in its
    /// order: the quads of a plane row by row, in a quad x first.
    fn started(&mut self, [x, y, _]: [u32; 3]) -> Value {
        let own: [Value; 3] = std::array::from_fn(|c| self.value(Op::Input(Input::ThreadInGroup(c as u8)), &[], false));
        let (one, two) = (self.word(1), self.word(2));
        let [half_x, half_y] = [own[0], own[1]].map(|v| self.make(Op::ShiftRight, &[v, one]));
        let [odd_x, odd_y] = [own[0], own[1]].map(|v| self.make(Op::And, &[v, one]));
        let (row, plane) = (self.word(x / 2), self.word(x * y));
        let rows = self.make(Op::IntMul, &[half_y, row]);
        let quad = self.make(Op::IntAdd, &[rows, half_x]);
        let quads = self.make(Op::ShiftLeft, &[quad, two]);
        let high = self.make(Op::ShiftLeft, &[odd_y, one]);
        let within = self.make(Op::Or, &[odd_x, high]);
        let flat = self.make(Op::Or, &[quads, within]);
        let planes = self.make(Op::IntMul, &[own[2], plane]);
        self.make(Op::IntAdd, &[planes, flat])
    }

    /// `x / by` and `x % by`, where `x` is below `by * rest`.
    fn split(&mut self, x: Value, by: u32, rest: u32) -> (Value, Value) {
        let zero = self.word(0);
        match (by, rest) {
            (1, _) => (x, zero),
            (_, 1) => (zero, x),
            _ if by.is_power_of_two() => {
                let (shift, low) = (self.word(by.trailing_zeros()), self.word(by - 1));
                (self.make(Op::ShiftRight, &[x, shift]), self.make(Op::And, &[x, low]))
            }
            _ => {
                let by = self.word(by);
                (self.make(Op::UnsignedDiv, &[x, by]), self.make(Op::UnsignedRem, &[x, by]))
            }
        }
    }
}

/// The numbers of its thread that some line of the program reads.
fn read(p: &Clean) -> Vec<(Value, Input)> {
    let mut found = std::collections::BTreeMap::new();
    let mut ask = |v: Value| {
        if let Some(input) = of_thread(p.def(v).op) {
            found.insert(v, input);
        }
    };
    for line in p.bodies.iter().flatten() {
        match *line {
            Stmt::Let(v) | Stmt::Do(v) => p.each_arg(v, &mut ask),
            Stmt::Set(_, v) | Stmt::If { when: v, .. } => ask(v),
            _ => {}
        }
    }
    found.into_iter().collect()
}

/// Whether a driver that starts threads in quads does so in such a group.
pub(crate) fn in_quads([x, y, _]: [u32; 3]) -> bool {
    x % 2 == 0 && y % 2 == 0
}

pub(super) fn run(p: &mut Clean, options: &Options) -> bool {
    let Stage::Compute { threads } = p.stage else { return false };
    let asked = read(p);
    if asked.is_empty() || !order_matters(p) {
        return false;
    }
    let all = threads.iter().product::<u32>();
    // One wave holds the whole group: the lane is the thread.
    let one_wave = options.wave_held && all <= u32::from(p.wave) && super::wave::size(p, options) == Ok(Some(p.wave));
    let one_axis = threads == [all, 1, 1];
    if !one_wave && options.threads_in_line && one_axis {
        // D3D12's own number is the wave's first thread and the lane.
        return false;
    }
    let mut s = Start { p, lines: Vec::new() };
    let number = if one_wave {
        let lane = s.value(Op::LaneIndex, &[], false);
        s.lines.push(Stmt::Let(lane));
        lane
    } else if options.threads_in_line {
        // The same threads on one axis: the driver starts them in the order of
        // their numbers, and the places along the console's axes come of the
        // number. The groups of a dispatch stay what they are.
        s.p.stage = Stage::Compute { threads: [all, 1, 1] };
        s.value(Op::Input(Input::GroupIndex), &[], false)
    } else {
        // The wave's first thread, in the order the driver starts them: the
        // lowest of its threads there.
        let lane = s.value(Op::LaneIndex, &[], false);
        s.lines.push(Stmt::Let(lane));
        let started = if options.threads_in_quads && in_quads(threads) { s.started(threads) } else { s.value(Op::Input(Input::GroupIndex), &[], false) };
        let first = s.value(Op::Reduce(Scan::UnsignedMin), &[started], true);
        s.lines.push(Stmt::Let(first));
        s.make(Op::IntAdd, &[first, lane])
    };
    let [x, y, z] = threads;
    let (row, in_x) = s.split(number, x, y * z);
    let (in_z, in_y) = s.split(row, y, z);
    let own = [in_x, in_y, in_z];
    let mut new = vec![Value::NONE; s.p.values.len()];
    for (v, input) in asked {
        new[v.0 as usize] = match input {
            Input::GroupIndex => number,
            Input::ThreadInGroup(c) => own[usize::from(c)],
            Input::DispatchThread(c) => {
                let c = usize::from(c);
                let group = s.value(Op::Input(Input::GroupId(c as u8)), &[], true);
                let count = s.word(threads[c]);
                let before = s.make(Op::IntMul, &[group, count]);
                s.make(Op::IntAdd, &[before, own[c]])
            }
            _ => unreachable!("no number of a thread"),
        };
    }
    let Start { p, lines } = s;
    replace(p, |v| new.get(v.0 as usize).copied().filter(|&to| to != Value::NONE));
    p.bodies[p.main.0 as usize].splice(0..0, lines);
    true
}

#[cfg(test)]
#[path = "threads_tests.rs"]
mod tests;
