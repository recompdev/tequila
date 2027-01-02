//! What a group writes, meets over and reads back.
//!
//! The console's group barrier waits for the stores that are under way, and its
//! compiler leaves only the barrier. D3D12's barrier for group memory promises
//! nothing about other memory, so the one for the device goes with it wherever
//! some lane may have stored since the group last met.
//!
//! That orders the stores and is not enough for the loads: the first cache
//! belongs to one compute unit, a group can run on two, and AMD's barrier does
//! not empty it. A load can find a line that is older than the other unit's
//! store. A `globallycoherent` view reads past that cache.
//!
//! Which views show the same bytes the program does not say. Those of one shape
//! may: buffers, or textures of as many dimensions.

use crate::clean::{AccessId, Body, Class, Clean, Def, Op, Scalar, Shape, Stage, Stmt, Ty, Value, What};
use crate::edit::each_line;

/// Lanes of the narrowest wave: a group that fits runs on one unit.
const ONE_WAVE: u32 = 32;

/// Shapes stored since the group last met, and shapes stored before that. One
/// bit for each.
#[derive(Default, Clone, Copy, PartialEq)]
struct Stored {
    now: u8,
    seen: u8,
}

impl Stored {
    fn join(&mut self, o: Stored) {
        self.now |= o.now;
        self.seen |= o.seen;
    }
}

#[derive(Default)]
struct Found {
    barriers: Vec<Value>,
    loads: Vec<AccessId>,
    /// What each loop open here may leave with, or start its next turn with.
    open: Vec<Stored>,
}

pub(super) fn run(p: &mut Clean) -> bool {
    let Stage::Compute { threads } = p.stage else { return false };
    let group = threads.iter().product::<u32>();
    // The writer names the wave of such a program, and one wave of it is the
    // whole group: its barriers are ours, the console has none.
    if group <= p.wave.into() && p.group_bytes > 0 {
        return false;
    }
    let mut found = Found::default();
    walk(p, p.main, &mut Stored::default(), &mut found);
    if group > ONE_WAVE {
        for a in &found.loads {
            p.accesses[a.0 as usize].coherent = true;
        }
    }
    let waits = each_line(p, |e, line| {
        let Stmt::Do(v) = *line else { return false };
        if !found.barriers.contains(&v) {
            return false;
        }
        let place = e.p.def(v).place;
        let def = Def { op: Op::DeviceBarrier, ty: Ty::one(Scalar::U32), args: [Value::NONE; 4], uniform: false, precise: false, place };
        let wait = e.p.add(def);
        e.line(Stmt::Do(wait));
        true
    });
    waits || !found.loads.is_empty()
}

/// A buffer, or a texture of one, two or three dimensions. `None` for a view
/// the program does not write through.
fn shape(p: &Clean, a: AccessId) -> Option<u8> {
    let r = &p.resources[p.access(a).on?.resource.0 as usize];
    (r.class == Class::Write).then_some(match r.shape {
        Shape::Texture1D { .. } => 2,
        Shape::Texture2D { .. } | Shape::Cube { .. } => 4,
        Shape::Texture3D => 8,
        _ => 1,
    })
}

fn walk(p: &Clean, b: Body, at: &mut Stored, found: &mut Found) {
    for (n, &line) in p.body(b).iter().enumerate() {
        match line {
            Stmt::Let(v) | Stmt::Do(v) => match p.def(v).op {
                Op::GroupBarrier { meets: true } => {
                    // The author's own stands beside it.
                    let own = |s: Option<&Stmt>| matches!(s, Some(Stmt::Do(w)) if p.def(*w).op == Op::DeviceBarrier);
                    let beside = n > 0 && own(p.body(b).get(n - 1)) || own(p.body(b).get(n + 1));
                    if at.now != 0 && !beside && !found.barriers.contains(&v) {
                        found.barriers.push(v);
                    }
                    *at = Stored { now: 0, seen: at.seen | at.now };
                }
                // Nobody waits here: a store may still come.
                Op::DeviceBarrier => at.seen |= at.now,
                Op::Access(a) => match (p.access(a).what, shape(p, a)) {
                    (What::Store { .. } | What::Atomic { .. }, Some(shape)) => at.now |= shape,
                    (What::Load { .. }, Some(shape)) if at.seen & shape != 0 && !found.loads.contains(&a) => found.loads.push(a),
                    _ => {}
                },
                _ => {}
            },
            Stmt::If { then, other, .. } => {
                let mut second = *at;
                walk(p, then, at, found);
                walk(p, other, &mut second, found);
                at.join(second);
            }
            Stmt::Loop { body, .. } => loop {
                let before = *at;
                found.open.push(*at);
                walk(p, body, at, found);
                at.join(found.open.pop().unwrap_or_default());
                if *at == before {
                    break;
                }
            },
            // Of any loop around: the outer ones hold what the inner ones do.
            Stmt::Break(_) | Stmt::Continue(_) => found.open.iter_mut().for_each(|o| o.join(*at)),
            Stmt::Set(..) | Stmt::Return | Stmt::Kill => {}
        }
    }
}

#[cfg(test)]
#[path = "read_back_tests.rs"]
mod tests;
