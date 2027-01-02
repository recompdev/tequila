//! The size of a resource, which the console reads out of its descriptor. The
//! words of a descriptor are no numbers of the clean program; what is made
//! from them is `What::Size`, or it is refused.

use super::super::gfx10::Fields;
use super::resources::Asked;
use super::*;
use crate::clean::{Address, Binding, Class, Element, Shape};

/// What a number made from the words of a descriptor is so far.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Piece {
    /// Word `n` of a texture's descriptor.
    Word(Binding, u8),
    /// The low two bits of the width less one, at bit 0.
    WidthLow(Binding),
    /// The rest of the width less one, at bit 2, with the height above it.
    WidthHigh(Binding),
    /// Both, with the height above bit 15.
    Width(Binding),
}

impl Lift<'_, '_> {
    /// A number that may stand for nothing: the program is refused where a
    /// line with an effect depends on it.
    pub(super) fn no_value(&mut self) -> Value {
        self.d.p.joins.push(Ty::U32);
        let j = Join(self.d.p.joins.len() as u32 - 1);
        self.d.broken.push((j, Refused::not_yet(self.at, "a descriptor or an address read as a number")));
        self.push(Op::Join(j), Ty::U32, &[], None)
    }

    /// Word `n` holds of a descriptor, as a number.
    pub(super) fn descriptor_word(&mut self, n: Num) -> Result<Option<Value>, Refused> {
        let Some((on, word)) = self.descriptor_at(n)? else { return Ok(None) };
        // No source asks how large its constants are: what stands in a register
        // of them is left over from a line that read them.
        if self.d.p.resources[on.resource.0 as usize].class == Class::Constants {
            return Ok(None);
        }
        if let Shape::Structured { stride } = self.d.p.resources[on.resource.0 as usize].shape {
            // How many elements a buffer has.
            if word != 2 || stride == 0 {
                return Ok(None);
            }
            let bytes = self.size(on, 1);
            return Ok(Some(if stride.is_power_of_two() {
                let by = self.word(stride.ilog2());
                self.int(Op::ShiftRight, &[bytes, by])
            } else {
                let by = self.word(stride);
                self.int(Op::UnsignedDiv, &[bytes, by])
            }));
        }
        if self.d.p.resources[on.resource.0 as usize].shape == Shape::Bytes {
            return Ok(if word == 2 { Some(self.size(on, 1)) } else { None });
        }
        let v = self.no_value();
        self.pieces.insert(v, Piece::Word(on, word));
        Ok(Some(v))
    }

    /// Component `mask` of the size of the first level.
    fn size(&mut self, on: Binding, mask: u8) -> Value {
        let texture = !matches!(self.d.p.resources[on.resource.0 as usize].shape, Shape::Bytes | Shape::Structured { .. });
        let level = if texture { Some(self.word(0)) } else { None };
        let what = What::Size { level, mask };
        let v = self.access(Access { on: Some(on), at: Address::Whole, what, field: None, coherent: false }, Ty::U32);
        self.now.push(Stmt::Let(v));
        v
    }

    /// What `op` makes of the pieces of a descriptor, if it is part of a size.
    pub(super) fn size_step(&mut self, op: Op, a: &[Value]) -> Option<Value> {
        let k = |s: &Self, n: usize| s.known(*a.get(n)?);
        let of = |s: &Self, n: usize| s.pieces.get(a.get(n)?).copied();
        let (piece, other) = match (of(self, 0), of(self, 1)) {
            (Some(p), None) => (p, k(self, 1)),
            (None, Some(p)) => (p, k(self, 0)),
            (Some(Piece::WidthLow(x)), Some(Piece::WidthHigh(y)))
            | (Some(Piece::WidthHigh(x)), Some(Piece::WidthLow(y)))
                if op == Op::Or && self.same_binding(x, y) =>
            {
                let v = self.no_value();
                self.pieces.insert(v, Piece::Width(x));
                return Some(v);
            }
            _ => return None,
        };
        let less_one = |s: &mut Self, on: Binding, mask: u8| {
            let (v, minus) = (s.size(on, mask), s.word(u32::MAX));
            s.int(Op::IntAdd, &[v, minus])
        };
        let next = match (op, piece, other) {
            (Op::ShiftRight, Piece::Word(on, 1), Some(30)) => Piece::WidthLow(on),
            (Op::ShiftLeft, Piece::Word(on, 2), Some(2)) => Piece::WidthHigh(on),
            (Op::And, Piece::Word(on, 4), Some(0xFFFF | 0x1FFF))
                if self.d.p.resources[on.resource.0 as usize].shape == Shape::Texture3D =>
            {
                return Some(less_one(self, on, 4));
            }
            (Op::And, Piece::Width(on), Some(0xFFFF)) => return Some(less_one(self, on, 1)),
            (Op::UnsignedField, Piece::Width(on), Some(0)) if k(self, 2) == Some(16) => {
                return Some(less_one(self, on, 1));
            }
            (Op::UnsignedField, Piece::Word(on, 2), Some(14)) if k(self, 2) == Some(16) => {
                return Some(less_one(self, on, 2));
            }
            // The first level the view has: sizes are counted from there.
            (Op::UnsignedField, Piece::Word(_, 3), Some(12)) if k(self, 2) == Some(4) => return Some(self.word(0)),
            // The last level, counted from the first.
            (Op::UnsignedField, Piece::Word(on, 3), Some(16)) if k(self, 2) == Some(4) => {
                return Some(less_one(self, on, 8));
            }
            _ => return None,
        };
        let v = self.no_value();
        self.pieces.insert(v, next);
        Some(v)
    }

    /// The resource whose descriptor starts at `from`, as some line uses it.
    pub(super) fn seen_as(&mut self, from: impl Fn(&mut Self, Num) -> bool) -> Option<Asked> {
        let flow = self.flow;
        let blocks = self.blocks;
        for (n, node) in flow.nodes.iter().enumerate() {
            for (item, line) in node.items.iter().zip(&flow.graph.lines[n]) {
                let Item::Line { block, line: i, .. } = item else { continue };
                let inst = &blocks[*block].insts[*i];
                let Fields::Image { rsrc: Operand::Scalar { code, .. }, dim, .. } = &inst.fields else { continue };
                if line.read(Reg::scalar(*code)).is_some_and(|w| from(self, w)) {
                    let writes = inst.name().contains("_store") || inst.name().contains("_atomic");
                    let shape = Some(super::image::shape_of(*dim).1);
                    return Some(Asked { shape, element: Element::Float, channels: 1, writes, class: None, elements: false });
                }
            }
        }
        None
    }
}
