//! What stands before `main`: root signature, resources, structures, group
//! memory.

use super::lists::List;
use super::*;
use crate::clean::{
    Address, Atomic, Border, Bound, Class, Element, Field, FieldShape, Filter, Fold, Offset, Resource, RootKind,
    Sampler, Shape, Test, What, Wrap,
};

/// How a resource is declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Told {
    pub letter: char,
    /// Its register, in the space of its number too.
    pub register: u32,
    /// What its texels are to the program, or the rows of a constant buffer
    /// that is read at places the program computes.
    pub scalar: Scalar,
    /// A constant buffer told as an array of rows.
    pub rows: bool,
    /// Elements without a structure: this many words each.
    pub plain: Option<u8>,
    /// Some line of the program is on it.
    pub used: bool,
}

/// Rows of the largest constant buffer.
const ROWS: u32 = 4096;

impl Told {
    pub fn name(self) -> String {
        format!("{}{}", self.letter, self.register)
    }
}

impl Writer<'_> {
    pub(super) fn tell(&mut self) {
        let mut next = [0; 5];
        for r in &self.p.resources {
            let (k, letter) = match r.class {
                _ if matches!(r.bound, Bound::Held(_)) => (4, 'k'),
                Class::Read => (0, 't'),
                Class::Write => (1, 'u'),
                Class::Constants => (2, 'b'),
                Class::Sampler => (3, 's'),
            };
            let plain = match (r.shape, r.layout.as_slice()) {
                (Shape::Structured { stride }, &[Field { at: 0, shape: FieldShape::Vector(n), array: None, .. }])
                    if u32::from(n) * 4 == stride =>
                {
                    Some(n)
                }
                _ => None,
            };
            self.told.push(Told { letter, register: next[k], scalar: Scalar::F32, rows: false, plain, used: false });
            next[k] += 1;
        }
        let mut floats = vec![0i32; self.told.len()];
        let mut halves = vec![true; self.told.len()];
        let mut signed = vec![false; self.told.len()];
        for s in self.p.bodies.iter().flatten() {
            let (Stmt::Let(v) | Stmt::Do(v)) = *s else { continue };
            let Op::Access(id) = self.p.def(v).op else { continue };
            let a = self.p.access(id);
            let scalar = match a.what {
                What::Store { data, .. } => self.p.ty(data).scalar,
                What::Atomic { .. } => Scalar::U32,
                _ => self.p.ty(v).scalar,
            };
            let float = matches!(scalar, Scalar::F32 | Scalar::F16);
            let Some(on) = a.on else { continue };
            let on = on.resource.0 as usize;
            self.told[on].used = true;
            if !matches!(a.what, What::Size { .. }) {
                floats[on] += if float { 1 } else { -1 };
                halves[on] &= scalar == Scalar::F16;
                signed[on] |= matches!(a.what, What::Atomic { op: Atomic::SignedMin | Atomic::SignedMax, .. });
            }
            self.told[on].rows |= self.p.resources[on].class == Class::Constants && a.field.is_none();
            if let What::Sample { how, .. } | What::Gather { how, .. } | What::Lod { how } = a.what {
                self.told[how.sampler.resource.0 as usize].used = true;
            }
        }
        for (((t, f), half), signed) in self.told.iter_mut().zip(floats).zip(halves).zip(signed) {
            t.scalar = match f {
                _ if signed => Scalar::I32,
                f if f < 0 => Scalar::U32,
                f if f > 0 && half => Scalar::F16,
                _ => Scalar::F32,
            };
        }
    }

    pub(super) fn declare(&self, out: &mut String) -> Result<(), Unwritten> {
        let _ = writeln!(out, "#define RS \"{}\"\n", self.signature()?);
        for (r, t) in self.p.resources.iter().zip(&self.told).filter(|(_, t)| t.used) {
            self.resource(r, *t, out)?;
        }
        let words = self.p.root.iter().filter_map(|s| match s.kind {
            RootKind::Constants { words } => Some((s.slot, words)),
            _ => None,
        });
        for (slot, words) in words {
            let _ = writeln!(out, "cbuffer RC{slot} : register(b{slot}, space1)\n{{");
            for w in 0..words {
                let _ = writeln!(out, "    uint rc{slot}_{w};");
            }
            out.push_str("};\n");
        }
        for (k, s) in self.shared.iter().enumerate() {
            let k = if self.shared.len() == 1 { String::new() } else { k.to_string() };
            let _ = writeln!(out, "groupshared {} g{k}[{}];", scalar_name(s.scalar), s.count());
        }
        out.push('\n');
        Ok(())
    }

    /// The root signature with everything at the slot and place the console
    /// program expects it.
    fn signature(&self) -> Result<String, Unwritten> {
        let mut parts = Vec::new();
        let flag = |kind: RootKind, name: &'static str| self.p.root.iter().any(|s| s.kind == kind).then_some(name);
        let rows = |p: &crate::clean::Parameter| matches!(p.semantic, crate::clean::Semantic::Named(_));
        let assembled = self.p.stage == Stage::Vertex && self.p.interface.inputs.iter().any(rows);
        let flags: Vec<&str> = [
            assembled.then_some("ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT"),
            flag(RootKind::ResourceHeap, "CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED"),
            flag(RootKind::SamplerHeap, "SAMPLER_HEAP_DIRECTLY_INDEXED"),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !flags.is_empty() {
            parts.push(format!("RootFlags({})", flags.join(" | ")));
        }
        let held = |k: RootKind| matches!(k, RootKind::Constants { .. } | RootKind::Address | RootKind::Table);
        let last = self.p.root.iter().filter(|s| held(s.kind)).map(|s| s.slot).max();
        for slot in 0..last.map_or(0, |l| l + 1) {
            let kind = self.p.root.iter().find(|s| s.slot == slot && held(s.kind)).map(|s| s.kind);
            parts.push(match kind {
                Some(RootKind::Constants { words }) => {
                    format!("RootConstants(num32BitConstants={words}, b{slot}, space=1)")
                }
                Some(RootKind::Address) => {
                    let on = |r: &Resource| r.bound == Bound::Root { slot };
                    match self.p.resources.iter().zip(&self.told).find(|(r, _)| on(r)) {
                        Some((r, t)) => format!("{}({})", view(r.class), t.name()),
                        None => format!("SRV(t{slot}, space=9)"),
                    }
                }
                Some(_) => self.table(slot),
                // A slot the program does not see still has its number.
                None => format!("DescriptorTable(Sampler(s{slot}, space=9))"),
            });
        }
        for (r, t) in self.p.resources.iter().zip(&self.told) {
            if let (Bound::Fixed(s), Shape::Sampler { compares }) = (&r.bound, r.shape) {
                parts.push(fixed_sampler(s, compares, &t.name()));
            }
        }
        Ok(parts.join(", "))
    }

    fn table(&self, slot: u8) -> String {
        let mut ranges = Vec::new();
        for (r, t) in self.p.resources.iter().zip(&self.told) {
            let Bound::Table { slot: own, dword, count } = r.bound else { continue };
            if own == slot {
                let count = match count {
                    Some(1) => String::new(),
                    Some(n) => format!(", numDescriptors={n}"),
                    None => ", numDescriptors=unbounded".into(),
                };
                let size = if r.class == Class::Sampler { 4 } else { 8 };
                let space = if count.is_empty() { String::new() } else { format!(", space={}", 100 + t.register) };
                let place = dword / size;
                ranges.push((place, format!("{}({}{space}{count}, offset={place})", view(r.class), t.name())));
            }
        }
        if ranges.is_empty() {
            return format!("DescriptorTable(SRV(t{slot}, space=9))");
        }
        ranges.sort();
        format!("DescriptorTable({})", ranges.into_iter().map(|r| r.1).collect::<Vec<_>>().join(", "))
    }

    /// The type of a resource as a variable has it.
    pub(super) fn resource_type(&self, r: &Resource, t: Told) -> Result<String, Unwritten> {
        let rw = match r.class {
            Class::Write if r.ordered => "RasterizerOrdered",
            Class::Write => "RW",
            _ => "",
        };
        let array = |a: bool| if a { "Array" } else { "" };
        let of = |name: String| {
            if r.element == Element::Long {
                return format!("{rw}{name}<uint64_t>");
            }
            let unorm = if r.element == Element::Normal && t.scalar != Scalar::U32 { "unorm " } else { "" };
            format!("{rw}{name}<{unorm}{}>", type_name(Ty::of(t.scalar, r.channels.clamp(1, 4))))
        };
        Ok(match r.shape {
            Shape::Bytes if r.class == Class::Constants => format!("ConstantBuffer<S{}>", t.name()),
            Shape::Bytes => format!("{rw}ByteAddressBuffer"),
            Shape::Structured { .. } => match (t.plain, r.layout.first()) {
                (Some(n), Some(f)) => format!("{rw}StructuredBuffer<{}>", type_name(Ty::of(f.scalar, n))),
                _ => format!("{rw}StructuredBuffer<S{}>", t.name()),
            },
            Shape::Texels => of("Buffer".into()),
            Shape::Texture1D { array: a } => of(format!("Texture1D{}", array(a))),
            Shape::Texture2D { array: a, samples } => {
                of(format!("Texture2D{}{}", if samples { "MS" } else { "" }, array(a)))
            }
            Shape::Texture3D => of("Texture3D".into()),
            Shape::Cube { array: a } => of(format!("TextureCube{}", array(a))),
            Shape::Sampler { compares: true } => "SamplerComparisonState".into(),
            Shape::Sampler { compares: false } => "SamplerState".into(),
            Shape::Scene => "RaytracingAccelerationStructure".into(),
        })
    }

    fn resource(&self, r: &Resource, t: Told, out: &mut String) -> Result<(), Unwritten> {
        let name = t.name();
        if let Bound::Held(words) = &r.bound {
            return held(words, t, r.layout.first(), out);
        }
        let many = r.bound == Bound::Heap || matches!(r.bound, Bound::Table { count, .. } if count != Some(1));
        if r.class == Class::Constants && !many {
            let _ = writeln!(out, "cbuffer C{name} : register({name})\n{{");
            if t.rows {
                let _ = writeln!(out, "    {} {name}[{ROWS}];", type_name(Ty::of(t.scalar, 4)));
            } else {
                for f in &r.layout {
                    let place = [".x", ".y", ".z", ".w"][(f.at / 4 % 4) as usize];
                    let place = format!("packoffset(c{}{place})", f.at / 16);
                    let _ = writeln!(out, "    {} : {place};", field(f, &format!("{name}_"))?);
                }
            }
            out.push_str("};\n");
            return Ok(());
        }
        let stride = match r.shape {
            Shape::Structured { stride: 0 } => {
                // The end of the last field.
                let end = |f: &Field| f.at + if let FieldShape::Vector(n) = f.shape { 4 * u32::from(n) } else { 0 };
                let least = r.layout.iter().map(end).max().unwrap_or(4);
                let _ = writeln!(out, "// An element is {least} bytes or longer: the program does not say.");
                Some(least)
            }
            Shape::Structured { stride } if t.plain.is_none() => Some(stride),
            Shape::Bytes if r.class == Class::Constants => Some(0),
            _ => None,
        };
        if let Some(stride) = stride {
            super::lists::members(r, &name, out)?;
            let _ = writeln!(out, "struct S{name}\n{{");
            if t.rows {
                let _ = writeln!(out, "    {} rows[{ROWS}];", type_name(Ty::of(t.scalar, 4)));
            } else {
                structure(&r.layout, &name, stride, out)?;
            }
            out.push_str("};\n");
        }
        if r.bound == Bound::Heap {
            return Ok(());
        }
        let ty = self.resource_type(r, t)?;
        let _ = match r.bound {
            Bound::Table { count: Some(1), .. } | Bound::Root { .. } | Bound::Fixed(_) => {
                writeln!(out, "{ty} {name} : register({name});")
            }
            Bound::Table { count, .. } => {
                let n = count.map_or(String::new(), |n| n.to_string());
                writeln!(out, "{ty} {name}[{n}] : register({name}, space{});", 100 + t.register)
            }
            Bound::Heap | Bound::Held(_) => Ok(()),
        };
        Ok(())
    }

    /// `v / by` for a value that is a product of it, plus `fixed / by`.
    pub(super) fn scaled(&self, at: Offset, by: u32) -> Result<Option<String>, Unwritten> {
        if !at.fixed.is_multiple_of(by) {
            return Ok(None);
        }
        let fixed = at.fixed / by;
        let Some(v) = at.value else { return Ok(Some(fixed.to_string())) };
        if fixed != 0 {
            return Ok(self.part_of(v, by)?.map(|t| format!("{t} + {fixed}")));
        }
        // Alone it needs no brackets.
        let d = self.p.def(v);
        match (d.op, Some(d.args[1]).filter(|&k| k != Value::NONE).and_then(|k| self.p.constant(k))) {
            (Op::And, _) => self.masked(v, by),
            (Op::ShiftLeft, Some(k)) if k < 32 && 1 << k == by && !self.name.contains_key(&v) => {
                self.text(d.args[0], expr::CHOICE).map(Some)
            }
            _ => self.part_of(v, by),
        }
    }

    pub(super) fn part_of(&self, v: Value, by: u32) -> Result<Option<String>, Unwritten> {
        let d = self.p.def(v);
        // What a value with a name was made from may since have changed.
        let named = self.name.contains_key(&v);
        let lasts = |x: Value| {
            !named || self.name.contains_key(&x) || matches!(self.p.def(x).op, Op::Constant(_) | Op::Input(_))
        };
        if let Some(n) = self.p.constant(v) {
            return Ok(n.is_multiple_of(by).then(|| (n / by).to_string()));
        }
        let factor = match d.op {
            Op::ShiftLeft => self.p.constant(d.args[1]).map(|k| 1 << (k & 31)),
            Op::IntMul | Op::UnsignedMul24 => self.p.constant(d.args[1]),
            Op::IntAdd if lasts(d.args[0]) && lasts(d.args[1]) => {
                let (a, b) = (self.part_of(d.args[0], by)?, self.part_of(d.args[1], by)?);
                return Ok(a.zip(b).map(|(a, b)| format!("{a} + {b}")));
            }
            Op::And => return Ok(self.masked(v, by)?.map(|t| format!("({t})"))),
            _ => None,
        };
        match factor {
            Some(f) if f.is_multiple_of(by) && lasts(d.args[0]) => Ok(Some(if f == by {
                self.text(d.args[0], expr::ADD)?
            } else {
                format!("{} * {}", self.text(d.args[0], expr::MUL)?, f / by)
            })),
            _ => Ok(None),
        }
    }
}

/// A `static const` array, one element or eight numbers a line.
fn held(words: &[u32], t: Told, of: Option<&Field>, out: &mut String) -> Result<(), Unwritten> {
    let (Some(n), Some(f)) = (t.plain, of) else { return Err(Unwritten("a table of the program without elements".into())) };
    let numbers: Vec<String> = words.iter().map(|&w| Writer::constant(w, f.scalar)).collect();
    let _ = writeln!(out, "static const {} {}[{}] =\n{{", type_name(Ty::of(f.scalar, n)), t.name(), words.len() / usize::from(n));
    for row in numbers.chunks(if n == 1 { 8 } else { n.into() }) {
        let row = row.join(", ");
        let _ = if n == 1 { writeln!(out, "    {row},") } else { writeln!(out, "    {{ {row} }},") };
    }
    out.push_str("};\n");
    Ok(())
}

fn view(c: Class) -> &'static str {
    match c {
        Class::Constants => "CBV",
        Class::Read => "SRV",
        Class::Write => "UAV",
        Class::Sampler => "Sampler",
    }
}

fn field(f: &Field, before: &str) -> Result<String, Unwritten> {
    let FieldShape::Vector(n) = f.shape else { return Err(Unwritten("a matrix in a buffer".into())) };
    Ok(format!("{} {before}{}", type_name(Ty::of(f.scalar, n)), f.at / 4))
}

/// The fields with what lies between them. `stride` 0: a constant buffer, whose
/// rows a field may not pass.
pub(super) fn structure(fields: &[Field], name: &str, stride: u32, out: &mut String) -> Result<(), Unwritten> {
    let mut at = 0;
    let pad = |at: &mut u32, to: u32, out: &mut String| {
        if stride != 0 && *at < to {
            let _ = match (to - *at) / 4 {
                1 => writeln!(out, "    uint pad_{};", *at / 4),
                n => writeln!(out, "    uint pad_{}[{n}];", *at / 4),
            };
            *at = to;
        }
        while *at < to {
            let words = (4 - *at / 4 % 4).min((to - *at) / 4);
            let _ = writeln!(out, "    {} pad_{};", type_name(Ty::of(Scalar::U32, words as u8)), *at / 4);
            *at += 4 * words;
        }
    };
    let mut fields = fields;
    while let Some(f) = fields.first() {
        pad(&mut at, f.at, out);
        if let Some(list) = List::first(fields) {
            let _ = writeln!(out, "    {} f_{}[{}];", list.member(name)?, list.at / 4, list.count);
            at = list.at + list.count * list.step;
            fields = &fields[list.fields.len()..];
            continue;
        }
        let _ = writeln!(out, "    {};", field(f, "f_")?);
        let FieldShape::Vector(n) = f.shape else { continue };
        at = f.at + 4 * u32::from(n);
        fields = &fields[1..];
    }
    pad(&mut at, stride, out);
    Ok(())
}

fn fixed_sampler(s: &Sampler, compares: bool, name: &str) -> String {
    let point = |f: Filter| f == Filter::Point;
    let filter = match (point(s.min), point(s.mag), point(s.mip)) {
        _ if s.min == Filter::Anisotropic || s.mag == Filter::Anisotropic => "ANISOTROPIC",
        (true, true, true) => "MIN_MAG_MIP_POINT",
        (true, true, false) => "MIN_MAG_POINT_MIP_LINEAR",
        (true, false, true) => "MIN_POINT_MAG_LINEAR_MIP_POINT",
        (true, false, false) => "MIN_POINT_MAG_MIP_LINEAR",
        (false, true, true) => "MIN_LINEAR_MAG_MIP_POINT",
        (false, true, false) => "MIN_LINEAR_MAG_POINT_MIP_LINEAR",
        (false, false, true) => "MIN_MAG_LINEAR_MIP_POINT",
        (false, false, false) => "MIN_MAG_MIP_LINEAR",
    };
    let fold = match s.fold {
        _ if compares => "COMPARISON_",
        Fold::Average => "",
        Fold::Minimum => "MINIMUM_",
        Fold::Maximum => "MAXIMUM_",
    };
    let wrap = |w: Wrap| match w {
        Wrap::Wrap => "WRAP",
        Wrap::Mirror => "MIRROR",
        Wrap::Clamp => "CLAMP",
        Wrap::MirrorOnce => "MIRROR_ONCE",
        Wrap::Border => "BORDER",
    };
    let test = match s.test {
        Test::Never => "NEVER",
        Test::Less => "LESS",
        Test::Equal => "EQUAL",
        Test::LessEqual => "LESS_EQUAL",
        Test::Greater => "GREATER",
        Test::NotEqual => "NOT_EQUAL",
        Test::GreaterEqual => "GREATER_EQUAL",
        Test::Always => "ALWAYS",
    };
    let border = match s.border {
        Border::TransparentBlack => "TRANSPARENT_BLACK",
        Border::OpaqueBlack => "OPAQUE_BLACK",
        Border::OpaqueWhite => "OPAQUE_WHITE",
    };
    let lod = |l: u16| f32::from(l) / 256.0;
    let most = if s.most_lod == 0xFFF { "3.402823466e+38f".to_string() } else { format!("{:?}f", lod(s.most_lod)) };
    let [u, v, w] = s.wrap.map(wrap);
    format!(
        "StaticSampler({name}, filter=FILTER_{fold}{filter}, addressU=TEXTURE_ADDRESS_{u}, \
         addressV=TEXTURE_ADDRESS_{v}, addressW=TEXTURE_ADDRESS_{w}, mipLODBias={:?}f, maxAnisotropy={}, \
         comparisonFunc=COMPARISON_{test}, borderColor=STATIC_BORDER_COLOR_{border}, minLOD={:?}f, maxLOD={most})",
        f32::from(s.lod_bias) / 256.0,
        s.anisotropy,
        lod(s.least_lod),
    )
}

/// Whether an address is the same for every run of the line.
pub(super) fn still(at: Address) -> Option<u32> {
    match at {
        Address::Bytes(Offset { value: None, fixed }) => Some(fixed),
        Address::Element { byte: Offset { value: None, fixed }, .. } => Some(fixed),
        _ => None,
    }
}
