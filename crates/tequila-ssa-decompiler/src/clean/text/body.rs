//! A whole program: its head, then its lines.

use super::{Read, Reader, Text, Unread, Writer, parts, record};
use crate::clean::*;
use crate::hash::Map as HashMap;
use std::collections::BTreeSet;

/// What surrounds the body and has one line.
#[derive(PartialEq)]
struct Head {
    stage: Stage,
    wave: u8,
    float: Option<FloatMode>,
    helpers: bool,
    helpers_count: bool,
    group_bytes: Option<u32>,
    routed: Option<u32>,
}

record!(Head { stage, wave, float, helpers, helpers_count, group_bytes, routed });

/// The text of a program.
pub fn print(p: &Clean) -> String {
    let Clean {
        stage,
        wave,
        float,
        helpers,
        helpers_count,
        interface: Interface { inputs, outputs, primitives },
        root,
        resources,
        group_bytes,
        joins,
        main,
        routed,
        // These stand in the lines.
        values: _,
        accesses: _,
        bodies: _,
        turned: _,
    } = p;
    let mut w = Writer { p, out: String::from("program "), numbers: HashMap::default(), deep: 0 };
    let head = Head {
        stage: *stage,
        wave: *wave,
        float: Some(*float).filter(|f| *f != FloatMode::default()),
        helpers: *helpers,
        helpers_count: *helpers_count,
        group_bytes: Some(*group_bytes).filter(|&n| n != 0),
        routed: Some(*routed).filter(|&n| n != 0),
    };
    head.print(&mut w);
    for (word, list) in [("input ", inputs), ("output ", outputs), ("primitive ", primitives)] {
        for parameter in list {
            w.new_line();
            w.put(word);
            parameter.print(&mut w);
        }
    }
    for slot in root {
        w.new_line();
        w.put("root ");
        slot.print(&mut w);
    }
    for (n, r) in (0..).zip(resources) {
        w.new_line();
        ResourceId(n).print(&mut w);
        w.put(" = ");
        r.print(&mut w);
    }
    for (n, ty) in (0..).zip(joins) {
        w.new_line();
        Join(n).print(&mut w);
        w.put(" : ");
        ty.print(&mut w);
    }
    for v in given(p) {
        w.new_line();
        w.definition(v);
    }
    w.new_line();
    w.body(*main);
    w.put("\n");
    w.out
}

/// The values that are read, have no line, and are no plain constant.
fn given(p: &Clean) -> Vec<Value> {
    let mut found = Vec::new();
    let mut seen = vec![false; p.values.len()];
    let mut look = |v: Value| {
        let d = p.def(v);
        let plain = matches!(d.op, Op::Constant(bits) if *d == parts::constant(d.ty.scalar, bits));
        if matches!(d.op, Op::Constant(_) | Op::Input(_) | Op::Undefined) && !plain && !seen[v.0 as usize] {
            seen[v.0 as usize] = true;
            found.push(v);
        }
    };
    each_line(p, p.main, &mut |s| match s {
        Stmt::Let(v) | Stmt::Do(v) => p.each_arg(v, &mut look),
        Stmt::Set(_, v) | Stmt::If { when: v, .. } => look(v),
        _ => {}
    });
    found
}

impl Writer<'_> {
    /// `%5 = IntAdd %3 4u : u32 uniform precise @ 24`.
    fn definition(&mut self, v: Value) {
        let next = self.numbers.len() as u32;
        let n = *self.numbers.entry(v).or_insert(next);
        self.put("%");
        self.number(n);
        self.put(" = ");
        self.operation(v);
    }

    fn operation(&mut self, v: Value) {
        let Def { op, ty, args, uniform, precise, place } = *self.p.def(v);
        op.print(self);
        for a in args.into_iter().take_while(|&a| a != Value::NONE) {
            self.put(" ");
            a.print(self);
        }
        self.put(" : ");
        ty.print(self);
        self.put(if uniform { " uniform" } else { "" });
        self.put(if precise { " precise" } else { "" });
        self.put(if self.p.turned.contains(&v) { " turned" } else { "" });
        if place != u32::MAX {
            self.put(" @ ");
            self.number(place);
        }
    }

    fn body(&mut self, b: Body) {
        self.put("{");
        self.deep += 1;
        let p = self.p;
        for &line in p.body(b) {
            self.new_line();
            match line {
                Stmt::Let(v) => self.definition(v),
                Stmt::Do(v) => {
                    self.put("do ");
                    self.operation(v);
                }
                Stmt::Set(j, v) => {
                    j.print(self);
                    self.put(" <- ");
                    v.print(self);
                }
                Stmt::If { when, then, other } => {
                    self.put("if ");
                    when.print(self);
                    self.put(" ");
                    self.body(then);
                    if !p.body(other).is_empty() {
                        self.put(" else ");
                        self.body(other);
                    }
                }
                Stmt::Loop { name, body } => {
                    self.put("loop ");
                    name.print(self);
                    self.put(" ");
                    self.body(body);
                }
                Stmt::Break(name) => {
                    self.put("break ");
                    name.print(self);
                }
                Stmt::Continue(name) => {
                    self.put("continue ");
                    name.print(self);
                }
                Stmt::Return => self.put("return"),
                Stmt::Kill => self.put("kill"),
            }
        }
        self.deep -= 1;
        self.new_line();
        self.put("}");
    }
}

/// The program of a text.
pub fn parse(text: &str) -> Result<Clean, Unread> {
    let p = Clean {
        stage: Stage::Compute { threads: [1; 3] },
        wave: 0,
        float: FloatMode::default(),
        helpers: false,
        helpers_count: false,
        interface: Interface::default(),
        root: Vec::new(),
        resources: Vec::new(),
        group_bytes: 0,
        joins: Vec::new(),
        values: Vec::new(),
        accesses: Vec::new(),
        bodies: vec![Vec::new()],
        main: Body(0),
        routed: 0,
        turned: BTreeSet::new(),
    };
    let mut r = Reader { text, at: 0, before: 0, p, values: HashMap::default(), constants: HashMap::default() };
    r.expect("program")?;
    let head = Head::parse(&mut r)?;
    while r.peek() != "{" {
        let word = r.peek();
        if word.starts_with('%') {
            r.definition()?;
        } else if r.takes("input") {
            let parameter = Parameter::parse(&mut r)?;
            r.p.interface.inputs.push(parameter);
        } else if r.takes("output") {
            let parameter = Parameter::parse(&mut r)?;
            r.p.interface.outputs.push(parameter);
        } else if r.takes("primitive") {
            let parameter = Parameter::parse(&mut r)?;
            r.p.interface.primitives.push(parameter);
        } else if r.takes("root") {
            let slot = RootSlot::parse(&mut r)?;
            r.p.root.push(slot);
        } else if word.starts_with('r') {
            let ResourceId(n) = ResourceId::parse(&mut r)?;
            r.expect("=")?;
            let resource = Resource::parse(&mut r)?;
            r.next(n, r.p.resources.len())?;
            r.p.resources.push(resource);
        } else {
            let Join(n) = Join::parse(&mut r)?;
            r.expect(":")?;
            let ty = Ty::parse(&mut r)?;
            r.next(n, r.p.joins.len())?;
            r.p.joins.push(ty);
        }
    }
    let main = r.body()?;
    if !r.word().is_empty() {
        return r.fault("something behind the end of the program");
    }
    if let Some(n) = r.values.iter().filter(|(_, v)| !v.1).map(|(n, _)| n).min() {
        return r.fault(format!("%{n} is read and never made"));
    }
    let mut p = r.p;
    // The body that was read last takes the first place, as others write it.
    let lines = std::mem::take(&mut p.bodies[main.0 as usize]);
    p.bodies.pop();
    p.bodies[0] = lines;
    let Head { stage, wave, float, helpers, helpers_count, group_bytes, routed } = head;
    Ok(Clean {
        stage,
        wave,
        float: float.unwrap_or_default(),
        helpers,
        helpers_count,
        group_bytes: group_bytes.unwrap_or(0),
        routed: routed.unwrap_or(0),
        ..p
    })
}

impl Reader<'_> {
    /// Lists are written in order.
    fn next(&self, n: u32, count: usize) -> Read<()> {
        if n as usize == count { Ok(()) } else { self.fault(format!("number {n} where {count} is the next")) }
    }

    fn definition(&mut self) -> Read<Value> {
        let n = self.numbered("%")?;
        self.expect("=")?;
        let (def, turned) = self.operation()?;
        let v = match self.values.get(&n) {
            Some((_, true)) => return self.fault(format!("%{n} is made twice")),
            Some(&(v, false)) => {
                self.p.values[v.0 as usize] = def;
                v
            }
            None => self.p.add(def),
        };
        self.values.insert(n, (v, true));
        if turned {
            self.p.turned.insert(v);
        }
        Ok(v)
    }

    /// A definition, and whether the source has it the other way round.
    fn operation(&mut self) -> Read<(Def, bool)> {
        let op = Op::parse(self)?;
        let mut args = [Value::NONE; 4];
        let mut count = 0;
        while !self.takes(":") {
            let v = Value::parse(self)?;
            match args.get_mut(count) {
                Some(a) => *a = v,
                None => return self.fault("a fifth operand"),
            }
            count += 1;
        }
        let ty = Ty::parse(self)?;
        let (uniform, precise) = (self.takes("uniform"), self.takes("precise"));
        let turned = self.takes("turned");
        let place = if self.takes("@") { u32::parse(self)? } else { u32::MAX };
        Ok((Def { op, ty, args, uniform, precise, place }, turned))
    }

    fn body(&mut self) -> Read<Body> {
        self.expect("{")?;
        let mut lines = Vec::new();
        while !self.takes("}") {
            let word = self.peek();
            if word.starts_with('%') {
                lines.push(Stmt::Let(self.definition()?));
                continue;
            }
            if word.starts_with('j') {
                let j = Join::parse(self)?;
                self.expect("<-")?;
                lines.push(Stmt::Set(j, Value::parse(self)?));
                continue;
            }
            let line = match self.word() {
                "do" => {
                    let (def, turned) = self.operation()?;
                    let v = self.p.add(def);
                    if turned {
                        self.p.turned.insert(v);
                    }
                    Stmt::Do(v)
                }
                "if" => {
                    let when = Value::parse(self)?;
                    let then = self.body()?;
                    let other = if self.takes("else") { self.body()? } else { self.new_body(Vec::new()) };
                    Stmt::If { when, then, other }
                }
                "loop" => Stmt::Loop { name: Loop::parse(self)?, body: self.body()? },
                "break" => Stmt::Break(Loop::parse(self)?),
                "continue" => Stmt::Continue(Loop::parse(self)?),
                "return" => Stmt::Return,
                "kill" => Stmt::Kill,
                "" => return self.fault("the text ends inside a body"),
                other => return self.fault(format!("no line begins with {other:?}")),
            };
            lines.push(line);
        }
        Ok(self.new_body(lines))
    }

    fn new_body(&mut self, lines: Vec<Stmt>) -> Body {
        self.p.bodies.push(lines);
        Body(self.p.bodies.len() as u32 - 1)
    }
}
