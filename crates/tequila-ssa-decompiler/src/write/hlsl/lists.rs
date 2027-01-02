//! Lists in the elements of a structured buffer: how one is declared, and how
//! a place in it is told.

use super::declare::structure;
use super::*;
use crate::clean::{Access, Address, Field, FieldShape, Offset, Resource, What};

/// The fields of one list; they are those of its members.
pub(super) struct List<'a> {
    /// Of the first member, from the start of the element.
    pub at: u32,
    pub count: u32,
    pub step: u32,
    pub fields: &'a [Field],
}

impl<'a> List<'a> {
    /// The list the first of `fields` starts.
    pub fn first(fields: &'a [Field]) -> Option<Self> {
        let f = fields.first()?;
        let (count, step) = f.array?;
        let own = |g: &&Field| g.array == f.array && g.at < f.at + step;
        let n = fields.iter().take_while(own).count();
        Some(List { at: f.at, count, step, fields: &fields[..n] })
    }

    fn all(mut fields: &'a [Field]) -> Vec<Self> {
        let mut out = Vec::new();
        while !fields.is_empty() {
            let list = Self::first(fields);
            fields = &fields[list.as_ref().map_or(1, |l| l.fields.len())..];
            out.extend(list);
        }
        out
    }

    /// Its members are single vectors without anything between.
    fn plain(&self) -> bool {
        matches!(self.fields, [Field { shape: FieldShape::Vector(n), .. }] if u32::from(*n) * 4 == self.step)
    }

    /// The type of a member, in the element of the buffer called `name`.
    pub fn member(&self, name: &str) -> Result<String, Unwritten> {
        match self.fields {
            [Field { scalar, shape: FieldShape::Vector(n), .. }] if self.plain() => {
                Ok(type_name(Ty::of(*scalar, *n)).to_string())
            }
            _ => Ok(format!("S{name}_{}", self.at / 4)),
        }
    }
}

/// The structures of the members of lists.
pub(super) fn members(r: &Resource, name: &str, out: &mut String) -> Result<(), Unwritten> {
    for l in List::all(&r.layout).iter().filter(|l| !l.plain()) {
        let of: Vec<Field> = l.fields.iter().map(|f| Field { at: f.at - l.at, array: None, ..*f }).collect();
        let _ = writeln!(out, "struct {}\n{{", l.member(name)?);
        structure(&of, name, l.step, out)?;
        out.push_str("};\n");
    }
    Ok(())
}

impl Writer<'_> {
    /// The memory of an access that is in a list, and its type.
    pub(super) fn in_list(
        &self,
        on: &str,
        a: &Access,
        r: &Resource,
        width: u8,
    ) -> Result<Option<(String, Scalar)>, Unwritten> {
        let (Address::Element { index, byte }, Some(f)) = (a.at, a.field) else { return Ok(None) };
        let of = r.layout.get(f as usize).copied();
        let Some(f @ Field { shape: FieldShape::Vector(n), array: Some(_), .. }) = of else { return Ok(None) };
        let list = List::all(&r.layout).into_iter().find(|l| l.fields.contains(&f));
        let list = list.ok_or(Unwritten("a field of no list".into()))?;
        let on = format!("{on}[{}].f_{}", self.text(index, expr::CHOICE)?, list.at / 4);
        let from = byte.fixed.wrapping_sub(f.at) as i32;
        let number = |k: i32| self.number(byte, k, list.step);
        if list.step == 4 && width > 1 {
            // Words that are single ones elsewhere.
            if !matches!(a.what, What::Load { .. }) {
                return Err(Unwritten("several words stored to a list of single ones".into()));
            }
            let all = (0..width).map(|k| Ok(format!("{on}[{}]", number(from / 4 + i32::from(k))?)));
            let all: Vec<String> = all.collect::<Result<_, Unwritten>>()?;
            let ty = type_name(Ty::of(f.scalar, width));
            return Ok(Some((format!("{ty}({})", all.join(", ")), f.scalar)));
        }
        let step = list.step as i32;
        let mut text = format!("{on}[{}]", number(from.div_euclid(step))?);
        if !list.plain() {
            text = format!("{text}.f_{}", (f.at - list.at) / 4);
        }
        if n != width {
            let first = from.rem_euclid(step) / 4;
            let letters = "xyzw".get(first as usize..first as usize + usize::from(width));
            text = format!("{text}.{}", letters.ok_or(Unwritten("words past a field".into()))?);
        }
        Ok(Some((text, f.scalar)))
    }

    /// The number of a member: what moves in it, and `more`.
    pub(super) fn number(&self, byte: Offset, more: i32, step: u32) -> Result<String, Unwritten> {
        let Some(v) = byte.value else { return Ok(more.to_string()) };
        let whole = Offset { value: Some(v), fixed: 0 };
        // What is added to needs its brackets.
        let told = if more == 0 { self.scaled(whole, step)? } else { self.part_of(v, step)? };
        let text = match told {
            Some(t) => t,
            None if step.is_power_of_two() && more == 0 => {
                format!("{} >> {}", self.text(v, expr::SHIFT)?, step.ilog2())
            }
            None if step.is_power_of_two() => format!("({} >> {})", self.text(v, expr::SHIFT)?, step.ilog2()),
            None => format!("{} / {step}", self.text(v, expr::MUL)?),
        };
        Ok(match more {
            0 => text,
            1.. => format!("{text} + {more}"),
            _ => format!("{text} - {}", -more),
        })
    }

    /// `v / by` of bits that a mask picks above the last ones: the compiler
    /// puts the move to a place in a list and the author's own into one.
    pub(super) fn masked(&self, v: Value, by: u32) -> Result<Option<String>, Unwritten> {
        let [mut from, mut mask, ..] = self.p.def(v).args;
        if self.p.constant(from).is_some() {
            (from, mask) = (mask, from);
        }
        let Some(mask) = self.p.constant(mask).filter(|m| by.is_power_of_two() && m.is_multiple_of(by)) else {
            return Ok(None);
        };
        let down = by.ilog2();
        let lasts = |x: Value| self.name.contains_key(&x) || matches!(self.p.def(x).op, Op::Constant(_) | Op::Input(_));
        if self.name.contains_key(&v) && !lasts(from) {
            // What a value with a name was made from may since have changed.
            return Ok(None);
        }
        let of = self.p.def(from);
        let k = Some(of.args[1]).filter(|&k| k != Value::NONE && !self.name.contains_key(&from));
        let k = k.and_then(|k| self.p.constant(k)).filter(|&k| k < 32);
        // Bits up, or down below 0, and which can still be there.
        let (from, up, bits) = match (of.op, k) {
            (Op::ShiftLeft, Some(k)) => (of.args[0], k as i32 - down as i32, u32::MAX << k),
            (Op::ShiftRight, Some(k)) if k + down < 32 => (of.args[0], -((k + down) as i32), u32::MAX >> k),
            _ => (from, -(down as i32), u32::MAX),
        };
        let bare = mask & bits == bits >> down << down;
        let mask = mask >> down;
        let level = if up == 0 { if bare { expr::ADD } else { expr::AND } } else { expr::SHIFT };
        let text = self.text(from, level)?;
        let text = match up {
            0 => text,
            1.. => format!("{text} << {up}"),
            _ => format!("{text} >> {}", -up),
        };
        Ok(Some(if bare { text } else { format!("{text} & {mask}") }))
    }
}
