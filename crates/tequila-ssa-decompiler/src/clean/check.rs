//! Proves that a clean program keeps its own rules.

mod stage;

use super::{Access, Address, Body, Clean, Def, Element, Join, Level, Loop, Op, Scalar, Shape, Stage, Stmt, Ty, Value, What};

/// The first rule broken, and by which value where there is one.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{rule} (value {value:?})")]
pub struct Broken {
    pub rule: &'static str,
    pub value: Option<Value>,
}

type Checked = Result<(), Broken>;

fn broken(rule: &'static str, value: impl Into<Option<Value>>) -> Broken {
    Broken { rule, value: value.into() }
}

pub fn check(p: &Clean) -> Checked {
    stage::interface(p)?;
    let mut c = Checker {
        p,
        made: vec![false; p.values.len()],
        scope: Vec::new(),
        used: vec![false; p.bodies.len()],
        loops: Vec::new(),
    };
    c.body(p.main)?;
    if matches!(p.stage, Stage::Mesh { .. }) { stage::counts(p) } else { Ok(()) }
}

struct Checker<'a> {
    p: &'a Clean,
    /// Made by a line that every way here passes.
    made: Vec<bool>,
    /// Those lines' values, in order.
    scope: Vec<Value>,
    used: Vec<bool>,
    loops: Vec<Loop>,
}

fn needs_no_line(op: Op) -> bool {
    matches!(op, Op::Constant(_) | Op::Input(_) | Op::Undefined)
}

impl Checker<'_> {
    fn body(&mut self, b: Body) -> Checked {
        let used = self.used.get_mut(b.0 as usize).ok_or(broken("a body that does not exist", None))?;
        if std::mem::replace(used, true) {
            return Err(broken("a body with two places", None));
        }
        let start = self.scope.len();
        let lines = self.p.body(b);
        for (n, &s) in lines.iter().enumerate() {
            self.line(s)?;
            let leaves = matches!(s, Stmt::Break(_) | Stmt::Continue(_) | Stmt::Return);
            if leaves && n + 1 < lines.len() {
                return Err(broken("a line nothing reaches", None));
            }
        }
        for v in self.scope.drain(start..) {
            self.made[v.0 as usize] = false;
        }
        Ok(())
    }

    fn line(&mut self, s: Stmt) -> Checked {
        match s {
            Stmt::Let(v) => {
                self.definition(v)?;
                if needs_no_line(self.p.def(v).op) {
                    return Err(broken("a line for a constant or an input", v));
                }
                if std::mem::replace(&mut self.made[v.0 as usize], true) {
                    return Err(broken("a value made twice", v));
                }
                self.scope.push(v);
            }
            Stmt::Do(v) => {
                self.definition(v)?;
                let effect = match self.p.def(v).op {
                    Op::Access(a) => self.p.access(a).acts(),
                    op => op.info().effect,
                };
                if !effect {
                    return Err(broken("a line for an effect that has none", v));
                }
            }
            Stmt::Set(j, v) => {
                self.read(v)?;
                if self.join(j)? != self.p.ty(v) {
                    return Err(broken("a join set to another type", v));
                }
            }
            Stmt::If { when, then, other } => {
                self.condition(when)?;
                self.body(then)?;
                self.body(other)?;
            }
            Stmt::Loop { name, body } => {
                if self.loops.contains(&name) {
                    return Err(broken("two loops of one name", None));
                }
                self.loops.push(name);
                self.body(body)?;
                self.loops.pop();
            }
            Stmt::Break(l) | Stmt::Continue(l) => {
                if !self.loops.contains(&l) {
                    return Err(broken("a break or continue outside its loop", None));
                }
            }
            Stmt::Kill if !matches!(self.p.stage, Stage::Pixel { .. }) => {
                return Err(broken("the end of a pixel in a program that has none", None));
            }
            Stmt::Return | Stmt::Kill => {}
        }
        Ok(())
    }

    fn join(&self, j: Join) -> Result<Ty, Broken> {
        self.p.joins.get(j.0 as usize).copied().ok_or(broken("a join that does not exist", None))
    }

    fn read(&self, v: Value) -> Checked {
        let d = self.p.values.get(v.0 as usize).ok_or(broken("a value that does not exist", v))?;
        if let Op::Input(input) = d.op {
            return self.input(v, d, input);
        }
        if needs_no_line(d.op) || self.made[v.0 as usize] {
            return Ok(());
        }
        Err(broken("a value read before it is made, or outside the block that makes it", v))
    }

    fn condition(&self, v: Value) -> Checked {
        self.read(v)?;
        if self.p.ty(v) == Ty::BOOL { Ok(()) } else { Err(broken("a condition that is no bool", v)) }
    }

    fn definition(&self, v: Value) -> Checked {
        let d = self.p.values.get(v.0 as usize).ok_or(broken("a value that does not exist", v))?;
        let n = d.args.iter().take_while(|&&a| a != Value::NONE).count();
        if d.args[n..].iter().any(|&a| a != Value::NONE) {
            return Err(broken("a gap between the operands", v));
        }
        let expected = d.op.arity().unwrap_or(usize::from(d.ty.width));
        if n != expected {
            return Err(broken("a wrong number of operands", v));
        }
        for &a in &d.args[..n] {
            self.read(a)?;
        }
        if !(1..=4).contains(&d.ty.width) {
            return Err(broken("a width that is not 1 to 4", v));
        }
        self.of_stage(v, d)?;
        match d.op {
            Op::Join(j) if self.join(j)? != d.ty => Err(broken("a join read as another type", v)),
            Op::Access(a) => {
                let a = self.p.accesses.get(a.0 as usize).ok_or(broken("an access that does not exist", v))?;
                self.access(v, a)
            }
            _ => self.types(v, d, &d.args[..n]),
        }
    }

    /// Operands and result against the table of operations. An operand of one
    /// component serves all of a wider result.
    fn types(&self, v: Value, d: &Def, args: &[Value]) -> Checked {
        let ty = |k: usize| self.p.ty(args[k]);
        let wrong = |rule| Err(broken(rule, v));
        let info = d.op.info();
        let first = args.first().map_or(d.ty.scalar, |&a| self.p.ty(a).scalar);
        for (&a, kind) in args.iter().zip(info.takes) {
            let Ty { scalar, width } = self.p.ty(a);
            if !kind.takes(scalar, d.ty.scalar, first) {
                return wrong("an operand of a type the operation does not take");
            }
            if width != d.ty.width && width != 1 && !matches!(d.op, Op::Part(_)) {
                return wrong("an operand of another width");
            }
        }
        if !info.gives.takes(d.ty.scalar, d.ty.scalar, first) {
            return wrong("a result of a type the operation does not give");
        }
        match d.op {
            Op::Vector if args.iter().any(|&a| self.p.ty(a) != Ty::one(d.ty.scalar)) => wrong("a vector of other parts"),
            Op::Part(n) if n >= ty(0).width || d.ty.width != 1 => wrong("a part that is not there"),
            Op::Reduce(how) | Op::ScanBelow(how) if first == Scalar::Bool || how.on_floats() != first.is_float() => {
                wrong("a fold of another kind of number")
            }
            Op::Hit { hit, .. } if d.ty != Ty::one(hit.scalar()) => wrong("a part of a hit read as another type"),
            Op::Ballot(word) if word > 1 => wrong("a word past the lanes of a wave"),
            Op::Bits if ty(0).width != d.ty.width || first.bits() != d.ty.scalar.bits() => wrong("bits of another size"),
            _ => Ok(()),
        }
    }

    fn access(&self, v: Value, a: &Access) -> Checked {
        let mut all = Ok(());
        a.each_value(|x| {
            if all.is_ok() {
                all = self.read(x);
            }
        });
        all?;
        if let Some(b) = a.on {
            let r = self.p.resources.get(b.resource.0 as usize).ok_or(broken("a resource that does not exist", v))?;
            if a.field.is_some_and(|f| r.layout.get(f as usize).is_none()) {
                return Err(broken("a field that does not exist", v));
            }
            if let Address::Texel(at) = a.at {
                self.texel(v, a, r.shape, &at)?;
            }
        }
        let (index, byte) = match a.at {
            Address::Bytes(o) => (None, o.value),
            Address::Element { index, byte } => (Some(index), byte.value),
            _ => (None, None),
        };
        if [index, byte].into_iter().flatten().any(|x| matches!(self.p.ty(x).scalar, Scalar::F16 | Scalar::F32 | Scalar::Bool)) {
            return Err(broken("an address that is no whole number", v));
        }
        if let What::Trace(t) = a.what {
            let words = [Some(t.mask), t.more, t.limit].into_iter().flatten().all(|v| self.p.ty(v) == Ty::U32);
            let scene = a.on.is_some_and(|b| self.p.resources[b.resource.0 as usize].shape == Shape::Scene);
            if !words || !scene || t.ray.iter().any(|&v| self.p.ty(v) != Ty::one(Scalar::F32)) {
                return Err(broken("a ray of other parts", v));
            }
        }
        if a.on.is_none() && !matches!(a.at, Address::Bytes(_)) {
            return Err(broken("group memory without a byte address", v));
        }
        if let What::Store { data, .. } | What::Atomic { data, .. } = a.what
            && self.p.ty(data).scalar == Scalar::Bool
        {
            return Err(broken("a condition stored to memory", data));
        }
        if let Some(b) = a.on {
            let long = self.p.resources[b.resource.0 as usize].element == Element::Long;
            let fits = match a.what {
                What::Atomic { data, against, .. } => {
                    let two = |ty: Ty| ty.width == 2 && ty.scalar.bits() == 32;
                    let mut all = [Some(v), Some(data), against].into_iter().flatten().map(|x| self.p.ty(x));
                    if long { all.all(two) } else { all.all(|ty| ty.width == 1) }
                }
                _ => !long,
            };
            if !fits {
                return Err(broken("an atomic of numbers of another size", v));
            }
        }
        Ok(())
    }

    /// The coordinates of an access to `shape`, and what a sample adds.
    fn texel(&self, v: Value, a: &Access, shape: Shape, at: &[Option<Value>; 4]) -> Checked {
        let count = |list: &[Option<Value>]| {
            let n = list.iter().take_while(|v| v.is_some()).count();
            list[n..].iter().all(|v| v.is_none()).then_some(n)
        };
        let how = a.sampling();
        // The lod of a texture has nothing to do with its slice.
        let coordinates = count(at).is_some_and(|n| {
            n == shape.coordinates() || matches!(a.what, What::Lod { .. }) && n == shape.axes()
        });
        if !coordinates {
            return Err(broken("coordinates of another shape", v));
        }
        let one = |x: &Value, float: bool| {
            let Ty { scalar, width } = self.p.ty(*x);
            width == 1 && if float { scalar == Scalar::F32 } else { matches!(scalar, Scalar::U32 | Scalar::I32) }
        };
        if !at.iter().flatten().all(|x| one(x, how.is_some())) {
            return Err(broken("coordinates of another type", v));
        }
        let Some(how) = how else { return Ok(()) };
        let sampler = self.p.resources.get(how.sampler.resource.0 as usize);
        if !matches!(sampler, Some(r) if r.shape == Shape::Sampler { compares: how.against.is_some() }) {
            return Err(broken("a sampler of another kind", v));
        }
        let mut floats: Vec<Value> = how.against.into_iter().chain(how.least).collect();
        match how.level {
            Level::Implicit | Level::Zero => {}
            Level::Bias(x) | Level::Exact(x) => floats.push(x),
            Level::Slopes(all) if count(&all) == Some(2 * shape.axes()) => floats.extend(all.iter().flatten()),
            Level::Slopes(_) => return Err(broken("slopes of another shape", v)),
        }
        if !floats.iter().all(|x| one(x, true)) || !how.offset.iter().flatten().all(|x| one(x, false)) {
            return Err(broken("a level or an offset of another type", v));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
