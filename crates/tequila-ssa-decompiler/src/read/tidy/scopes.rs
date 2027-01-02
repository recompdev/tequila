//! A value read outside the statement that makes it goes through a join.

use crate::hash::Map as HashMap;

use crate::clean::{Body, Clean, Def, Join, Op, Stmt, Value};

pub fn scopes(p: &mut Clean) -> bool {
    let mut made = vec![usize::MAX; p.values.len()];
    let mut parents = vec![usize::MAX; p.bodies.len()];
    for (b, lines) in p.bodies.iter().enumerate() {
        for s in lines {
            match *s {
                Stmt::Let(v) => made[v.0 as usize] = b,
                Stmt::If { then, other, .. } => {
                    parents[then.0 as usize] = b;
                    parents[other.0 as usize] = b;
                }
                Stmt::Loop { body, .. } => parents[body.0 as usize] = b,
                _ => {}
            }
        }
    }
    let mut w = Walk { made, parents, joins: HashMap::default(), again: vec![] };
    let main = p.main;
    w.body(p, main, &mut HashMap::default());
    if w.joins.is_empty() {
        return false;
    }
    for lines in &mut p.bodies {
        let mut out = Vec::with_capacity(lines.len());
        for &s in lines.iter() {
            out.push(s);
            if let Stmt::Let(v) = s
                && let Some(&j) = w.joins.get(&v)
            {
                out.push(Stmt::Set(j, v));
            }
        }
        *lines = out;
    }
    true
}

struct Walk {
    /// Per value the body whose line makes it.
    made: Vec<usize>,
    parents: Vec<usize>,
    joins: HashMap<Value, Join>,
    /// New lines for the line being looked at.
    again: Vec<Stmt>,
}

impl Walk {
    /// `seen`: the values read back so far, in this body or one round it.
    fn body(&mut self, p: &mut Clean, b: Body, seen: &mut HashMap<Value, Value>) {
        let lines = std::mem::take(&mut p.bodies[b.0 as usize]);
        let mut out = Vec::with_capacity(lines.len());
        let mut seen = seen.clone();
        for s in lines {
            let s = match s {
                Stmt::Let(v) | Stmt::Do(v) => {
                    let mut d = *p.def(v);
                    for a in d.args.iter_mut().filter(|a| **a != Value::NONE) {
                        *a = self.seen(p, b, *a, &mut seen);
                    }
                    if let Op::Access(a) = d.op {
                        let mut access = *p.access(a);
                        access.each_value_mut(|x| *x = self.seen(p, b, *x, &mut seen));
                        p.accesses[a.0 as usize] = access;
                    }
                    p.values[v.0 as usize] = d;
                    s
                }
                Stmt::Set(j, v) => Stmt::Set(j, self.seen(p, b, v, &mut seen)),
                Stmt::If { when, then, other } => Stmt::If { when: self.seen(p, b, when, &mut seen), then, other },
                s => s,
            };
            out.append(&mut self.again);
            match s {
                Stmt::If { then, other, .. } => {
                    self.body(p, then, &mut seen);
                    self.body(p, other, &mut seen);
                }
                Stmt::Loop { body, .. } => self.body(p, body, &mut seen),
                _ => {}
            }
            out.push(s);
        }
        p.bodies[b.0 as usize] = out;
    }

    fn seen(&mut self, p: &mut Clean, b: Body, v: Value, seen: &mut HashMap<Value, Value>) -> Value {
        let home = self.made.get(v.0 as usize).copied().unwrap_or(usize::MAX);
        let mut at = b.0 as usize;
        while at != home && at != usize::MAX {
            at = self.parents[at];
        }
        if home == usize::MAX || at == home {
            return v;
        }
        if let Some(&r) = seen.get(&v) {
            return r;
        }
        let ty = p.ty(v);
        let j = *self.joins.entry(v).or_insert_with(|| {
            p.joins.push(ty);
            Join(p.joins.len() as u32 - 1)
        });
        let place = p.def(v).place;
        let r = p.add(Def { op: Op::Join(j), ty, args: [Value::NONE; 4], uniform: false, precise: false, place });
        self.again.push(Stmt::Let(r));
        seen.insert(v, r);
        r
    }
}
