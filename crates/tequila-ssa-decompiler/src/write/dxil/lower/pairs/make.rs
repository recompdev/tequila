//! The program in pairs as it grows: the lines of the body at hand, and what
//! of the console's program each value stands for.

use super::HALF;
use super::plan::Plan;
use crate::clean::{Body, Clean, Def, Input, Join, Loop, Op, Scalar, Stage, Stmt, Ty, Value};
use std::collections::BTreeMap;

/// Of each half, the condition that its lane runs the lines at hand. `None`:
/// it does wherever the lane of the card is.
pub(super) type On = [Option<Value>; 2];

/// Both halves. Lane `n` of the card is lane `n + 32 * half` of the console.
pub(super) const HALVES: [usize; 2] = [0, 1];

pub(super) struct Make<'a> {
    pub old: &'a Clean,
    pub plan: Plan,
    pub order: super::order::Order<'a>,
    pub new: Clean,
    pub lines: Vec<Stmt>,
    /// By the console's value, of each half.
    values: Vec<[Value; 2]>,
    joins: Vec<[Join; 2]>,
    /// By the console's number of a thread.
    pub threads: Vec<(Input, [Value; 2])>,
    constants: BTreeMap<(u8, u32), Value>,
    /// By the name of a loop of the pair, the console's loop it stands for.
    pub loops: Vec<Loop>,
    /// How many lines of the console's program read each value.
    pub reads: Vec<u32>,
    /// The card has the whole group in one wave.
    pub one_wave: bool,
    /// The console's line at hand.
    pub place: u32,
}

impl<'a> Make<'a> {
    pub fn new(old: &'a Clean, order: super::order::Order<'a>, plan: Plan) -> Self {
        let mut new = Clean {
            values: Vec::with_capacity(3 * old.values.len()),
            joins: Vec::new(),
            accesses: Vec::with_capacity(2 * old.accesses.len()),
            bodies: vec![Vec::new()],
            main: Body(0),
            wave: HALF as u8,
            turned: Default::default(),
            ..old.clone()
        };
        let mut joins = Vec::with_capacity(old.joins.len());
        for (&ty, &one) in old.joins.iter().zip(&plan.one_join) {
            let a = join(&mut new, ty);
            joins.push([a, if one { a } else { join(&mut new, ty) }]);
        }
        Make {
            old,
            plan,
            order,
            new,
            lines: Vec::new(),
            values: vec![[Value::NONE; 2]; old.values.len()],
            joins,
            threads: Vec::new(),
            constants: BTreeMap::new(),
            loops: Vec::new(),
            reads: super::runs::reads(old, old.body(old.main)),
            one_wave: false,
            place: u32::MAX,
        }
    }

    pub fn joins(&self, j: Join) -> [Join; 2] {
        self.joins[j.0 as usize]
    }

    pub fn join(&mut self, ty: Ty) -> Join {
        join(&mut self.new, ty)
    }

    /// The name of a new loop that stands for `old`.
    pub fn loop_name(&mut self, old: Loop) -> Loop {
        self.loops.push(old);
        Loop(self.loops.len() as u32 - 1)
    }

    /// What `v` is in each half.
    pub fn of(&mut self, v: Value) -> [Value; 2] {
        let known = self.values[v.0 as usize];
        if known[0] != Value::NONE || known[1] != Value::NONE {
            return known;
        }
        let d = *self.old.def(v);
        let new = match d.op {
            Op::Input(i) if super::of_thread(i) => {
                self.threads.iter().find(|(of, _)| *of == i).expect("a number of the thread is made at the start").1
            }
            // It has no line.
            op => {
                debug_assert!(matches!(op, Op::Constant(_) | Op::Input(_) | Op::Undefined), "read before it is made");
                [self.new.add(d); 2]
            }
        };
        self.values[v.0 as usize] = new;
        new
    }

    pub fn is(&mut self, v: Value, new: [Value; 2]) {
        self.values[v.0 as usize] = new;
    }

    /// `v` in one half: the other keeps what it has.
    pub fn is_in(&mut self, v: Value, half: usize, new: Value) {
        self.values[v.0 as usize][half] = new;
    }

    pub fn add(&mut self, op: Op, ty: Ty, args: &[Value]) -> Value {
        let mut all = [Value::NONE; 4];
        all[..args.len()].copy_from_slice(args);
        self.new.add(Def { op, ty, args: all, uniform: false, precise: false, place: self.place })
    }

    /// A value, with its line.
    pub fn make(&mut self, op: Op, ty: Ty, args: &[Value]) -> Value {
        let v = self.add(op, ty, args);
        self.lines.push(Stmt::Let(v));
        v
    }

    pub fn word(&mut self, bits: u32) -> Value {
        self.constant(Scalar::U32, bits)
    }

    pub fn constant(&mut self, scalar: Scalar, bits: u32) -> Value {
        if let Some(&v) = self.constants.get(&(scalar as u8, bits)) {
            return v;
        }
        let v = self.add(Op::Constant(bits), Ty::one(scalar), &[]);
        self.constants.insert((scalar as u8, bits), v);
        v
    }

    pub fn bool(&mut self, op: Op, args: &[Value]) -> Value {
        self.make(op, Ty::BOOL, args)
    }

    pub fn u32(&mut self, op: Op, a: Value, b: u32) -> Value {
        let b = self.word(b);
        self.make(op, Ty::U32, &[a, b])
    }

    pub fn select(&mut self, when: Value, a: Value, b: Value) -> Value {
        if a == b {
            return a;
        }
        let Ty { width, .. } = self.new.ty(a);
        let ty = Ty { width: width.max(self.new.ty(b).width), ..self.new.ty(a) };
        self.make(Op::Select, ty, &[when, a, b])
    }

    /// `on` and `v`.
    pub fn both(&mut self, on: Option<Value>, v: Value) -> Value {
        match on {
            None => v,
            Some(on) => self.bool(Op::BoolAnd, &[on, v]),
        }
    }

    /// The condition written out.
    pub fn whether(&mut self, on: Option<Value>) -> Value {
        on.unwrap_or_else(|| self.constant(Scalar::Bool, 1))
    }

    /// Some lane of the pair; `None`: always.
    pub fn some(&mut self, on: On) -> Option<Value> {
        let [Some(a), Some(b)] = on else { return None };
        Some(if a == b { a } else { self.bool(Op::BoolOr, &[a, b]) })
    }

    pub fn read(&mut self, j: Join) -> Value {
        let ty = self.new.joins[j.0 as usize];
        self.make(Op::Join(j), ty, &[])
    }

    pub fn set(&mut self, j: Join, v: Value) {
        self.lines.push(Stmt::Set(j, v));
    }

    /// The lines `f` makes, as a body of their own.
    pub fn body<R>(&mut self, f: impl FnOnce(&mut Self) -> Result<R, String>) -> Result<Body, String> {
        let round = std::mem::take(&mut self.lines);
        let done = f(self);
        let lines = std::mem::replace(&mut self.lines, round);
        done?;
        self.new.bodies.push(lines);
        Ok(Body(self.new.bodies.len() as u32 - 1))
    }

    /// The lines `f` makes, where `on` holds.
    pub fn where_on(&mut self, on: Option<Value>, f: impl FnOnce(&mut Self) -> Result<(), String>) -> Result<(), String> {
        let Some(when) = on else { return f(self) };
        let then = self.body(f)?;
        let other = self.body(|_| Ok(()))?;
        self.lines.push(Stmt::If { when, then, other });
        Ok(())
    }

    /// The group of the card and the numbers of the two threads of its lane.
    /// The conditions that both are there: a last wave may be short.
    pub fn start(&mut self, threads: [u32; 3]) -> On {
        let all = threads.iter().product::<u32>();
        let lanes = all / 64 * HALF + (all % 64).min(HALF);
        self.one_wave = lanes <= HALF;
        self.new.stage = Stage::Compute { threads: [lanes, 1, 1] };
        let me = self.add(Op::Input(Input::GroupIndex), Ty::U32, &[]);
        let first = if all <= 64 {
            me
        } else {
            let waves = self.u32(Op::And, me, !31);
            self.make(Op::IntAdd, Ty::U32, &[me, waves])
        };
        let numbers = [first, self.u32(Op::IntAdd, first, HALF)];
        let on = (!all.is_multiple_of(64)).then(|| {
            let all = self.word(all);
            self.bool(Op::Compare(crate::clean::Compare::UnsignedLt), &[numbers[1], all])
        });
        let [x, y, z] = threads;
        let own = numbers.map(|n| {
            let (rest, own_x) = self.split(n, x, y * z);
            let (own_z, own_y) = self.split(rest, y, z);
            [own_x, own_y, own_z]
        });
        self.threads.push((Input::GroupIndex, numbers));
        for c in 0..3u8 {
            let own = own.map(|own| own[c as usize]);
            self.threads.push((Input::ThreadInGroup(c), own));
            let group = self.add(Op::Input(Input::GroupId(c)), Ty::U32, &[]);
            let before = self.u32(Op::IntMul, group, threads[c as usize]);
            let all = own.map(|own| self.make(Op::IntAdd, Ty::U32, &[before, own]));
            self.threads.push((Input::DispatchThread(c), all));
        }
        [None, on]
    }

    /// `n / by` and `n % by`, where `n` is below `by * rest`.
    fn split(&mut self, n: Value, by: u32, rest: u32) -> (Value, Value) {
        match (by, rest) {
            (1, _) => (n, self.word(0)),
            (_, 1) => (self.word(0), n),
            _ if by.is_power_of_two() => (self.u32(Op::ShiftRight, n, by.trailing_zeros()), self.u32(Op::And, n, by - 1)),
            _ => (self.u32(Op::UnsignedDiv, n, by), self.u32(Op::UnsignedRem, n, by)),
        }
    }
}

fn join(p: &mut Clean, ty: Ty) -> Join {
    p.joins.push(ty);
    Join(p.joins.len() as u32 - 1)
}
