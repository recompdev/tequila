//! Walking a clean program line by line to change it.

use crate::clean::{Clean, Def, Op, Scalar, Stmt, Ty, Value};

/// The place before the line that is looked at: new lines go there.
pub struct Edit<'a> {
    pub p: &'a mut Clean,
    /// The number of the body the line is in.
    pub body: usize,
    lines: Vec<Stmt>,
    keep: bool,
}

impl Edit<'_> {
    /// Makes a value in front of the line. It is one for the wave where its
    /// operands are, and stands for the console instruction of `for_`, as
    /// `precise` as that is.
    pub fn make(&mut self, op: Op, ty: Ty, args: &[Value], for_: Value) -> Value {
        let def = self.def(op, ty, args, for_);
        let v = self.p.add(def);
        self.lines.push(Stmt::Let(v));
        v
    }

    /// The same without its line, to put in place of another definition.
    pub fn def(&self, op: Op, ty: Ty, args: &[Value], for_: Value) -> Def {
        debug_assert!(op.pure());
        let mut all = [Value::NONE; 4];
        all[..args.len()].copy_from_slice(args);
        let uniform = args.iter().all(|&a| self.p.def(a).uniform);
        let &Def { place, precise, .. } = self.p.def(for_);
        Def { op, ty, args: all, uniform, precise, place }
    }

    /// The value of an operation that asks more than its operands, in front of
    /// the line.
    pub fn effect(&mut self, def: Def) -> Value {
        let v = self.p.add(def);
        self.lines.push(Stmt::Let(v));
        v
    }

    /// A line in front of the line.
    pub fn line(&mut self, s: Stmt) {
        self.lines.push(s);
    }

    /// Leaves the line itself out.
    pub fn drop_line(&mut self) {
        self.keep = false;
    }

    /// A constant of one component; it needs no line.
    pub fn constant(&mut self, scalar: Scalar, bits: u32) -> Value {
        let (op, ty) = (Op::Constant(bits), Ty::one(scalar));
        let def = Def { op, ty, args: [Value::NONE; 4], uniform: true, precise: false, place: u32::MAX };
        self.p.add(def)
    }
}

/// Calls `f` with every line, which it may change and put lines before;
/// whether `f` said once that it did.
pub fn each_line(p: &mut Clean, mut f: impl FnMut(&mut Edit, &mut Stmt) -> bool) -> bool {
    let mut changed = false;
    let mut spare = Vec::new();
    for b in 0..p.bodies.len() {
        let old = std::mem::take(&mut p.bodies[b]);
        let mut edit = Edit { p, body: b, lines: spare, keep: true };
        for &(mut line) in &old {
            changed |= f(&mut edit, &mut line);
            if std::mem::replace(&mut edit.keep, true) {
                edit.lines.push(line);
            }
        }
        let lines = edit.lines;
        p.bodies[b] = lines;
        spare = old;
        spare.clear();
    }
    changed
}

/// Puts `other(v)` in place of every value it names one for, and takes the
/// line of `v` away; whether there was one.
pub(crate) fn replace(p: &mut Clean, other: impl Fn(Value) -> Option<Value>) -> bool {
    let mut changed = false;
    let last = |mut v: Value| {
        while let Some(w) = other(v) {
            v = w;
        }
        v
    };
    for b in 0..p.bodies.len() {
        let mut lines = std::mem::take(&mut p.bodies[b]);
        lines.retain(|s| !matches!(*s, Stmt::Let(v) if other(v).is_some()));
        for s in &mut lines {
            match s {
                Stmt::Let(v) | Stmt::Do(v) => {
                    let mut d = *p.def(*v);
                    d.args.iter_mut().filter(|a| **a != Value::NONE).for_each(|a| {
                        changed |= last(*a) != *a;
                        *a = last(*a);
                    });
                    if let Op::Access(a) = d.op {
                        p.accesses[a.0 as usize].each_value_mut(|a| {
                            changed |= last(*a) != *a;
                            *a = last(*a);
                        });
                    }
                    p.values[v.0 as usize] = d;
                }
                Stmt::Set(_, v) | Stmt::If { when: v, .. } => {
                    changed |= last(*v) != *v;
                    *v = last(*v);
                }
                _ => {}
            }
        }
        p.bodies[b] = lines;
    }
    changed
}
