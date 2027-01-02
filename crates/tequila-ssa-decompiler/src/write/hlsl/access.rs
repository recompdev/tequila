//! Memory accesses as lines.

use super::declare::still;
use super::expr::{CHOICE, MUL};
use super::*;
use crate::clean::{
    Access, Address, Atomic, Binding, Bound, Class, Def, Element, Field, FieldShape, Level, Offset, Sampling, Shape, What,
};

/// The components a mask picks, as a swizzle.
fn letters(mask: u8) -> String {
    "xyzw".chars().enumerate().filter(|(k, _)| mask >> k & 1 == 1).map(|(_, c)| c).collect()
}

/// `text` of type `from` as `to`, bits unchanged.
fn bits(text: String, from: Scalar, to: Scalar) -> Result<String, Unwritten> {
    Ok(match (from, to) {
        _ if from == to => text,
        (Scalar::U32 | Scalar::I32, Scalar::F32) => format!("asfloat({text})"),
        // A half stored in a texel of floats is converted.
        (Scalar::F16, Scalar::F32) => text,
        (Scalar::F32 | Scalar::I32, Scalar::U32) => format!("asuint({text})"),
        (Scalar::F32 | Scalar::U32, Scalar::I32) => format!("asint({text})"),
        // A texel read into halves is converted, not cut.
        (Scalar::F32, Scalar::F16) => format!("(float16_t4)({text})"),
        _ => return Err(Unwritten(format!("memory of {from:?} as {to:?}"))),
    })
}

impl Writer<'_> {
    /// A constant of a buffer at a fixed place: its name serves as well as a
    /// variable's, wherever it is read.
    pub(super) fn unchanging(&self, v: Value, a: &Access) -> Result<Option<String>, Unwritten> {
        let (Some(b), What::Load { mask, level }) = (a.on, a.what) else { return Ok(None) };
        let of = &self.p.resources[b.resource.0 as usize];
        if self.pc.is_some() || of.class != Class::Constants || b.index.is_some() || still(a.at).is_none() {
            return Ok(None);
        }
        let ty = self.p.ty(v);
        let (text, own) = self.place(&self.told[b.resource.0 as usize].name(), a, mask, level, ty.width)?;
        bits(text, own, ty.scalar).map(Some)
    }

    /// The lines of an access: `name` is what its result is to be called.
    pub(super) fn access(&self, v: Value, a: &Access, name: Option<&str>) -> Result<Vec<String>, Unwritten> {
        if let Some(pc) = self.pc {
            return self.pc_access(pc, v, a, name);
        }
        let mut lines = Vec::new();
        let ty = self.p.ty(v);
        let made = |text: String| format!("{} {} = {text};", type_name(ty), name.unwrap_or("unused"));
        let on = match a.on {
            Some(b) => self.binding(b, &mut lines)?,
            None => "g".into(),
        };
        let told = a.on.map(|b| self.told[b.resource.0 as usize]);
        match a.what {
            What::Load { mask, level } => {
                let raw = a.on.is_some() && matches!(a.at, Address::Bytes(_)) && told.is_some_and(|t| t.letter != 'b');
                if raw {
                    let n = if ty.width == 1 { String::new() } else { ty.width.to_string() };
                    let text = format!("{on}.Load{n}({})", self.bytes(a.at)?);
                    lines.push(made(bits(text, Scalar::U32, ty.scalar)?));
                } else if let Some(text) = self.half_of_word(a, ty)? {
                    lines.push(made(text));
                } else {
                    let (text, own) = self.place(&on, a, mask, level, ty.width)?;
                    lines.push(made(bits(text, own, ty.scalar)?));
                }
            }
            What::Store { mask, data } => {
                let from = self.p.ty(data);
                let value = self.text(data, CHOICE)?;
                if a.on.is_some() && matches!(a.at, Address::Bytes(_)) {
                    let n = if from.width == 1 { String::new() } else { from.width.to_string() };
                    lines.push(format!(
                        "{on}.Store{n}({}, {});",
                        self.bytes(a.at)?,
                        bits(value, from.scalar, Scalar::U32)?
                    ));
                } else {
                    if let (Some(b), Address::Texel(_)) = (a.on, a.at)
                        && self.p.resources[b.resource.0 as usize].channels != from.width
                    {
                        return Err(Unwritten("a store of some components of a texel".into()));
                    }
                    let (place, own) = self.place(&on, a, mask, None, from.width)?;
                    lines.push(format!("{place} = {};", bits(value, from.scalar, own)?));
                }
            }
            What::Atomic { op, data, against } => {
                let long = a.on.is_some_and(|b| self.p.resources[b.resource.0 as usize].element == Element::Long);
                let Some(n) = name else {
                    lines.push(self.atomic(&on, a, op, data, against, None)?);
                    return Ok(lines);
                };
                if long {
                    let whole = format!("{n}_64");
                    lines.push(format!("uint64_t {whole};"));
                    lines.push(self.atomic(&on, a, op, data, against, Some(&whole))?);
                    lines.push(format!("uint2 {n} = uint2((uint){whole}, (uint)({whole} >> 32));"));
                } else {
                    lines.push(format!("uint {n};"));
                    lines.push(self.atomic(&on, a, op, data, against, name)?);
                }
            }
            What::Sample { mask, how } => {
                let cube = a.on.is_some_and(|on| matches!(self.p.resources[on.resource.0 as usize].shape, Shape::Cube { .. }));
                let mut text = self.sample((&on, cube), a.at, &how, &mut lines)?;
                if how.against.is_none() && mask != 0xF {
                    text = format!("{text}.{}", letters(mask));
                }
                lines.push(made(bits(text, told.map_or(Scalar::F32, |t| t.scalar), ty.scalar)?));
            }
            What::Gather { channel, how } => {
                let text = self.gather(&on, a.at, channel, &how, &mut lines)?;
                lines.push(made(bits(text, told.map_or(Scalar::F32, |t| t.scalar), ty.scalar)?));
            }
            What::Trace(t) => lines.extend(self.trace(&on, &t)?),
            What::Lod { how } => {
                let sampler = self.binding(how.sampler, &mut lines)?;
                let at = self.coordinates(a.at, 0, None)?;
                lines.push(made(format!(
                    "float2({on}.CalculateLevelOfDetail({sampler}, {at}), {on}.CalculateLevelOfDetailUnclamped({sampler}, {at}))"
                )));
            }
            What::Size { level, mask } => lines.extend(self.size(&on, a, level, mask, name, ty)?),
        }
        Ok(lines)
    }

    /// The resource's name; one of the heap first gets a variable.
    pub(super) fn binding(&self, b: Binding, lines: &mut Vec<String>) -> Result<String, Unwritten> {
        if let Some(pc) = self.pc {
            return Ok(self.view(pc, b, lines)?.name);
        }
        let (r, t) = (&self.p.resources[b.resource.0 as usize], self.told[b.resource.0 as usize]);
        let Some(index) = b.index else { return Ok(t.name()) };
        let mut at = self.text(index, CHOICE)?;
        if b.per_lane {
            at = format!("NonUniformResourceIndex({at})");
        }
        if r.bound != Bound::Heap {
            return Ok(format!("{}[{at}]", t.name()));
        }
        let heap = if r.class == Class::Sampler { "SamplerDescriptorHeap" } else { "ResourceDescriptorHeap" };
        let name = format!("{}_{}", t.name(), self.heap.replace(self.heap.get() + 1));
        lines.push(format!("{} {name} = {heap}[{at}];", self.resource_type(r, t)?));
        Ok(name)
    }

    fn bytes(&self, at: Address) -> Result<String, Unwritten> {
        let Address::Bytes(o) = at else { return Err(Unwritten("an address of another kind".into())) };
        Ok(match (o.value, o.fixed) {
            (None, f) => f.to_string(),
            (Some(v), 0) => self.text(v, CHOICE)?,
            (Some(v), f) => format!("{} + {f}", self.text(v, expr::ADD)?),
        })
    }

    /// A half read from group memory that is an array of words.
    fn half_of_word(&self, a: &Access, ty: Ty) -> Result<Option<String>, Unwritten> {
        let (None, Address::Bytes(o)) = (a.on, a.at) else { return Ok(None) };
        let words = self.shared.iter().rfind(|s| s.start <= o.fixed).is_some_and(|s| s.unit() == 4);
        if ty.scalar.bits() != 16 || !words {
            return Ok(None);
        }
        let whole = Access { at: Address::Bytes(Offset { fixed: o.fixed & !3, ..o }), ..*a };
        let (text, own) = self.place("g", &whole, 1, None, 1)?;
        let mut text = bits(text, own, Scalar::U32)?;
        if o.fixed & 2 != 0 {
            text = format!("({text} >> 16)");
        }
        bits(format!("(uint16_t){text}"), Scalar::U16, ty.scalar).map(Some)
    }

    /// The memory itself, to read or to write, and the type it is declared
    /// with.
    fn place(
        &self,
        on: &str,
        a: &Access,
        mask: u8,
        level: Option<Value>,
        width: u8,
    ) -> Result<(String, Scalar), Unwritten> {
        let Some(b) = a.on else {
            let Address::Bytes(o) = a.at else { return Err(Unwritten("group memory by element".into())) };
            // Past the last one is an address that wraps: then there is one array.
            let k = self.shared.iter().rposition(|s| s.start <= o.fixed).ok_or(Unwritten("no group memory".into()))?;
            let (array, unit) = (self.shared[k], self.shared[k].unit());
            let on = if self.shared.len() == 1 { on.to_string() } else { format!("{on}{k}") };
            let o = Offset { fixed: o.fixed - array.start, ..o };
            let at = match (self.scaled(o, unit)?, o.value) {
                (Some(t), _) => t,
                // The hardware takes no notice of the low bits.
                (None, Some(v)) if o.fixed.is_multiple_of(unit) => {
                    let plus = if o.fixed == 0 { String::new() } else { format!(" + {}", o.fixed / unit) };
                    format!("({} >> {}){plus}", self.text(v, expr::SHIFT)?, unit.ilog2())
                }
                _ => return Err(Unwritten("group memory off a word".into())),
            };
            return Ok((format!("{on}[{at}]"), array.scalar));
        };
        let (r, t) = (&self.p.resources[b.resource.0 as usize], self.told[b.resource.0 as usize]);
        if let Address::Texel(_) = a.at {
            let samples = matches!(r.shape, Shape::Texture2D { samples: true, .. });
            let text = match level {
                Some(l) => format!("{on}.Load({})", self.coordinates(a.at, 0, Some(l))?),
                None if samples => {
                    let Address::Texel(at) = a.at else { return Err(Unwritten("a sample".into())) };
                    let last = at.iter().flatten().last().copied().ok_or(Unwritten("a sample".into()))?;
                    format!("{on}.Load({}, {})", self.coordinates(a.at, 1, None)?, self.text(last, CHOICE)?)
                }
                None => format!("{on}[{}]", self.coordinates(a.at, 0, None)?),
            };
            let all = u16::from(mask) + 1 == 1 << r.channels.clamp(1, 4);
            return Ok((if all { text } else { format!("{text}.{}", letters(mask)) }, t.scalar));
        }
        if t.rows {
            let Address::Bytes(o) = a.at else { return Err(Unwritten("rows by element".into())) };
            let word = o.fixed / 4 % 4;
            let before = if b.index.is_some() { format!("{on}.rows") } else { on.to_string() };
            let whole = o.value.is_none_or(|v| crate::range::low_zeros(self.p, v) >= 4);
            if !whole && width == 1 {
                // A word picked as `rows[k / 4][k % 4]`.
                let word = self.number(o, (o.fixed / 4) as i32, 4)?;
                return Ok((format!("{before}[({word}) / 4][({word}) % 4]"), t.scalar));
            }
            if !whole {
                return Err(Unwritten("a constant at a place inside a row".into()));
            }
            if word + u32::from(width) > 4 {
                return Err(Unwritten("a read over two rows of constants".into()));
            }
            let row = self.number(o, (o.fixed / 16) as i32, 16)?;
            let part = if width == 4 {
                String::new()
            } else {
                format!(".{}", letters((((1u16 << width) - 1) << word) as u8))
            };
            return Ok((format!("{before}[{row}]{part}"), t.scalar));
        }
        if let Some(text) = self.in_list(on, a, r, width)? {
            return Ok(text);
        }
        let (Some(at), Some(f)) = (still(a.at), a.field.and_then(|f| r.layout.get(f as usize))) else {
            return Err(Unwritten("words of a buffer that are read in two ways or at changing places".into()));
        };
        let &Field { at: start, scalar, shape: FieldShape::Vector(n), array: None } = f else {
            return Err(Unwritten("a matrix in a buffer".into()));
        };
        let field = start / 4;
        let mut text = match a.at {
            Address::Element { index, .. } if t.plain.is_some() => format!("{on}[{}]", self.text(index, CHOICE)?),
            Address::Element { index, .. } => format!("{on}[{}].f_{field}", self.text(index, CHOICE)?),
            _ if b.index.is_some() => format!("{on}.f_{field}"),
            _ => format!("{on}_{field}"),
        };
        if n != width {
            text = format!("{text}.{}", letters((((1u16 << width) - 1) << ((at - start) / 4)) as u8));
        }
        Ok((text, scalar))
    }

    /// The coordinates as one vector, without the last `less`, with `more`
    /// after them.
    pub(super) fn coordinates(&self, at: Address, less: usize, more: Option<Value>) -> Result<String, Unwritten> {
        let Address::Texel(at) = at else { return Err(Unwritten("coordinates of another kind".into())) };
        let mut all: Vec<Value> = at.iter().copied().flatten().collect();
        all.truncate(all.len() - less);
        all.extend(more);
        self.vector(&all)
    }

    fn atomic(
        &self,
        on: &str,
        a: &Access,
        op: Atomic,
        data: Value,
        against: Option<Value>,
        old: Option<&str>,
    ) -> Result<String, Unwritten> {
        let (word, negative) = match op {
            Atomic::Add => ("Add", false),
            Atomic::Sub => ("Add", true),
            Atomic::And => ("And", false),
            Atomic::Or => ("Or", false),
            Atomic::Xor => ("Xor", false),
            Atomic::UnsignedMin | Atomic::SignedMin => ("Min", false),
            Atomic::UnsignedMax | Atomic::SignedMax => ("Max", false),
            Atomic::Swap => ("Exchange", false),
            Atomic::CompareSwap if old.is_some() => ("CompareExchange", false),
            Atomic::CompareSwap => ("CompareStore", false),
        };
        let signed = matches!(op, Atomic::SignedMin | Atomic::SignedMax);
        let mut args = Vec::new();
        if a.on.is_some() && matches!(a.at, Address::Bytes(_)) {
            args.push(self.bytes(a.at)?);
        } else {
            let (place, scalar) = self.place(on, a, 1, None, 1)?;
            // The smaller of two numbers is as signed as their place.
            match (scalar, op) {
                (Scalar::I32, Atomic::UnsignedMin | Atomic::UnsignedMax) => {
                    return Err(Unwritten("signed and unsigned atomics on one place".into()));
                }
                (Scalar::U32, _) if signed => return Err(Unwritten("a signed atomic on unsigned numbers".into())),
                (Scalar::U32 | Scalar::I32, _) => {}
                _ => return Err(Unwritten("an atomic on floats".into())),
            }
            args.push(place);
        }
        let long = self.p.ty(data).width == 2;
        if let Some(v) = against {
            args.push(if long { self.long(v)? } else { self.text(v, CHOICE)? });
        }
        args.push(match negative {
            true if long => format!("0 - ({})", self.long(data)?),
            false if long => self.long(data)?,
            true => format!("0 - {}", self.text(data, MUL)?),
            false if signed => self.whole(data)?,
            false => self.text(data, CHOICE)?,
        });
        if let Some(n) = old {
            args.push(n.to_string());
        } else if op == Atomic::Swap {
            return Err(Unwritten("an exchange whose old value is not read".into()));
        }
        let call = format!("Interlocked{word}({});", args.join(", "));
        Ok(if a.on.is_some() && matches!(a.at, Address::Bytes(_)) { format!("{on}.{call}") } else { call })
    }

    /// Two words as one number, the low one first.
    fn long(&self, v: Value) -> Result<String, Unwritten> {
        let d = self.p.def(v);
        let word = |k: usize| {
            let (text, from) = match d.op {
                Op::Vector => (self.text(d.args[k], CHOICE)?, self.p.ty(d.args[k]).scalar),
                _ => (format!("{}.{}", self.text(v, expr::UNARY)?, ["x", "y"][k]), d.ty.scalar),
            };
            bits(text, from, Scalar::U32)
        };
        Ok(format!("(uint64_t)({}) << 32 | ({})", word(1)?, word(0)?))
    }

    fn offsets(&self, how: &Sampling) -> Result<Option<String>, Unwritten> {
        let all: Vec<Value> = how.offset.iter().copied().flatten().collect();
        if all.is_empty() {
            return Ok(None);
        }
        let one = |&v: &Value| match self.p.constant(v) {
            Some(n) => Ok((n as i32).to_string()),
            None => Ok(format!("(int){}", self.text(v, expr::UNARY)?)),
        };
        let parts = all.iter().map(one).collect::<Result<Vec<_>, Unwritten>>()?;
        Ok(Some(if parts.len() == 1 { parts[0].clone() } else { format!("int{}({})", parts.len(), parts.join(", ")) }))
    }

    pub(super) fn sample(
        &self,
        (on, cube): (&str, bool),
        at: Address,
        how: &Sampling,
        lines: &mut Vec<String>,
    ) -> Result<String, Unwritten> {
        let mut args = vec![self.binding(how.sampler, lines)?, self.coordinates(at, 0, None)?];
        let compares = how.against.is_some();
        if let Some(v) = how.against {
            args.push(self.text(v, CHOICE)?);
        }
        let name = match (how.level, compares) {
            (Level::Implicit, false) => "Sample",
            (Level::Implicit, true) => "SampleCmp",
            (Level::Zero, true) => "SampleCmpLevelZero",
            (Level::Zero, false) => {
                args.push("0".into());
                "SampleLevel"
            }
            (Level::Exact(l), _) => {
                args.push(self.text(l, CHOICE)?);
                if compares { "SampleCmpLevel" } else { "SampleLevel" }
            }
            (Level::Bias(b), false) => {
                args.push(self.text(b, CHOICE)?);
                "SampleBias"
            }
            (Level::Slopes(s), false) => {
                let all: Vec<Value> = s.iter().copied().flatten().collect();
                let (x, y) = all.split_at(all.len() / 2);
                args.push(self.vector(x)?);
                args.push(self.vector(y)?);
                "SampleGrad"
            }
            _ => return Err(Unwritten("a comparison with this level".into())),
        };
        let offset = self.offsets(how)?;
        match how.least {
            Some(l) => {
                // A cube takes no offset, so there is no place for one.
                args.extend(offset.or((!cube).then(|| "0".into())));
                args.push(self.text(l, CHOICE)?);
            }
            None => args.extend(offset),
        }
        Ok(format!("{on}.{name}({})", args.join(", ")))
    }

    pub(super) fn gather(
        &self,
        on: &str,
        at: Address,
        channel: u8,
        how: &Sampling,
        lines: &mut Vec<String>,
    ) -> Result<String, Unwritten> {
        if how.level != Level::Zero || how.least.is_some() {
            return Err(Unwritten("a gather with a level".into()));
        }
        let mut args = vec![self.binding(how.sampler, lines)?, self.coordinates(at, 0, None)?];
        let compares = how.against.is_some();
        if let Some(v) = how.against {
            args.push(self.text(v, CHOICE)?);
        }
        args.extend(self.offsets(how)?);
        let name = ["Red", "Green", "Blue", "Alpha"][usize::from(channel & 3)];
        Ok(format!("{on}.Gather{}{name}({})", if compares { "Cmp" } else { "" }, args.join(", ")))
    }

    /// The access that asks for a resource's size, if `v` is one.
    fn size_of(&self, v: Value) -> Option<&Access> {
        let Op::Access(id) = self.p.def(v).op else { return None };
        let a = &self.p.accesses[id.0 as usize];
        matches!(a.what, What::Size { .. }).then_some(a)
    }

    /// Whether `v` is `size >> n` or `size / n`, the number of elements of a
    /// buffer.
    pub(super) fn counts_elements(&self, d: &Def) -> bool {
        let by = |k: u32| match d.op {
            Op::ShiftRight if k < 32 => 1 << k,
            Op::UnsignedDiv => k,
            _ => 0,
        };
        if !matches!(d.op, Op::ShiftRight | Op::UnsignedDiv) {
            return false;
        }
        let of = self.size_of(d.args[0]).and_then(|a| a.on).map(|b| self.p.resources[b.resource.0 as usize].shape);
        matches!((of, self.p.constant(d.args[1])), (Some(Shape::Structured { stride }), Some(k)) if by(k) == stride)
    }

    fn size(
        &self,
        on: &str,
        a: &Access,
        level: Option<Value>,
        mask: u8,
        name: Option<&str>,
        ty: Ty,
    ) -> Result<Vec<String>, Unwritten> {
        let mut lines = vec![];
        let shape = a.on.map(|b| self.p.resources[b.resource.0 as usize].shape);
        if let Some(Shape::Structured { .. } | Shape::Bytes) = shape {
            let name = name.ok_or(Unwritten("a size nobody reads".into()))?;
            if shape == Some(Shape::Bytes) {
                lines.push(format!("uint {name};"));
                lines.push(format!("{on}.GetDimensions({name});"));
                return Ok(lines);
            }
            lines.push(format!("uint {name}_0, {name}_1;"));
            lines.push(format!("{on}.GetDimensions({name}_0, {name}_1);"));
            let bytes = |d: &Def| {
                d.args.iter().any(|&x| x != Value::NONE && self.size_of(x) == Some(a))
                    && !self.counts_elements(d)
            };
            if self.p.values.iter().any(bytes) {
                lines.push(format!("uint {name} = {name}_0 * {name}_1;"));
            }
            return Ok(lines);
        }
        // The components the console gives, and what comes after in the call.
        let axes = match shape {
            Some(Shape::Texture1D { array: false }) => 1,
            Some(Shape::Texture1D { array: true } | Shape::Cube { array: false }) => 2,
            Some(Shape::Texture2D { array: false, .. }) => 2,
            Some(Shape::Texture2D { array: true, .. } | Shape::Texture3D | Shape::Cube { array: true }) => 3,
            _ => return Err(Unwritten("the size of this resource".into())),
        };
        let (Some(name), Scalar::U32) = (name, ty.scalar) else { return Err(Unwritten("a size nobody reads".into())) };
        let samples = matches!(shape, Some(Shape::Texture2D { samples: true, .. }));
        let writes = a.on.is_some_and(|b| self.p.resources[b.resource.0 as usize].class == Class::Write);
        let mut out: Vec<String> = (0..axes).map(|k| format!("{name}_{k}")).collect();
        let zero = level.is_none_or(|l| self.p.constant(l) == Some(0));
        let mut args = Vec::new();
        if samples || !(zero && mask >> 3 == 0 || writes) {
            out.push(format!("{name}_3"));
            if let (false, Some(l)) = (samples, level) {
                args.push(self.text(l, CHOICE)?);
            }
        }
        lines.push(format!("uint {};", out.join(", ")));
        args.extend(out.iter().cloned());
        lines.push(format!("{on}.GetDimensions({});", args.join(", ")));
        let picked: Vec<String> = (0..4).filter(|k| mask >> k & 1 == 1).map(|k| format!("{name}_{k}")).collect();
        if picked.iter().any(|x| !out.contains(x)) {
            return Err(Unwritten("a part of a size that the resource has not".into()));
        }
        let all = picked.join(", ");
        lines.push(if picked.len() == 1 {
            format!("uint {name} = {all};")
        } else {
            format!("{} {name} = {}({all});", type_name(ty), type_name(ty))
        });
        Ok(lines)
    }
}
