//! Memory accesses of the PC text: every buffer by its bytes, every constant
//! by its row, as our DXIL reads them.

use super::super::*;
use super::expr::{UNARY, same_bits, sign};
use super::{Pc, View};
use crate::clean::{Access, Address, Atomic, Bound, Class, Element, Offset, Sampling, Shape, What};
use crate::range::low_zeros;

/// The most that the start of an element and the place in it are held to,
/// where the descriptor says its size: their sum stays in 32 bits, and past
/// every buffer.
const LAST_OF_ELEMENT: u32 = !0xFFFF / 2;

fn letters(mask: u8) -> String {
    "xyzw".chars().enumerate().filter(|(k, _)| mask >> k & 1 == 1).map(|(_, c)| c).collect()
}

impl Writer<'_> {
    /// The lines of an access: `name` is what its result is to be called.
    pub(in super::super) fn pc_access(&self, pc: &Pc, v: Value, a: &Access, name: Option<&str>) -> Result<Vec<String>, Unwritten> {
        let (mut lines, ty) = (Vec::new(), self.p.ty(v));
        let own = if let What::Store { data, .. } | What::Atomic { data, .. } = a.what { self.p.ty(data) } else { ty };
        // An answer nobody reads still needs its place in a call.
        let spare = format!("spare{}", v.0);
        let name = name.unwrap_or(&spare);
        let Some(on) = a.on else {
            self.group_memory(pc, a, name, own, &mut lines)?;
            return Ok(lines);
        };
        let r = &self.p.resources[on.resource.0 as usize];
        let told = self.told[on.resource.0 as usize];
        if let (Bound::Held(_), Address::Bytes(at)) = (&r.bound, a.at) {
            let one = |k: u32| Ok(format!("{}[{}]", told.name(), self.element_at(at, 4 * k, 4)?));
            let all = (0..u32::from(ty.width)).map(one).collect::<Result<Vec<_>, Unwritten>>()?;
            lines.push(self.made(name, ty, &all, told.scalar));
            return Ok(lines);
        }
        let view = self.view(pc, on, &mut lines)?;
        if r.shape.axes() > 0 {
            self.texel(v, a, &view, name, own, &mut lines)?;
            return Ok(lines);
        }
        match (a.what, a.at) {
            (What::Trace(t), _) => {
                let mut all = self.trace(&view.name, &t)?;
                if let (Some(is), Some(last)) = (&view.scene, all.last_mut()) {
                    lines.push(format!("traced{} = {is};", t.query.0));
                    *last = format!("if ({is}) {last}");
                }
                lines.extend(all);
            }
            (What::Size { .. }, _) => {
                lines.push(format!("uint {name}_0;"));
                lines.push(format!("{}.GetDimensions({name}_0);", view.name));
                lines.push(self.made(name, ty, &[format!("{name}_0")], Scalar::U32));
            }
            (What::Load { .. }, Address::Bytes(at)) if r.class == Class::Constants => {
                self.constants(&view.name, at, name, ty, told.scalar, &mut lines)?;
            }
            (What::Load { .. }, _) => {
                let at = self.byte(&view, a.at, own, name, &mut lines)?;
                lines.push(format!("{0} {name} = {1}.Load<{0}>({at});", type_name(ty), view.name));
            }
            (What::Store { data, .. }, _) => {
                let at = self.byte(&view, a.at, own, name, &mut lines)?;
                lines.push(format!("{}.Store<{}>({at}, {});", view.name, type_name(own), self.as_of(data, own.scalar, own.width)?));
            }
            (What::Atomic { op, data, against }, _) => {
                let at = self.byte(&view, a.at, own, name, &mut lines)?;
                let of = atomic_type(op);
                let all = [Some(at), against.map(|v| self.as_of(v, of, 1)).transpose()?, Some(self.changes(op, data, of)?)];
                let all: Vec<String> = all.into_iter().flatten().collect();
                lines.push(format!("{} {name}_old;", scalar_name(of)));
                lines.push(format!("{}.Interlocked{}({}, {name}_old);", view.name, word(op), all.join(", ")));
                lines.push(self.made(name, ty, &[format!("{name}_old")], of));
            }
            _ => return Err(Unwritten(format!("a buffer access {:?}", a.what))),
        }
        Ok(lines)
    }

    /// The line that puts `parts`, of `from`, together as the answer.
    fn made(&self, name: &str, ty: Ty, parts: &[String], from: Scalar) -> String {
        let of = Ty::of(from, ty.width);
        let text = if let [one] = parts { one.clone() } else { format!("{}({})", type_name(of), parts.join(", ")) };
        format!("{} {name} = {};", type_name(ty), same_bits(text, from, ty.scalar))
    }

    /// What an atomic brings.
    fn changes(&self, op: Atomic, data: Value, of: Scalar) -> Result<String, Unwritten> {
        let text = self.as_of(data, of, 1)?;
        Ok(if op == Atomic::Sub { format!("0u - {text}") } else { text })
    }

    /// The element of `unit` bytes at byte `at + more`. The fixed part is added
    /// behind the shift where the sum cannot wrap, as in our DXIL.
    fn element_at(&self, at: Offset, more: u32, unit: u32) -> Result<String, Unwritten> {
        let (fixed, down) = (at.fixed.wrapping_add(more), unit.trailing_zeros());
        let Some(v) = at.value else { return Ok(format!("{}u", fixed >> down)) };
        let v_text = self.text(v, UNARY)?;
        let apart = (fixed as i32) < 0 || crate::range::top(self.p, v) <= u32::MAX - fixed;
        Ok(match fixed {
            0 => format!("{v_text} >> {down}"),
            _ if apart && fixed.is_multiple_of(unit) => format!("({v_text} >> {down}) + {}u", ((fixed as i32) >> down) as u32),
            _ => format!("({v_text} + {fixed}u) >> {down}"),
        })
    }

    fn group_memory(&self, pc: &Pc, a: &Access, name: &str, own: Ty, lines: &mut Vec<String>) -> Result<(), Unwritten> {
        let Address::Bytes(at) = a.at else { return Err(Unwritten("group memory without a byte address".into())) };
        let (unit, of) = (own.scalar.bits() / 8, sign(own.scalar, false));
        if unit != pc.group {
            return Err(Unwritten("group memory in words and in halves".into()));
        }
        let place = |k: u32| Ok::<_, Unwritten>(format!("g[{}]", self.element_at(at, unit * k, unit)?));
        match a.what {
            What::Load { .. } => {
                let all = (0..own.width.into()).map(place).collect::<Result<Vec<_>, _>>()?;
                lines.push(self.made(name, own, &all, of));
            }
            What::Store { data, .. } => {
                for k in 0..own.width {
                    let part = if own.width == 1 { self.text(data, UNARY)? } else { format!("{}.{}", self.text(data, 0)?, letters(1 << k)) };
                    lines.push(format!("{} = {};", place(k.into())?, same_bits(part, own.scalar, of)));
                }
            }
            What::Atomic { op, data, against } if unit == 4 => {
                if atomic_type(op) == Scalar::I32 {
                    return Err(Unwritten("a signed atomic on group memory".into()));
                }
                let all = [Some(place(0)?), against.map(|v| self.as_of(v, of, 1)).transpose()?, Some(self.changes(op, data, of)?)];
                let all: Vec<String> = all.into_iter().flatten().collect();
                lines.push(format!("uint {name}_old;"));
                lines.push(format!("Interlocked{}({}, {name}_old);", word(op), all.join(", ")));
                lines.push(self.made(name, own, &[format!("{name}_old")], of));
            }
            what => return Err(Unwritten(format!("group memory, {what:?}"))),
        }
        Ok(())
    }

    /// The byte of the host's view that an access is at.
    fn byte(&self, view: &View, at: Address, own: Ty, name: &str, lines: &mut Vec<String>) -> Result<String, Unwritten> {
        let (index, at) = match at {
            Address::Bytes(at) => (None, at),
            Address::Element { index, byte } => (Some(index), byte),
            _ => return Err(Unwritten("a buffer without a byte address".into())),
        };
        let mut sum = Vec::new();
        match (index, &view.element) {
            (None, _) => sum.extend(at.value.map(|v| self.text(v, UNARY)).transpose()?),
            (Some(index), Some(size)) => {
                // One that passes 32 bits is past every buffer, and so is what
                // stands in its place.
                lines.push(format!("uint64_t {name}_long = (uint64_t){} * {size};", self.text(index, UNARY)?));
                let start = format!("min(select((uint)({name}_long >> 32) == 0u, (uint){name}_long, {LAST_OF_ELEMENT}u), {LAST_OF_ELEMENT}u)");
                let more = match at.value {
                    Some(v) => format!(" + min({}, {LAST_OF_ELEMENT}u)", self.text(v, UNARY)?),
                    None => String::new(),
                };
                sum.push(format!("(({start}{more}) & {}u)", !(own.scalar.bits() / 8 - 1)));
            }
            _ => return Err(Unwritten("elements whose size only the descriptor says, and not the host".into())),
        }
        sum.extend(view.start.clone());
        if at.fixed != 0 || sum.is_empty() {
            sum.push(format!("{}u", at.fixed));
        }
        Ok(sum.join(" + "))
    }

    /// Words of a constant view: the row and the component of each. Where the
    /// first may be any word of a row, each is picked among the four it can be.
    fn constants(&self, on: &str, at: Offset, name: &str, ty: Ty, of: Scalar, lines: &mut Vec<String>) -> Result<(), Unwritten> {
        let count = u32::from(ty.width);
        if let Some(v) = at.value.filter(|&v| low_zeros(self.p, v) < 4) {
            lines.push(format!("uint {name}_at = {} + {}u;", self.text(v, UNARY)?, at.fixed));
            lines.push(format!("uint {name}_c = ({name}_at >> 2) & 3u;"));
            let rows = type_name(Ty::of(of, 4));
            lines.push(format!("{rows} {name}_a = {on}.r[{name}_at >> 4];"));
            if count > 1 {
                lines.push(format!("{rows} {name}_b = {on}.r[(({name}_at >> 4) + 1u) & 0xfffffffu];"));
            }
            let one = |k: u32| format!("{name}_{}.{}", ["a", "b"][(k / 4) as usize], letters(1 << (k % 4)));
            let pick = |k: u32| (1..4).fold(one(k), |x, c| format!("select({name}_c == {c}u, {}, {x})", one(k + c)));
            let all: Vec<String> = (0..count).map(pick).collect();
            lines.push(self.made(name, ty, &all, of));
            return Ok(());
        }
        let one = |k: u32| {
            let byte = at.fixed.wrapping_add(4 * k);
            let row = match at.value {
                None => format!("{}u", byte / 16),
                Some(v) if byte < 16 => format!("{} >> 4", self.text(v, UNARY)?),
                Some(v) => format!("({} + {}u) >> 4", self.text(v, UNARY)?, byte & !15),
            };
            Ok((format!("{on}.r[{row}]"), byte / 4 % 4))
        };
        let all = (0..count).map(one).collect::<Result<Vec<_>, Unwritten>>()?;
        let parts: Vec<String> = if all.iter().all(|x| x.0 == all[0].0) {
            // One swizzle of one row.
            let mask = all.iter().fold(0, |m, x| m | 1 << x.1);
            vec![format!("{}.{}", all[0].0, letters(mask))]
        } else {
            all.iter().map(|(row, c)| format!("{row}.{}", letters(1 << c))).collect()
        };
        lines.push(self.made(name, ty, &parts, of));
        Ok(())
    }

    fn texel(&self, v: Value, a: &Access, view: &View, name: &str, own: Ty, lines: &mut Vec<String>) -> Result<(), Unwritten> {
        let (ty, on) = (self.p.ty(v), view.name.as_str());
        let resource = a.on.map(|on| on.resource.0 as usize).unwrap_or_default();
        let (r, t) = (&self.p.resources[resource], self.told[resource]);
        let samples = matches!(r.shape, Shape::Texture2D { samples: true, .. });
        let levels = !(r.class == Class::Write || samples || r.shape == Shape::Texels);
        let cube = matches!(r.shape, Shape::Cube { .. });
        // Of the kind of the view and of the line's own size.
        let near = if own.scalar.bits() == 16 {
            if t.scalar.is_float() { Scalar::F16 } else { sign(Scalar::U16, matches!(t.scalar, Scalar::I32 | Scalar::I16)) }
        } else {
            t.scalar
        };
        let answer = |text: String| {
            let text = if near == t.scalar { text } else { format!("({})({text})", type_name(Ty::of(near, ty.width))) };
            format!("{} {name} = {};", type_name(ty), same_bits(text, near, ty.scalar))
        };
        // A cube takes no offset, and ours has none but 0.
        let bare = |how: Sampling| if cube { Sampling { offset: [None; 3], ..how } } else { how };
        let channels = if r.class == Class::Read { 4 } else { r.channels.clamp(1, 4) };
        let picked = |text: String, mask: u8| if channels == 1 || u16::from(mask) + 1 == 1 << channels { text } else { format!("{text}.{}", letters(mask)) };
        match a.what {
            What::Load { mask, level } if r.element != Element::Long => {
                let text = if samples {
                    let Address::Texel(at) = a.at else { return Err(Unwritten("a sample".into())) };
                    let last = at.iter().flatten().last().copied().ok_or(Unwritten("a sample".into()))?;
                    format!("{on}.Load({}, {})", self.coordinates(a.at, 1, None)?, self.text(last, 12)?)
                } else if levels {
                    let Address::Texel(at) = a.at else { return Err(Unwritten("a texel".into())) };
                    let mut all: Vec<String> = at.iter().flatten().map(|&v| self.as_of(v, Scalar::I32, 1)).collect::<Result<_, _>>()?;
                    all.push(level.map_or(Ok("0".into()), |l| self.as_of(l, Scalar::I32, 1))?);
                    format!("{on}.Load(int{}({}))", all.len(), all.join(", "))
                } else {
                    format!("{on}[{}]", self.coordinates(a.at, 0, None)?)
                };
                lines.push(answer(picked(text, mask)));
            }
            What::Store { data, .. } if r.channels == own.width && r.element != Element::Long => {
                let text = self.as_of(data, near, own.width)?;
                lines.push(format!("{on}[{}] = {text};", self.coordinates(a.at, 0, None)?));
            }
            What::Atomic { op, data, against } if own.scalar.bits() == 32 => {
                let long = r.element == Element::Long;
                let number = |v: Value| {
                    if !long {
                        return self.as_of(v, t.scalar, 1);
                    }
                    let x = self.as_of(v, Scalar::U32, 2)?;
                    Ok(format!("(((uint64_t){x}.y << 32) | (uint64_t){x}.x)"))
                };
                let signed = atomic_type(op) == Scalar::I32;
                let small = matches!(op, Atomic::UnsignedMin | Atomic::UnsignedMax | Atomic::SignedMin | Atomic::SignedMax);
                if small && signed != (t.scalar == Scalar::I32) {
                    return Err(Unwritten("an atomic with a sign on numbers without, or the other way".into()));
                }
                let data = if op == Atomic::Sub { format!("0 - {}", number(data)?) } else { number(data)? };
                let place = format!("{on}[{}]", self.coordinates(a.at, 0, None)?);
                let all: Vec<String> = [Some(place), against.map(number).transpose()?, Some(data)].into_iter().flatten().collect();
                lines.push(format!("{} {name}_old;", if long { "uint64_t" } else { scalar_name(t.scalar) }));
                lines.push(format!("Interlocked{}({}, {name}_old);", word(op), all.join(", ")));
                lines.push(if long {
                    self.made(name, ty, &[format!("(uint){name}_old"), format!("(uint)({name}_old >> 32)")], Scalar::U32)
                } else {
                    self.made(name, ty, &[format!("{name}_old")], t.scalar)
                });
            }
            What::Sample { mask, how } => {
                let text = self.sample((on, cube), a.at, &bare(how), lines)?;
                lines.push(answer(if how.against.is_some() { text } else { picked(text, mask) }));
            }
            What::Gather { channel, how } => {
                let text = self.gather(on, a.at, channel, &bare(how), lines)?;
                lines.push(answer(text));
            }
            What::Lod { how } => {
                let sampler = self.binding(how.sampler, lines)?;
                // The slice has no part in it.
                let at = self.coordinates(a.at, r.shape.coordinates() - r.shape.axes(), None)?;
                let both = ["", "Unclamped"].map(|x| format!("{on}.CalculateLevelOfDetail{x}({sampler}, {at})"));
                lines.push(self.made(name, ty, &both[..usize::from(ty.width)], Scalar::F32));
            }
            What::Size { level, mask } => {
                let array = r.shape.coordinates() - usize::from(samples) > r.shape.axes();
                let axes = if cube { 2 } else { r.shape.axes() };
                let sides = axes + usize::from(array);
                let mut out: Vec<String> = (0..sides).map(|k| format!("{name}_{k}")).collect();
                if levels || samples {
                    out.push(format!("{name}_n"));
                }
                lines.push(format!("uint {};", out.join(", ")));
                let level = level.map_or(Ok("0u".into()), |l| self.as_of(l, Scalar::U32, 1))?;
                let asked = levels.then_some(level).into_iter().chain(out.iter().cloned()).collect::<Vec<_>>().join(", ");
                lines.push(format!("{on}.GetDimensions({asked});"));
                let part = |k: usize| match k {
                    3 if levels || samples => format!("{name}_n"),
                    // The slices of a one-dimensional array are behind its width.
                    1 | 2 if array && axes == 1 => format!("{name}_1"),
                    _ if k < sides && k < 3 => format!("{name}_{k}"),
                    // What a resource has not, it has once.
                    _ => "1u".into(),
                };
                let all: Vec<String> = (0..4).filter(|k| mask >> k & 1 == 1).map(part).collect();
                lines.push(self.made(name, ty, &all, Scalar::U32));
            }
            what => return Err(Unwritten(format!("a texture access {what:?}"))),
        }
        Ok(())
    }
}

fn atomic_type(op: Atomic) -> Scalar {
    if matches!(op, Atomic::SignedMin | Atomic::SignedMax) { Scalar::I32 } else { Scalar::U32 }
}

fn word(op: Atomic) -> &'static str {
    match op {
        Atomic::Add | Atomic::Sub => "Add",
        Atomic::And => "And",
        Atomic::Or => "Or",
        Atomic::Xor => "Xor",
        Atomic::UnsignedMin | Atomic::SignedMin => "Min",
        Atomic::UnsignedMax | Atomic::SignedMax => "Max",
        Atomic::Swap => "Exchange",
        Atomic::CompareSwap => "CompareExchange",
    }
}
