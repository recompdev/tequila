//! The clean program as HLSL. An operation HLSL has no word for is written out
//! in full; a table of names given from outside may say it shorter, for a
//! compiler that knows them.
//!
//! Two texts come from here. [`print`] is for the console's compiler: near to
//! the author's source, with the idioms that compiler knows and none of the PC
//! forms. [`pc`] is for a PC compiler: the program our DXIL is made of.

mod access;
mod ask;
mod declare;
mod expr;
mod functions;
mod joined;
mod known;
mod lists;
mod mesh;
mod order;
mod pc;
mod rays;
mod shared;
mod stage;
mod vectors;

use std::cell::{Cell, RefCell};
use crate::hash::Map as HashMap;
use std::collections::BTreeSet;
use std::fmt::Write;

use declare::Told;
pub use pc::pc;

use crate::clean::{Body, Clean, Hit, Join, Op, Scalar, Stage, Stmt, Ty, Value, each_line};

/// Why a program has no text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("no HLSL for {0}")]
pub struct Unwritten(pub String);

/// Names of operations beyond HLSL: operation to a text with its operands as
/// `{0}`, `{1}` and so on.
#[derive(Debug, Clone, Default)]
pub struct Names(HashMap<String, String>);

impl Names {
    /// One name a line: the operation, a tab, the text.
    pub fn new(text: &str) -> Self {
        let lines = text.lines().filter_map(|l| l.split_once('\t'));
        Names(lines.map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect())
    }
}

impl Names {
    /// The text for a key, where the file has it.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }
}

const SWIZZLE: &str = "LaneSwizzle#";
const CUBES: [(Op, &str); 4] =
    [(Op::CubeFace, "CubeFace"), (Op::CubeS, "CubeS"), (Op::CubeT, "CubeT"), (Op::CubeMajor, "CubeMajor")];

pub fn print(p: &Clean, names: &Names) -> Result<String, Unwritten> {
    let mut p = p.clone();
    if !names.0.contains_key(SWIZZLE) && p.values.iter().any(|d| matches!(d.op, Op::LaneSwizzle { .. })) {
        super::pc_forms::lanes(&mut p);
    }
    if CUBES.iter().any(|(op, name)| !names.0.contains_key(*name) && p.values.iter().any(|d| d.op == *op)) {
        super::pc_forms::cubes(&mut p);
    }
    order::order(&mut p);
    written(&p, names, None)
}

fn written<'a>(p: &'a Clean, names: &'a Names, pc: Option<&'a pc::Pc<'a>>) -> Result<String, Unwritten> {
    // Each time the text shows more variables that are components of one.
    let mut called = joined::Called::default();
    let (w, body) = loop {
        let mut w = Writer::new(p, names, pc);
        w.shared = if pc.is_some() { vec![] } else { shared::shared(p)? };
        w.called = called.clone();
        w.widths();
        let mut body = String::new();
        w.body(p.main, 1, &mut body)?;
        called = joined::together(p, &w.put, &w.called);
        if called.len() == w.called.len() {
            break (w, body);
        }
    };
    let mut out = String::new();
    if let Some(pc) = pc {
        w.pc_declare(pc, &mut out)?;
    } else if w.small {
        out.push_str("// options: -enable-16bit-types\n");
    }
    if let Some(line) = names.0.get(&format!("wave{}", p.wave)) {
        out.push_str(line);
        out.push('\n');
    }
    if pc.is_none() {
        w.declare(&mut out)?;
    }
    if let Stage::Compute { threads: [x, y, z] } = p.stage {
        if pc.is_none() {
            let _ = writeln!(out, "[RootSignature(RS)]\n[WaveSize({})]", p.wave);
        }
        let _ = writeln!(out, "[numthreads({x}, {y}, {z})]");
        let _ = writeln!(out, "void main({})\n{{", w.inputs());
    } else if let Stage::Mesh { .. } = p.stage {
        w.open_mesh(&mut out);
    } else {
        w.open_stage(&mut out)?;
    }
    if let Some(pc) = pc {
        w.pc_start(pc, &mut out)?;
    } else {
        for l in w.join_lines() {
            let _ = writeln!(out, "    {l}");
        }
    }
    out.push_str(&w.queries());
    out.push_str(&body);
    if w.returns() != "return;" && p.body(p.main).last() != Some(&Stmt::Return) {
        let _ = writeln!(out, "    {}", w.returns());
    }
    out.push_str("}\n");
    Ok(out)
}

fn join_name(j: Join) -> String {
    format!("j{}", j.0)
}

fn scalar_name(s: Scalar) -> &'static str {
    match s {
        Scalar::Bool => "bool",
        Scalar::U32 => "uint",
        Scalar::I32 => "int",
        Scalar::F32 => "float",
        Scalar::U16 => "uint16_t",
        Scalar::I16 => "int16_t",
        Scalar::F16 => "float16_t",
    }
}

fn type_name(ty: Ty) -> String {
    let n = if ty.width == 1 { String::new() } else { ty.width.to_string() };
    format!("{}{n}", scalar_name(ty.scalar))
}

struct Writer<'a> {
    p: &'a Clean,
    names: &'a Names,
    /// For a PC compiler: what the passes found, and the host.
    pc: Option<&'a pc::Pc<'a>>,
    /// How often a value is written.
    uses: Vec<u32>,
    /// The body whose line makes it, and the only one that reads it, if so.
    made: Vec<Option<Body>>,
    read_in: Vec<Option<Body>>,
    /// Joins read somewhere.
    joined: Vec<bool>,
    /// Reads of a join that may stand for the join itself.
    alias: Vec<bool>,
    /// Sums that something is added to which the wave has once: written as
    /// plain sums the console compiler would add the two such parts first.
    kept: Vec<bool>,
    name: HashMap<Value, String>,
    /// The variables that hold several values, and how many.
    wide: HashMap<String, u8>,
    /// The joins that are components of one variable, and what was put into
    /// each of them.
    called: joined::Called,
    /// Function calls, the values they take in, and how wide the texts of
    /// those with a vector are.
    known: known::Known,
    taken: Vec<bool>,
    calls: RefCell<HashMap<String, u8>>,
    put: Vec<joined::Put>,
    small: bool,
    inputs: RefCell<BTreeSet<&'static str>>,
    /// How each resource is declared.
    told: Vec<Told>,
    /// The arrays of group memory.
    shared: Vec<shared::Shared>,
    /// Variables for descriptors of the heap, so far.
    heap: Cell<u32>,
}

impl<'a> Writer<'a> {
    fn new(p: &'a Clean, names: &'a Names, pc: Option<&'a pc::Pc<'a>>) -> Self {
        let n = p.values.len();
        let small = |t: Ty| matches!(t.scalar, Scalar::U16 | Scalar::I16 | Scalar::F16);
        let mut w = Writer {
            p,
            names,
            pc,
            uses: vec![0; n],
            made: vec![None; n],
            read_in: vec![None; n],
            joined: vec![false; p.joins.len()],
            alias: vec![false; n],
            kept: vec![false; n],
            name: HashMap::default(),
            wide: HashMap::default(),
            called: HashMap::default(),
            known: Default::default(),
            taken: vec![false; n],
            calls: Default::default(),
            put: vec![],
            small: p.bodies.iter().flatten().any(|s| {
                let (Stmt::Let(v) | Stmt::Do(v) | Stmt::Set(_, v)) = *s else { return false };
                let mut any = small(p.ty(v));
                p.each_arg(v, |a| any |= small(p.ty(a)));
                any
            }) || p.interface.inputs.iter().chain(&p.interface.outputs).any(|a| small(a.ty)),
            inputs: Default::default(),
            told: vec![],
            shared: vec![],
            heap: Cell::new(0),
        };
        w.tell();
        if let Some(pc) = pc {
            w.tell_texels(pc);
        }
        let mut read = vec![false; n];
        for (b, lines) in p.bodies.iter().enumerate() {
            let b = Body(b as u32);
            let mut used = |w: &mut Self, v: Value| {
                let i = v.0 as usize;
                w.uses[i] += 1;
                w.read_in[i] = if read[i] && w.read_in[i] != Some(b) { None } else { Some(b) };
                read[i] = true;
            };
            for s in lines {
                match *s {
                    Stmt::Let(v) | Stmt::Do(v) => {
                        if matches!(s, Stmt::Let(_)) {
                            w.made[v.0 as usize] = Some(b);
                        }
                        if let Op::Join(j) = p.def(v).op {
                            w.joined[j.0 as usize] = true;
                        }
                        p.each_arg(v, |a| used(&mut w, a));
                        w.keep_sums(v);
                    }
                    Stmt::Set(_, v) => used(&mut w, v),
                    Stmt::If { when, .. } => used(&mut w, when),
                    _ => {}
                }
            }
        }
        if pc.is_none() {
            w.know();
        }
        w.find_aliases();
        w
    }

    fn keep_sums(&mut self, v: Value) {
        let d = self.p.def(v);
        if d.op != Op::FloatAdd {
            return;
        }
        let bare = |v: Value| if self.p.def(v).op == Op::FloatNeg { self.p.def(v).args[0] } else { v };
        let once = |v: Value| self.p.def(v).uniform || self.p.constant(v).is_some();
        let (a, b) = (bare(d.args[0]), bare(d.args[1]));
        for (sum, more) in [(a, b), (b, a)] {
            let s = self.p.def(sum);
            if matches!(s.op, Op::Fused | Op::FusedZero) && once(s.args[2]) && once(more) {
                self.kept[sum.0 as usize] = true;
            }
        }
    }

    /// Written where it is read: a value with one reader in the same body that
    /// costs no line of its own.
    fn inline(&self, v: Value) -> bool {
        let i = v.0 as usize;
        let d = self.p.def(v);
        let once = self.uses[i] == 1 && self.made[i].is_some() && self.made[i] == self.read_in[i];
        self.taken[i] || d.op.pure() && !d.precise && (once || matches!(d.op, Op::Part(_) | Op::Bits) && self.short(d.args[0]))
    }

    /// Whether the text of `v` is no more than a name.
    fn short(&self, v: Value) -> bool {
        match self.p.def(v).op {
            Op::Constant(_) | Op::Input(_) | Op::Part(_) | Op::Bits => true,
            _ => !self.inline(v),
        }
    }

    /// A read of a join needs a copy only when the join changes before the
    /// last line that writes the value out.
    fn find_aliases(&mut self) {
        // The lines in text order, with the loops round each.
        let (mut order, mut loops) = (vec![], vec![]);
        flatten(self.p, self.p.main, &mut order, &mut loops);
        // Where each value is written out: at its reader's line for one that
        // is written inline.
        let mut last = vec![0usize; self.p.values.len()];
        let mut sets: Vec<Vec<usize>> = vec![Vec::new(); self.p.joins.len()];
        let mut line_of = vec![usize::MAX; self.p.values.len()];
        for (i, s) in order.iter().enumerate().rev() {
            match *s {
                Stmt::Let(v) | Stmt::Do(v) => {
                    line_of[v.0 as usize] = i;
                    let written = if self.inline(v) { last[v.0 as usize].max(i) } else { i };
                    self.p.each_arg(v, |a| last[a.0 as usize] = last[a.0 as usize].max(written));
                }
                Stmt::Set(j, v) => {
                    sets[j.0 as usize].push(i);
                    last[v.0 as usize] = last[v.0 as usize].max(i);
                }
                Stmt::If { when, .. } => last[when.0 as usize] = last[when.0 as usize].max(i),
                _ => {}
            }
        }
        for (v, d) in self.p.values.iter().enumerate() {
            let Op::Join(j) = d.op else { continue };
            let (from, to) = (line_of[v], last[v]);
            if from == usize::MAX {
                continue;
            }
            // A loop that starts after the read runs its lines again.
            let again = loops.iter().filter(|l: &&(usize, usize)| l.0 > from && l.0 <= to && to < l.1);
            let end = again.map(|l| l.1).max().unwrap_or(to);
            self.alias[v] = !sets[j.0 as usize].iter().any(|&s| s > from && s < end);
        }
    }

    fn body(&mut self, b: Body, deep: usize, out: &mut String) -> Result<(), Unwritten> {
        let lines = self.p.body(b);
        if self.pc.is_some() {
            return lines.iter().try_for_each(|&s| self.line(s, deep, out));
        }
        let barrier = |i: usize| match lines.get(i) {
            Some(&Stmt::Do(v)) => Some(self.p.def(v).op).filter(|op| matches!(op, Op::GroupBarrier { .. } | Op::DeviceBarrier)),
            _ => None,
        };
        // The group's one of a pair, and whether the group waits there.
        let both = |i: usize| match (barrier(i)?, barrier(i + 1)?) {
            (Op::GroupBarrier { meets }, Op::DeviceBarrier) | (Op::DeviceBarrier, Op::GroupBarrier { meets }) => Some(meets),
            _ => None,
        };
        for (i, &s) in lines.iter().enumerate() {
            if let Some(meets) = both(i) {
                let _ = writeln!(out, "{}AllMemoryBarrier{}();", "    ".repeat(deep), if meets { "WithGroupSync" } else { "" });
            } else if i > 0 && both(i - 1).is_some() {
                // Said with the line before.
            } else if !self.grouped(b, i, deep, out)? {
                self.line(s, deep, out)?;
            }
        }
        Ok(())
    }

    fn line(&mut self, s: Stmt, deep: usize, out: &mut String) -> Result<(), Unwritten> {
        let pad = "    ".repeat(deep);
        match s {
            Stmt::Let(v) => {
                let d = self.p.def(v);
                if self.inline(v) || matches!(d.op, Op::Join(_)) && self.alias[v.0 as usize] {
                    return Ok(());
                }
                let name = format!("v{}", self.name.len());
                if let Op::Access(a) = d.op {
                    if let Some(text) = self.unchanging(v, self.p.access(a))? {
                        self.name.insert(v, text);
                        return Ok(());
                    }
                    for l in self.access(v, self.p.access(a), Some(&name))? {
                        let _ = writeln!(out, "{pad}{l}");
                    }
                    self.wide.insert(name.clone(), d.ty.width);
                    self.name.insert(v, name);
                    return Ok(());
                }
                let answer = self.answer(v);
                if let Some(text) = answer.clone().filter(|_| self.stays(v)) {
                    if matches!(d.op, Op::Hit { hit: Hit::Any, .. }) {
                        return Ok(());
                    }
                    self.name.insert(v, text);
                    return Ok(());
                }
                let text = match answer {
                    Some(text) => (text, expr::ATOM),
                    None => self.expr(v)?,
                };
                let kept = if d.precise && self.pc.is_none() && self.rest_of(v).is_none() { "precise " } else { "" };
                let _ = writeln!(out, "{pad}{kept}{} {name} = {};", type_name(d.ty), text.0);
                self.wide.insert(name.clone(), d.ty.width);
                self.name.insert(v, name);
            }
            Stmt::Do(v) => match self.p.def(v).op {
                Op::GroupBarrier { meets } => {
                    let _ = writeln!(out, "{pad}GroupMemoryBarrier{}();", if meets { "WithGroupSync" } else { "" });
                }
                Op::DeviceBarrier => {
                    let _ = writeln!(out, "{pad}DeviceMemoryBarrier();");
                }
                Op::Access(a) => {
                    for l in self.access(v, self.p.access(a), None)? {
                        let _ = writeln!(out, "{pad}{l}");
                    }
                }
                Op::Output(n) => {
                    let _ = writeln!(out, "{pad}{}", self.output(n, self.p.def(v).args[0])?);
                }
                Op::Emit => {
                    let _ = writeln!(out, "{pad}strip.Append(o);");
                }
                Op::Cut => {
                    let _ = writeln!(out, "{pad}strip.RestartStrip();");
                }
                Op::Proceed(q) => {
                    let _ = writeln!(out, "{pad}{};", self.proceed(q));
                }
                Op::Commit(q) => {
                    let _ = writeln!(out, "{pad}q{}.CommitNonOpaqueTriangleHit();", q.0);
                }
                Op::Abort(q) => {
                    let _ = writeln!(out, "{pad}q{}.Abort();", q.0);
                }
                op => match self.mesh_line(v)? {
                    Some(line) => {
                        let _ = writeln!(out, "{pad}{line}");
                    }
                    None => return Err(Unwritten(format!("{op:?} as a line"))),
                },
            },
            // The other text groups them.
            Stmt::Set(j, v) if self.pc.is_some() && self.joined[j.0 as usize] => {
                let _ = writeln!(out, "{pad}{} = {};", join_name(j), self.as_of(v, self.p.joins[j.0 as usize].scalar, self.p.joins[j.0 as usize].width)?);
            }
            Stmt::Set(..) => {}
            Stmt::If { when, then, other } => {
                let _ = write!(out, "{pad}");
                self.branch(when, then, other, false, deep, out)?;
            }
            Stmt::Loop { name, body } => {
                if self.walk(name, body, deep, out)? {
                    return Ok(());
                }
                let mut outer = false;
                each_line(self.p, body, &mut |s| {
                    outer |= matches!(s, Stmt::Break(l) | Stmt::Continue(l) if l != name && !inside(self.p, body, l));
                });
                if outer {
                    return Err(Unwritten("a jump out of two loops".into()));
                }
                let _ = writeln!(out, "{pad}for (;;)\n{pad}{{");
                self.body(body, deep + 1, out)?;
                let _ = writeln!(out, "{pad}}}");
            }
            Stmt::Break(_) => {
                let _ = writeln!(out, "{pad}break;");
            }
            Stmt::Continue(_) => {
                let _ = writeln!(out, "{pad}continue;");
            }
            Stmt::Return => {
                let _ = writeln!(out, "{pad}{}", self.returns());
            }
            Stmt::Kill => {
                let _ = writeln!(out, "{pad}discard;");
            }
        }
        Ok(())
    }

    /// `chained`: behind an `else`.
    fn branch(&mut self, when: Value, then: Body, other: Body, chained: bool, deep: usize, out: &mut String) -> Result<(), Unwritten> {
        let pad = "    ".repeat(deep);
        let turned = self.p.body(then).is_empty();
        let text = if turned { self.opposite(when)? } else { self.text(when, expr::CHOICE)? };
        let (first, second) = if turned { (other, then) } else { (then, other) };
        let _ = writeln!(out, "if ({text})\n{pad}{{");
        self.body(first, deep + 1, out)?;
        let _ = writeln!(out, "{pad}}}");
        // After a jump the rest needs no `else`; behind another `else` it would
        // stand after both, and run after the first of them too.
        let jumps = !chained && matches!(
            self.p.body(first).last(),
            Some(Stmt::Break(_) | Stmt::Continue(_) | Stmt::Return)
        );
        match *self.p.body(second) {
            [] => Ok(()),
            _ if jumps => self.body(second, deep, out),
            [Stmt::If { when, then, other }] => {
                let _ = write!(out, "{pad}else ");
                self.branch(when, then, other, true, deep, out)
            }
            _ => {
                let _ = writeln!(out, "{pad}else\n{pad}{{");
                self.body(second, deep + 1, out)?;
                let _ = writeln!(out, "{pad}}}");
                Ok(())
            }
        }
    }
}

fn inside(p: &Clean, body: Body, name: crate::clean::Loop) -> bool {
    let mut found = false;
    each_line(p, body, &mut |s| found |= matches!(s, Stmt::Loop { name: l, .. } if l == name));
    found
}

/// The lines in the order of the text; per loop its first and last line.
fn flatten(p: &Clean, b: Body, order: &mut Vec<Stmt>, loops: &mut Vec<(usize, usize)>) {
    for &s in p.body(b) {
        order.push(s);
        match s {
            Stmt::If { then, other, .. } => {
                flatten(p, then, order, loops);
                flatten(p, other, order, loops);
            }
            Stmt::Loop { body, .. } => {
                let start = order.len();
                flatten(p, body, order, loops);
                loops.push((start, order.len()));
            }
            _ => {}
        }
    }
}
