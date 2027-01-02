//! The text for a PC compiler: the program after the same passes as our DXIL
//! ([`crate::write::dxil::lowered`]), bound as the host says, one plain
//! operation a value. What stands here is only how a line is spelled. The text
//! for the console's compiler is another matter: it is near to the author's
//! source, and gets none of this.

mod access;
mod expr;

use super::*;
use crate::clean::{Binding, Class, ResourceId, RootKind, Shape, What};
use crate::write::dxil::{
    Host, Lowered, Options, Place, Refused, Register, Says, Slot, StartWords, Texel, comes_wide, lowered, no_rule,
};

/// `program` as HLSL for the PC compiler. The first line has the options that
/// go with it: without `-Gis` a compiler may reorder sums as our DXIL never
/// lets the driver do.
pub fn pc(program: &Clean, host: &dyn Host, options: &Options) -> Result<String, Refused> {
    let mut p = program.clone();
    let Lowered { says, places, from_zero, texels } = lowered(&mut p, host, options)?;
    let stage = p.stage;
    for a in &mut p.interface.inputs {
        if comes_wide(a, stage) {
            a.ty.scalar = Scalar::F32;
        }
    }
    let scene = |r: &crate::clean::Resource| r.shape == Shape::Scene;
    let chosen = p.accesses.iter().find_map(|a| {
        let What::Trace(t) = a.what else { return None };
        a.on.filter(|on| on.index.is_some() && scene(&p.resources[on.resource.0 as usize])).map(|_| t.query)
    });
    let pc = Pc { host, says, places, from_zero, texels, unset: unset(&p), group: group_unit(&p), chosen };
    written(&p, &Names::default(), Some(&pc)).or_else(|Unwritten(what)| no_rule(format!("{what} in the PC text"), u32::MAX))
}

pub(super) struct Pc<'a> {
    host: &'a dyn Host,
    pub says: Says,
    places: Vec<Option<Place>>,
    from_zero: Vec<bool>,
    texels: Vec<Texel>,
    /// Reads of a join on a way where nothing was stored in it: 0.
    unset: Vec<bool>,
    /// The bytes of an element of group memory.
    group: u32,
    /// The query whose scene is in a slot the program computes: it is traced
    /// only where the slot holds one, and says no to every question elsewhere.
    pub chosen: Option<crate::clean::Query>,
}

/// A view a line can use.
#[derive(Default)]
pub(super) struct View {
    pub name: String,
    /// The bytes in front of the console's first one.
    start: Option<String>,
    pub scene: Option<String>,
    /// The bytes of an element, where only the descriptor says them.
    element: Option<String>,
}

fn unset(p: &Clean) -> Vec<bool> {
    /// Whether control comes to the end of the body.
    fn walk(p: &Clean, b: Body, some: &mut Vec<bool>, out: &mut [bool]) -> bool {
        for &s in p.body(b) {
            match s {
                Stmt::Let(v) => {
                    if let Op::Join(j) = p.def(v).op {
                        out[v.0 as usize] = !some[j.0 as usize];
                    }
                }
                Stmt::Set(j, _) => some[j.0 as usize] = true,
                Stmt::If { then, other, .. } => {
                    let (mut a, mut b) = (some.clone(), some.clone());
                    let ends = [walk(p, then, &mut a, out), walk(p, other, &mut b, out)];
                    let none = vec![false; a.len()];
                    let (a, b) = (if ends[0] { &a } else { &none }, if ends[1] { &b } else { &none });
                    some.iter_mut().zip(a.iter().zip(b)).for_each(|(s, (a, b))| *s = *a || *b);
                    if ends == [false; 2] {
                        return false;
                    }
                }
                Stmt::Loop { body, .. } => {
                    each_line(p, body, &mut |s| {
                        if let Stmt::Set(j, _) = s {
                            some[j.0 as usize] = true;
                        }
                    });
                    walk(p, body, &mut some.clone(), out);
                }
                Stmt::Break(_) | Stmt::Continue(_) | Stmt::Return => return false,
                _ => {}
            }
        }
        true
    }
    let mut out = vec![false; p.values.len()];
    walk(p, p.main, &mut vec![false; p.joins.len()], &mut out);
    out
}

/// Group memory is words or halves, as all its accesses are.
fn group_unit(p: &Clean) -> u32 {
    let of = |d: &crate::clean::Def| {
        let Op::Access(a) = d.op else { return None };
        let a = p.access(a);
        let ty = if let What::Store { data, .. } | What::Atomic { data, .. } = a.what { p.ty(data) } else { d.ty };
        a.on.is_none().then_some(ty.scalar.bits() / 8)
    };
    let mut unit = 4;
    each_line(p, p.main, &mut |s| {
        if let Stmt::Let(v) | Stmt::Do(v) = s {
            unit = of(p.def(v)).unwrap_or(unit);
        }
    });
    unit
}

fn register(letter: char, r: Register) -> String {
    format!("{letter}{}_{}", r.index, r.space)
}

/// The resources, the start of `main` and the joins.
impl Writer<'_> {
    /// How each texture is declared: the kind is the shared answer, the size
    /// that of its lines.
    pub(super) fn tell_texels(&mut self, pc: &Pc) {
        let mut half = vec![true; self.told.len()];
        for d in &self.p.values {
            let Op::Access(a) = d.op else { continue };
            let a = self.p.access(a);
            let Some(on) = a.on.filter(|_| !matches!(a.what, What::Size { .. } | What::Lod { .. })) else { continue };
            let ty = if let What::Store { data, .. } | What::Atomic { data, .. } = a.what { self.p.ty(data) } else { d.ty };
            half[on.resource.0 as usize] &= ty.scalar.bits() == 16;
        }
        for (((t, texel), half), r) in self.told.iter_mut().zip(&pc.texels).zip(half).zip(&self.p.resources) {
            if r.shape.axes() > 0 {
                t.scalar = match (texel, half) {
                    (Texel::Float, false) => Scalar::F32,
                    (Texel::Float, true) => Scalar::F16,
                    (Texel::Signed, false) => Scalar::I32,
                    (Texel::Signed, true) => Scalar::I16,
                    (Texel::Unsigned | Texel::Long, false) | (Texel::Halves, _) => Scalar::U32,
                    (Texel::Unsigned | Texel::Long, true) => Scalar::U16,
                };
            }
        }
    }

    fn pc_type(&self, r: ResourceId) -> Result<String, Unwritten> {
        let n = r.0 as usize;
        let (r, t) = (&self.p.resources[n], self.told[n]);
        if r.class == Class::Constants {
            return Ok(format!("ConstantBuffer<{}>", if t.scalar == Scalar::F32 { "Rows" } else { "WordRows" }));
        }
        let mut of = r.clone();
        if r.element != crate::clean::Element::Long {
            of.element = crate::clean::Element::Float;
        }
        if let Shape::Structured { .. } = r.shape {
            of.shape = Shape::Bytes;
        }
        if r.class == Class::Read {
            // A view to read has four components, whatever the lines take.
            of.channels = 4;
        }
        let coherent = r.class == Class::Write && self.p.accesses.iter().any(|a| a.coherent && a.on.is_some_and(|on| on.resource.0 as usize == n));
        Ok(format!("{}{}", if coherent { "globallycoherent " } else { "" }, self.resource_type(&of, t)?))
    }

    pub(super) fn pc_declare(&self, pc: &Pc, out: &mut String) -> Result<(), Unwritten> {
        let (model, helpers) = if pc.says.count_helpers { ("6_7", "[WaveOpsIncludeHelperLanes]\n") } else { ("6_6", "") };
        let stage = match self.p.stage {
            Stage::Compute { .. } => "cs",
            Stage::Vertex => "vs",
            Stage::Pixel { .. } => "ps",
            Stage::Mesh { .. } => "ms",
            Stage::Geometry { .. } => "gs",
        };
        let _ = writeln!(out, "// options: -T {stage}_{model} -E main -HV 2021 -Gis -enable-16bit-types\n");
        out.push_str("struct Rows { float4 r[4096]; };\nstruct WordRows { uint4 r[4096]; };\n");
        let mut told: Vec<String> = Vec::new();
        let mut once = |name: String, line: String, out: &mut String| {
            if !told.contains(&name) {
                out.push_str(&line);
                told.push(name);
            }
        };
        let words = self.p.root.iter().filter_map(|s| match s.kind {
            RootKind::Constants { words } => Some((s.slot, words)),
            _ => None,
        });
        for (slot, words) in words {
            let r = pc.host.root_constants(slot);
            let _ = writeln!(out, "cbuffer Root{slot} : register(b{}, space{})\n{{", r.index, r.space);
            for w in 0..words {
                let _ = writeln!(out, "    uint rc{slot}_{w};");
            }
            out.push_str("};\n");
        }
        for (n, place) in pc.places.iter().enumerate() {
            let r = &self.p.resources[n];
            match place {
                Some(Place::Register(at)) => {
                    let name = register(self.told[n].letter, *at);
                    let line = format!(
                        "{} {name} : register({}{}, space{});\n",
                        self.pc_type(ResourceId(n as u32))?, self.told[n].letter, at.index, at.space
                    );
                    once(name, line, out);
                }
                Some(Place::Slot(s) | Place::Entry { slot: s, .. }) => {
                    let id = ResourceId(n as u32);
                    let named = self.entry(pc, n)?;
                    if let Some(at) = named {
                        let name = register(self.told[n].letter, at);
                        let line = format!("{} {name} : register({}{}, space{});\n", self.pc_type(id)?, self.told[n].letter, at.index, at.space);
                        once(name, line, out);
                    }
                    // A view with a register asks its slot for one thing: the
                    // bytes in front of its first one.
                    let [start, _] = self.asked(id, *s);
                    let (table, words) = match named {
                        Some(_) => (start.and(s.table), [start.map(|w| w.words), None, None]),
                        None => (s.table, [s.start.map(|w| w.words), s.element.map(|w| w.words), s.scene.map(|w| w.words)]),
                    };
                    if let Some(Register { space, index }) = table.map(|t| t.word) {
                        let name = format!("table{index}_{space}");
                        let line = format!("cbuffer Of_{name} : register(b{index}, space{space}) {{ uint {name}; }};\n");
                        once(name, line, out);
                    }
                    for Register { space, index } in words.into_iter().flatten() {
                        let name = register('t', Register { space, index });
                        let line = format!("ByteAddressBuffer {name} : register(t{index}, space{space});\n");
                        once(name, line, out);
                    }
                }
                None => {
                    if let (crate::clean::Bound::Held(words), true) = (&r.bound, self.told[n].used) {
                        let t = self.told[n];
                        let all: Vec<String> = words.iter().map(|&w| expr::constant(w, t.scalar)).collect();
                        let _ = writeln!(out, "static const {} {}[{}] = {{ {} }};", scalar_name(t.scalar), t.name(), all.len(), all.join(", "));
                    }
                }
            }
        }
        if self.p.group_bytes > 0 {
            let of = if pc.group == 2 { "uint16_t" } else { "uint" };
            let _ = writeln!(out, "groupshared {of} g[{}];", self.p.group_bytes.next_multiple_of(4) / pc.group);
        }
        let _ = write!(out, "\n{helpers}");
        if let (Stage::Compute { .. }, Some(n)) = (self.p.stage, pc.says.wave) {
            let _ = writeln!(out, "[WaveSize({n})]");
        }
        Ok(())
    }

    /// The first lines of `main`: the joins, and the views that are one for the
    /// whole program.
    pub(super) fn pc_start(&self, pc: &Pc, out: &mut String) -> Result<(), Unwritten> {
        for (j, ty) in self.p.joins.iter().enumerate().filter(|(j, _)| self.joined[*j]) {
            let ty = type_name(*ty);
            let zero = if pc.from_zero[j] { format!(" = ({ty})0") } else { String::new() };
            let _ = writeln!(out, "    {ty} j{j}{zero};");
        }
        if let Some(q) = pc.chosen {
            let _ = writeln!(out, "    bool traced{} = false;", q.0);
        }
        let mut done = vec![false; pc.places.len()];
        let mut lines = Vec::new();
        for b in self.p.values.iter().filter_map(|d| if let Op::Access(a) = d.op { Some(self.p.access(a)) } else { None }).flat_map(|a| a.bindings()) {
            let n = b.resource.0 as usize;
            if let (Some(Place::Slot(slot) | Place::Entry { slot, .. }), None, false) = (pc.places[n], b.index, done[n]) {
                done[n] = true;
                match self.entry(pc, n)? {
                    Some(at) => lines.extend(self.start_of_entry(b, slot, &register(self.told[n].letter, at))),
                    None => _ = self.heap_view(pc, b, slot, self.told[n].name(), &mut lines)?,
                }
            }
        }
        lines.iter().for_each(|l| _ = writeln!(out, "    {l}"));
        Ok(())
    }

    /// The register that names the view `n`, one at a known entry of its
    /// table. A register has one type: the first resource that names it has it,
    /// and one that reads it as another takes the slot, as in our DXIL.
    fn entry(&self, pc: &Pc, n: usize) -> Result<Option<Register>, Unwritten> {
        let Some(Place::Entry { register, .. }) = pc.places[n] else { return Ok(None) };
        let same = |m: &usize| {
            self.told[*m].letter == self.told[n].letter && matches!(pc.places[*m], Some(Place::Entry { register: r, .. }) if r == register)
        };
        let of = |n: usize| self.pc_type(ResourceId(n as u32));
        Ok(match (0..n).find(same) {
            Some(first) if of(first)? != of(n)? => None,
            _ => Some(register),
        })
    }

    /// The bytes in front of the view `name` of a register: the word of its
    /// slot is as far from that of the table's first as the entry says, and is
    /// there for every entry of every table.
    fn start_of_entry(&self, b: Binding, slot: Slot, name: &str) -> Option<String> {
        let [start, _] = self.asked(b.resource, slot);
        let (of, table) = (start?, slot.table?);
        let first = format!("(table{}_{} >> {})", table.word.index, table.word.space, table.shift);
        let word = format!("{}.Load(({first} + {}u) << 2)", register('t', of.words), slot.entry);
        Some(format!("uint {name}_start = ({word} >> {}) & {}u;", of.shift, of.mask))
    }

    /// What the word of a view's slot is asked for: the bytes in front of its
    /// first one, and those of an element.
    fn asked(&self, r: ResourceId, slot: Slot) -> [Option<StartWords>; 2] {
        let r = &self.p.resources[r.0 as usize];
        let buffer = matches!(r.class, Class::Read | Class::Write);
        [slot.start.filter(|_| buffer), slot.element.filter(|_| buffer && r.shape == Shape::Structured { stride: 0 })]
    }

    /// The names of a view of the heap that is called `name`.
    fn seen(&self, b: Binding, slot: Slot, name: String) -> View {
        let [start, element] = self.asked(b.resource, slot);
        View {
            start: start.map(|_| format!("{name}_start")),
            element: element.map(|_| format!("{name}_size")),
            scene: slot.scene.filter(|_| b.index.is_some()).map(|_| format!("{name}_is")),
            name,
        }
    }

    fn heap_view(&self, _pc: &Pc, b: Binding, slot: Slot, name: String, lines: &mut Vec<String>) -> Result<View, Unwritten> {
        let mut sum: Vec<String> = Vec::new();
        sum.extend(slot.table.map(|t| format!("(table{}_{} >> {})", t.word.index, t.word.space, t.shift)));
        if slot.entry != 0 || sum.is_empty() && b.index.is_none() {
            sum.push(format!("{}u", slot.entry));
        }
        if let Some(index) = b.index {
            sum.push(self.text(index, expr::UNARY)?);
        }
        let mut at = sum.join(" + ");
        if !(slot.table.is_none() && b.index.is_none() && slot.entry <= slot.last || slot.last == u32::MAX) {
            at = format!("min({at}, {}u)", slot.last);
        }
        lines.push(format!("uint {name}_at = {at};"));
        let view = self.seen(b, slot, name.clone());
        let word = |of: Register| format!("{}.Load({name}_at << 2)", register('t', of));
        let [start, element] = self.asked(b.resource, slot);
        for (of, what, last) in [(start, "start", ""), (element, "size", "")] {
            if let Some(of) = of {
                lines.push(format!("uint {name}_{what} = ({} >> {}) & {}u;{last}", word(of.words), of.shift, of.mask));
            }
        }
        if let (Some(of), Some(is)) = (slot.scene, &view.scene) {
            lines.push(format!("bool {is} = {} == {}u;", word(of.words), of.word));
        }
        let at = if b.per_lane { format!("NonUniformResourceIndex({name}_at)") } else { format!("{name}_at") };
        let heap = if self.p.resources[b.resource.0 as usize].class == Class::Sampler { "Sampler" } else { "Resource" };
        lines.push(format!("{} {name} = {heap}DescriptorHeap[{at}];", self.pc_type(b.resource)?));
        Ok(view)
    }

    /// The view a line is on; one of a computed slot is made in front of it.
    pub(super) fn view(&self, pc: &Pc, b: Binding, lines: &mut Vec<String>) -> Result<View, Unwritten> {
        let n = b.resource.0 as usize;
        match pc.places[n] {
            Some(Place::Register(at)) if b.index.is_none() => Ok(View { name: register(self.told[n].letter, at), ..View::default() }),
            Some(Place::Slot(slot) | Place::Entry { slot, .. }) if b.index.is_none() => Ok(match self.entry(pc, n)? {
                Some(at) => {
                    let name = register(self.told[n].letter, at);
                    View { start: self.asked(b.resource, slot)[0].map(|_| format!("{name}_start")), name, ..View::default() }
                }
                None => self.seen(b, slot, self.told[n].name()),
            }),
            Some(Place::Slot(slot) | Place::Entry { slot, .. }) => {
                let name = format!("{}_{}", self.told[n].name(), self.heap.replace(self.heap.get() + 1));
                self.heap_view(pc, b, slot, name, lines)
            }
            _ => Err(Unwritten("a view the host has no slot for".into())),
        }
    }
}

#[cfg(test)]
#[path = "../pc_tests.rs"]
mod tests;
