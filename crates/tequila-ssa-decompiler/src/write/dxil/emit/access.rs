// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! One rule for each kind of memory access.

use super::textures::has_texels;
use super::value::component;
use super::view::View;
use super::{Emit, NOTHING, Parts};
use crate::clean::{Access, Address, Bound, Class, Def, Offset, ResourceId, Scalar, Shape, Ty, Value, What};
use crate::range::{low_zeros, top};
use crate::write::dxil::format::{Attr, Bin, Cast, Module, Pred, Term, V};
use crate::write::dxil::{Refused, no_rule};

/// The furthest field of an element whose size the descriptor says: behind the
/// held sum there is room for it, the words read and the start of the view.
const MOST_IN_ELEMENT: u32 = 0xFF00;

/// The most that the start of such an element and the place in it are held to:
/// their sum with a field behind it stays in 32 bits, and past every buffer.
const LAST_OF_ELEMENT: u32 = !0xFFFF / 2;

/// The bytes of the widest access of a raw buffer, which it is never of use to
/// be told more than.
const MOST_DIVIDES: u32 = 16;

impl Emit<'_> {
    pub fn access(&mut self, d: &Def, a: &Access) -> Result<Parts, Refused> {
        let Some(on) = a.on else { return self.group_memory(d, a) };
        let r = &self.p.resources[on.resource.0 as usize];
        if let Bound::Held(words) = &r.bound {
            return self.table(d, a, on.resource, words);
        }
        if has_texels(r.shape) {
            return self.texel_access(d, a, on);
        }
        if let What::Trace(t) = &a.what {
            return self.trace(d, a, on, t);
        }
        let buffer = matches!(r.shape, Shape::Bytes | Shape::Structured { .. });
        if let (true, What::Size { level: None, mask: 1 }) = (buffer && r.class != Class::Constants, a.what) {
            let view = self.view(on, d, a)?;
            return Ok([self.bytes_of(view), NOTHING, NOTHING, NOTHING]);
        }
        let (at, index) = match a.at {
            Address::Bytes(at) => (at, None),
            Address::Element { index, byte } if r.shape == Shape::Structured { stride: 0 } => (byte, Some(index)),
            _ => return no_rule("a buffer without a byte address", d.place),
        };
        let ty = if let What::Store { data, .. } | What::Atomic { data, .. } = a.what { self.p.ty(data) } else { d.ty };
        let constants = r.class == Class::Constants;
        let unit = ty.scalar.bits() / 8;
        // The sum for an element drops the low bits itself.
        let open = |v| !constants && index.is_none() && low_zeros(self.p, v) < unit.trailing_zeros();
        if !buffer || unit == 0 || !at.fixed.is_multiple_of(unit) || at.value.is_some_and(open) {
            return no_rule("an address `lower` leaves open", d.place);
        }
        if unit != 4 && (constants || matches!(a.what, What::Atomic { .. })) {
            return no_rule(format!("such an access as {:?}", ty.scalar), d.place);
        }
        let whole = |mask: u8, width: u8| mask == (1 << width) - 1;
        match a.what {
            What::Load { mask, level: None } if whole(mask, d.ty.width) => {
                let view = self.view(on, d, a)?;
                Ok(match r.class {
                    Class::Constants => self.constants(view.handle, at, d.ty.width, d.ty.scalar == Scalar::F32),
                    _ => {
                        let on = self.divides(view, index, at, d.ty);
                        let at = self.place(view, index, at, unit, d)?;
                        let answer = self.o.raw_load(view.handle, at, d.ty, on);
                        self.fields(answer, 0..u32::from(d.ty.width))
                    }
                })
            }
            What::Store { mask, data } if r.class == Class::Write && whole(mask, ty.width) => {
                let view = self.view(on, d, a)?;
                let on = self.divides(view, index, at, ty);
                let at = self.place(view, index, at, unit, d)?;
                let mut parts = [NOTHING; 4];
                let parts = &mut parts[..usize::from(ty.width)];
                for (n, part) in parts.iter_mut().enumerate() {
                    *part = self.part(data, n);
                }
                self.o.raw_store(view.handle, at, parts, ty.scalar, on);
                Ok([NOTHING; 4])
            }
            What::Atomic { op, data, against } if r.class == Class::Write && ty.width == 1 && ty.scalar.is_int() => {
                let view = self.view(on, d, a)?;
                let (offset, at) = (at, self.place(view, index, at, unit, d)?);
                let data = self.part(data, 0);
                let against = against.map(|v| self.part(v, 0));
                let raw = |e: &mut Self| e.o.buffer_atomic(view.handle, at, op, data, against);
                let old = match view.texels {
                    Some((is, texels)) => {
                        let none = self.o.m.undef(self.o.t.i32);
                        let texel = self.texel_at(offset);
                        self.either(is, |e| e.o.view_atomic(texels, [texel, none, none], op, data, against), raw)
                    }
                    None => raw(self),
                };
                Ok([old, NOTHING, NOTHING, NOTHING])
            }
            _ => no_rule(format!("a buffer access {:?}", a.what), d.place),
        }
    }

    /// The word at a byte of a buffer of words, as the number of its texel.
    fn texel_at(&mut self, at: Offset) -> V {
        let value = at.value.map(|v| self.part(v, 0));
        let m = &mut *self.o.m;
        let fixed = m.i32(at.fixed);
        let byte = match value {
            Some(value) if at.fixed != 0 => m.bin(Bin::Add, value, fixed),
            value => value.unwrap_or(fixed),
        };
        let two = m.i32(2);
        m.bin(Bin::LShr, byte, two)
    }

    /// One number from the way that is taken.
    fn either(&mut self, when: V, yes: impl FnOnce(&mut Self) -> V, no: impl FnOnce(&mut Self) -> V) -> V {
        let [then, other, after] = [(); 3].map(|()| self.o.m.new_block());
        self.o.m.end(Term::CondBr(when, then, other));
        self.o.m.begin(then);
        let from_yes = yes(self);
        self.o.m.end(Term::Br(after));
        self.o.m.begin(other);
        let from_no = no(self);
        self.o.m.end(Term::Br(after));
        self.o.m.begin(after);
        let ty = self.o.m.type_of(from_yes);
        let phi = self.o.m.phi(ty);
        self.o.m.set_phi(phi, &[(from_yes, then), (from_no, other)]);
        phi
    }

    /// The bytes the console's view has. Those in front of its first one are the
    /// host's, and a view of nothing has none.
    fn bytes_of(&mut self, view: View) -> V {
        let bytes = self.o.bytes_of(view.handle);
        let Some(start) = view.start else { return bytes };
        let more = self.o.binary(39, bytes, start);
        self.o.m.bin(Bin::Sub, more, start)
    }

    /// A read of an array of the program, component by component. `lower` holds
    /// it inside.
    fn table(&mut self, d: &Def, a: &Access, on: ResourceId, words: &[u32]) -> Result<Parts, Refused> {
        let (Address::Bytes(at), What::Load { level: None, .. }, 32) = (a.at, a.what, d.ty.scalar.bits()) else {
            return no_rule("such a read of an array of the program", d.place);
        };
        let number = component(self.o.m, d.ty.scalar);
        let (array, of) = match self.tables.iter().find(|t| t.0 == on) {
            Some(&(_, array, of)) => (array, of),
            None => {
                let m = &mut *self.o.m;
                let float = d.ty.scalar.is_float();
                let one = |&w: &u32| if float { m.float_const(number, w.into()) } else { m.i32(w) };
                let holds: Vec<V> = words.iter().map(one).collect();
                let array = m.constant_array(&format!("held{}", self.tables.len()), number, &holds);
                self.tables.push((on, array, d.ty.scalar));
                (array, d.ty.scalar)
            }
        };
        let value = at.value.map(|v| self.part(v, 0));
        let mut parts = [NOTHING; 4];
        for (part, k) in parts.iter_mut().zip(0..u32::from(d.ty.width)) {
            let m = &mut *self.o.m;
            let place = word_at(m, array, value, at.fixed + 4 * k, 4, true);
            let word = m.load(place);
            *part = if of.is_float() == d.ty.scalar.is_float() { word } else { m.cast(Cast::Bitcast, word, number) };
        }
        Ok(parts)
    }

    /// Group memory is an array of words or of halves, as all its accesses are.
    /// The passes before hold every access inside it, but where the card does: so
    /// no place says that it is inside (`inbounds`).
    fn group_memory(&mut self, d: &Def, a: &Access) -> Result<Parts, Refused> {
        let ty = if let What::Store { data, .. } | What::Atomic { data, .. } = a.what { self.p.ty(data) } else { d.ty };
        let Address::Bytes(at) = a.at else { return no_rule("group memory without a byte address", d.place) };
        let unit = ty.scalar.bits() / 8;
        if unit != 4 && matches!(a.what, What::Atomic { .. }) || unit < 2 {
            return no_rule(format!("group memory as {:?}", ty.scalar), d.place);
        }
        let float = ty.scalar.is_float();
        let (number, bits) = (component(self.o.m, ty.scalar), self.o.m.int(8 * unit));
        let value = at.value.map(|v| self.part(v, 0));
        let top = at.value.map_or(0, |v| top(self.p, v));
        let mut parts = [NOTHING; 4];
        for (part, k) in parts.iter_mut().zip(0..u32::from(ty.width)) {
            let fixed = at.fixed.wrapping_add(unit * k);
            // What is taken away moves the place by whole elements, below 0 too:
            // round 2^32 it is the same byte.
            let apart = (fixed as i32) < 0 || top <= u32::MAX - fixed;
            let place = self.group_place(value, fixed, unit, apart);
            match a.what {
                What::Load { .. } => {
                    let word = self.o.m.load(place);
                    *part = if float { self.o.m.cast(Cast::Bitcast, word, number) } else { word };
                }
                What::Store { data, .. } => {
                    let word = self.part(data, k as usize);
                    let word = if float { self.o.m.cast(Cast::Bitcast, word, bits) } else { word };
                    self.o.m.store(place, word);
                }
                What::Atomic { op, data, against } if !float && k == 0 => {
                    let data = self.part(data, 0);
                    let against = against.map(|v| self.part(v, 0));
                    *part = self.o.group_atomic(place, op, data, against);
                }
                what => return no_rule(format!("group memory, {what:?}"), d.place),
            }
        }
        Ok(parts)
    }

    /// The place of the word or the half at byte `value + fixed` of group
    /// memory.
    fn group_place(&mut self, value: Option<V>, fixed: u32, unit: u32, apart: bool) -> V {
        let count = self.p.group_bytes.next_multiple_of(4) / unit;
        let m = &mut *self.o.m;
        let (memory, of) = *self.group.get_or_insert_with(|| {
            let each = m.int(8 * unit);
            let all = m.array(count, each);
            (m.global("group", all, 3), unit)
        });
        debug_assert_eq!(of, unit, "halves among words");
        word_at(m, memory, value, fixed, unit, apart)
    }

    fn fields(&mut self, answer: V, of: std::ops::Range<u32>) -> Parts {
        let mut parts = [NOTHING; 4];
        for (part, n) in parts.iter_mut().zip(of) {
            *part = self.o.m.extract(answer, n);
        }
        parts
    }

    /// The byte of the host's view. The constant comes last, where the driver
    /// takes it into the access.
    fn byte(&mut self, view: View, moving: Option<V>, fixed: u32) -> V {
        let m = &mut *self.o.m;
        let moving = match (moving, view.start) {
            (Some(a), Some(b)) => Some(m.bin(Bin::Add, a, b)),
            (a, b) => a.or(b),
        };
        let by = m.i32(fixed);
        match moving {
            Some(moving) if fixed != 0 => m.bin(Bin::Add, moving, by),
            Some(moving) => moving,
            None => by,
        }
    }

    /// What divides the address of an access, as far as it is proved and of use:
    /// its component at least, and no more than four words. DXIL takes it for a
    /// promise of the whole address, the start of the view with it.
    fn divides(&self, view: View, index: Option<Value>, at: Offset, ty: Ty) -> u32 {
        let unit = ty.scalar.bits() / 8;
        // The place of an element is a sum the descriptor has a part in.
        if !self.says.aligned || ty.width == 1 || index.is_some() {
            return unit;
        }
        let moving = at.value.map_or(u32::MAX, |v| low_zeros(self.p, v));
        let zeros = view.on.trailing_zeros().min(moving).min(at.fixed.trailing_zeros());
        unit.max(1 << zeros.min(MOST_DIVIDES.trailing_zeros()))
    }

    /// The byte of a buffer that an access is at. Of an element whose size the
    /// descriptor says the product is made here; one that passes 32 bits is
    /// past every buffer, and so is what stands in its place. The console drops
    /// the low bits of the sum.
    fn place(&mut self, view: View, index: Option<Value>, at: Offset, unit: u32, d: &Def) -> Result<V, Refused> {
        let more = at.value.map(|v| self.part(v, 0));
        let Some(index) = index else { return Ok(self.byte(view, more, at.fixed)) };
        let Some(size) = view.element else {
            return no_rule("elements whose size only the descriptor says, and not the host", d.place);
        };
        if at.fixed > MOST_IN_ELEMENT {
            return no_rule("a field that far into an element whose size the descriptor says", d.place);
        }
        let index = self.part(index, 0);
        let o = &mut self.o;
        let two = o.m.named_struct("dx.types.twoi32", vec![o.t.i32; 2]);
        let both = o.op("dx.op.binaryWithTwoOuts.i32", two, Attr::ReadNone, 42, &[index, size]);
        let (high, low) = (o.m.extract(both, 0), o.m.extract(both, 1));
        let (none, last) = (o.m.i32(0), o.m.i32(LAST_OF_ELEMENT));
        let fits = o.m.cmp(Pred::Eq, high, none);
        let start = o.m.select(fits, low, last);
        let mut sum = o.binary(40, start, last);
        if let Some(more) = more {
            let more = o.binary(40, more, last);
            sum = o.m.bin(Bin::Add, sum, more);
        }
        let whole = o.m.i32(!(unit - 1));
        let sum = o.m.bin(Bin::And, sum, whole);
        Ok(self.byte(view, Some(sum), at.fixed))
    }

    /// `width` words of a constant view. DXIL reads whole rows of four words;
    /// the number of a row has 28 bits, so that a sum that wraps reads the row
    /// the wrapped byte address names.
    fn constants(&mut self, h: V, at: Offset, width: u8, float: bool) -> Parts {
        match at.value {
            Some(v) if low_zeros(self.p, v) < 4 => self.constants_anywhere(h, v, at.fixed, width, float),
            value => self.constants_by_row(h, value, at.fixed, width, float),
        }
    }

    /// Whole rows are added, if anything: the component of each word is known.
    fn constants_by_row(&mut self, h: V, rows: Option<Value>, fixed: u32, width: u8, float: bool) -> Parts {
        let rows = rows.map(|v| self.part(v, 0));
        let o = &mut self.o;
        let mut parts = [NOTHING; 4];
        let mut open = None;
        for (part, k) in parts.iter_mut().zip(0..u32::from(width)) {
            let byte = fixed.wrapping_add(4 * k);
            let row = match open {
                Some((row, answer)) if row == byte / 16 => answer,
                _ => {
                    let index = match rows {
                        None => o.m.i32(byte / 16),
                        Some(rows) => {
                            let more = o.m.i32(byte & !15);
                            let four = o.m.i32(4);
                            let sum = if byte < 16 { rows } else { o.m.bin(Bin::Add, rows, more) };
                            o.m.bin(Bin::LShr, sum, four)
                        }
                    };
                    let answer = o.constant_row(h, index, float);
                    open = Some((byte / 16, answer));
                    answer
                }
            };
            *part = o.m.extract(row, byte / 4 % 4);
        }
        parts
    }

    /// The words may start at any word of a row: word `k` is component
    /// `(c + k) % 4` of row `r + (c + k) / 4`, picked among the four that `c`
    /// can make it. The rows are read once for all words; one past the view is
    /// held by the view.
    fn constants_anywhere(&mut self, h: V, value: Value, fixed: u32, width: u8, float: bool) -> Parts {
        let mut start = self.part(value, 0);
        let o = &mut self.o;
        if fixed != 0 {
            let fixed = o.m.i32(fixed);
            start = o.m.bin(Bin::Add, start, fixed);
        }
        let [one, two, three, four, low] = [1, 2, 3, 4, 0x0FFF_FFFF].map(|k| o.m.i32(k));
        let first = o.m.bin(Bin::LShr, start, four);
        let word = o.m.bin(Bin::LShr, start, two);
        let component = o.m.bin(Bin::And, word, three);
        let mut rows = [o.constant_row(h, first, float); 2];
        if width > 1 {
            let next = o.m.bin(Bin::Add, first, one);
            let next = o.m.bin(Bin::And, next, low);
            rows[1] = o.constant_row(h, next, float);
        }
        let is = [one, two, three].map(|c| o.m.cmp(Pred::Eq, component, c));
        let mut parts = [NOTHING; 4];
        for (part, k) in parts.iter_mut().zip(0..u32::from(width)) {
            let [none, others @ ..] = [0, 1, 2, 3].map(|c| o.m.extract(rows[((k + c) / 4) as usize], (k + c) % 4));
            *part = is.into_iter().zip(others).fold(none, |x, (is, other)| o.m.select(is, other, x));
        }
        parts
    }
}

/// The place of byte `value + fixed` in an array of elements of `unit` bytes.
/// `apart`: the sum does not wrap, but for a fixed part that is taken away; then
/// the elements are added, and the driver takes the fixed ones into the access.
fn word_at(m: &mut Module, array: V, value: Option<V>, fixed: u32, unit: u32, apart: bool) -> V {
    let index = match value {
        None => m.i32(fixed / unit),
        Some(value) if apart && fixed.is_multiple_of(unit) => {
            let count = m.i32(unit.trailing_zeros());
            let index = m.bin(Bin::LShr, value, count);
            let more = m.i32(((fixed as i32) >> unit.trailing_zeros()) as u32);
            if fixed == 0 { index } else { m.bin(Bin::Add, index, more) }
        }
        Some(value) => {
            let (fixed_v, count) = (m.i32(fixed), m.i32(unit.trailing_zeros()));
            let byte = if fixed == 0 { value } else { m.bin(Bin::Add, value, fixed_v) };
            m.bin(Bin::LShr, byte, count)
        }
    };
    m.element(array, index)
}
