//! Tables the program holds itself: `static const` arrays of the source. The
//! console compiler puts them behind the code and reads them by an address made
//! from the place of the line that asks for it. The words end with an
//! `s_endpgm`, and their number stands before them.

use super::super::gfx10::{Fields, Operand};
use super::super::values::Phi;
use super::*;
use crate::clean::{Binding, Bound, Class, Element, Offset, Resource, ResourceId, Shape};
use crate::range::{low_zeros, top};

const END: u32 = 0xBF81_0000;
/// Bytes of an element, the likeliest first.
const STRIDES: [u32; 4] = [16, 12, 8, 4];

/// A place in the code, with more bytes that the program computes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Place {
    base: u32,
    more: Option<Value>,
}

/// One word read from the tables.
#[derive(Debug, Clone, Copy)]
struct Read {
    access: AccessId,
    /// Bytes from the first word behind the code.
    at: Offset,
    /// Where the address the offset is added to stands: the start of a table,
    /// or a fixed place in one.
    base: u32,
    /// Per stride the offset as a number of elements, with a number added to it
    /// that is set when the table's start is known.
    index: [Option<(Value, Value)>; 4],
}

#[derive(Debug, Clone, Default)]
pub(super) struct Tables {
    known: HashMap<Num, Option<Place>>,
    /// Addresses several ways bring, and the bytes of an element of theirs.
    joined: HashMap<Num, u32>,
    on: Option<ResourceId>,
    first: u32,
    reads: Vec<Read>,
}

/// The first byte and the number of the words behind the code, of which `base`
/// is one.
fn behind(code: &[u8], base: u32) -> Option<(u32, Vec<u32>)> {
    let words: Vec<u32> = code.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().expect("4 bytes"))).collect();
    let base = base as usize / 4;
    (2..=base.min(words.len())).rev().find_map(|s| {
        let end = s.checked_add(words[s - 1] as usize)?;
        let whole = words[s - 2] == END && end > base && words.get(end) == Some(&END);
        whole.then(|| (4 * s as u32, words[s..end].to_vec()))
    })
}

impl Lift<'_, '_> {
    /// The place in the code whose address `n` holds the low word of.
    fn place_of(&mut self, n: Num) -> Result<Option<Place>, Refused> {
        if n == NEVER {
            return Ok(None);
        }
        if let Some(&p) = self.tables.known.get(&n) {
            return Ok(p);
        }
        self.tables.known.insert(n, None);
        let (flow, blocks) = (self.flow, self.blocks);
        let Origin::Line { block, line } = flow.graph.origin[n.0 as usize] else { return Ok(None) };
        let Item::Line { block: b, line: i, .. } = &flow.nodes[block].items[line] else { return Ok(None) };
        let (inst, read) = (&blocks[*b].insts[*i], &flow.graph.lines[block][line]);
        let (src, dst) = match &inst.fields {
            Fields::Sop { src, dst, .. } => (&src[..], dst),
            Fields::Valu(v) => (&v.src[..], &v.dst),
            _ => return Ok(None),
        };
        let from = |o: &Operand, k: u8| match *o {
            Operand::Scalar { code, .. } => read.read(Reg::scalar(code + k)),
            Operand::Vector { reg, .. } => read.read(Reg::vector(reg + u16::from(k))),
            _ => None,
        };
        let low = dst.as_ref().is_some_and(|d| match *d {
            Operand::Scalar { code, .. } => read.write(Reg::scalar(code)) == Some(n),
            Operand::Vector { reg, .. } => read.write(Reg::vector(reg)) == Some(n),
            _ => false,
        });
        let found = match inst.name() {
            "s_getpc_b64" if low => Some(Place { base: inst.offset() as u32 + 4, more: None }),
            "s_mov_b32" | "v_mov_b32" | "s_mov_b64" if low => match from(&src[0], 0) {
                Some(m) => self.place_of(m)?,
                None => None,
            },
            // Of an index that is the same in all lanes, or not.
            "v_readfirstlane_b32" if low => match from(&src[0], 0) {
                Some(m) => match self.place_of(m)? {
                    Some(Place { base, more: Some(v) }) => Some(Place { base, more: Some(self.first_lane(v)) }),
                    p => p,
                },
                None => None,
            },
            "s_add_u32" | "v_add_co_u32" => {
                let mut found = None;
                for (x, y) in [(0, 1), (1, 0)] {
                    let Some(m) = from(&src[x], 0) else { continue };
                    let Some(p) = self.place_of(m)? else { continue };
                    let by = self.operand(&src[y], 0, read)?;
                    found = Some(match (self.known(by), p.more) {
                        (Some(k), _) => Place { base: p.base.wrapping_add(k), ..p },
                        (None, None) => Place { more: Some(by), ..p },
                        (None, Some(m)) => Place { more: Some(self.int(Op::IntAdd, &[m, by])), ..p },
                    });
                    break;
                }
                found
            }
            _ => None,
        };
        self.tables.known.insert(n, found);
        Ok(found)
    }

    /// `v` of the first lane, as a product where `v` is one.
    fn first_lane(&mut self, v: Value) -> Value {
        let d = *self.d.p.def(v);
        if d.op == Op::ShiftLeft && self.known(d.args[1]).is_some() {
            let x = self.push(Op::FirstLane, Ty::U32, &[d.args[0]], None);
            return self.int(Op::ShiftLeft, &[x, d.args[1]]);
        }
        self.push(Op::FirstLane, Ty::U32, &[v], None)
    }

    /// Several ways bring an address in the code: the offsets are joined, on
    /// the place the first of them has and in elements as large as its.
    pub(super) fn joined_place(&mut self, phi: &Phi) -> Option<Join> {
        let first = phi.args.iter().find_map(|a| self.tables.known.get(a).copied().flatten())?;
        self.d.p.joins.push(Ty::U32);
        let j = Join(self.d.p.joins.len() as u32 - 1);
        let own = self.push(Op::Join(j), Ty::U32, &[], None);
        let moved = first.more.map(|m| *self.d.p.def(m)).filter(|d| d.op == Op::ShiftLeft);
        let by = moved.map(|d| d.args[1]).filter(|&k| self.known(k).is_some_and(|k| k < 5));
        let more = by.map_or(own, |k| self.int(Op::ShiftLeft, &[own, k]));
        self.tables.known.insert(phi.num, Some(Place { more: Some(more), ..first }));
        self.tables.joined.insert(phi.num, 1 << by.and_then(|k| self.known(k)).unwrap_or(0));
        Some(j)
    }

    /// What `a` adds to the place the address `n` was joined on, in its
    /// elements; `None` where `n` is no address.
    pub(super) fn joined_offset(&mut self, a: Num, n: Num) -> Result<Option<Value>, Refused> {
        let Some(&unit) = self.tables.joined.get(&n) else { return Ok(None) };
        let of = |s: &Self, n| s.tables.known.get(&n).copied().flatten();
        let (Some(from), Some(to)) = (of(self, a), of(self, n)) else {
            return self.refuse("an address in the code or somewhere else");
        };
        let by = from.base.wrapping_sub(to.base);
        let whole = in_elements(by, unit).map(|k| self.word(k));
        let more = match from.more {
            Some(m) => self.elements(m, unit),
            None => Some(self.word(0)),
        };
        match (whole, more) {
            (Some(whole), Some(more)) if self.known(more) == Some(0) => Ok(Some(whole)),
            (Some(whole), Some(more)) if self.known(whole) == Some(0) => Ok(Some(more)),
            (Some(whole), Some(more)) => Ok(Some(self.int(Op::IntAdd, &[more, whole]))),
            _ => self.refuse("addresses in the code of several makes"),
        }
    }

    /// A line that makes an address in the code or reads there; `false` for
    /// every other.
    pub(super) fn table_line(&mut self, inst: &Inst, line: &Line) -> Result<bool, Refused> {
        let name = inst.name();
        let register = |o: &Operand| match *o {
            Operand::Scalar { code, .. } => line.read(Reg::scalar(code)),
            Operand::Vector { reg, .. } => line.read(Reg::vector(reg)),
            _ => None,
        };
        match &inst.fields {
            Fields::Sop { dst: Some(dst), src, .. } if name == "s_lshl_b64" => self.shifted(dst, &src[0], &src[1], line),
            Fields::Valu(v) if name == "v_lshlrev_b64" => match &v.dst {
                Some(dst) => self.shifted(dst, &v.src[1], &v.src[0], line),
                None => Ok(false),
            },
            // Here, and not where it is first read, are its parts at hand.
            Fields::Sop { dst: Some(dst), .. } if matches!(name, "s_getpc_b64" | "s_mov_b64" | "s_mov_b32" | "s_add_u32") => {
                self.is_address(dst, line)
            }
            Fields::Valu(v) if matches!(name, "v_mov_b32" | "v_add_co_u32" | "v_readfirstlane_b32") => match &v.dst {
                Some(dst) => self.is_address(dst, line),
                None => Ok(false),
            },
            Fields::Smem { data: Some(data), base, offset, soffset, .. } if name.starts_with("s_load_dword") => {
                let Some(from) = register(base).map(|n| self.place_of(n)).transpose()?.flatten() else { return Ok(false) };
                let by = self.operand(soffset, 0, line)?;
                self.read_table(from, *offset as u32, Some(by), data, line)
            }
            Fields::Flat { dst: Some(dst), addr: Some(addr), saddr, offset, lds: false, .. }
                if (name.starts_with("global_load_dword") || name == "global_load_ushort")
                    && matches!(saddr, None | Some(Operand::Scalar { code: NULL, .. })) =>
            {
                let Some(from) = register(addr).map(|n| self.place_of(n)).transpose()?.flatten() else {
                    // Of the walk of a ray, perhaps.
                    return if self.traces { Ok(false) } else { self.refuse("a read by an address of unknown make") };
                };
                let fixed = i32::from(*offset) as u32;
                if name == "global_load_ushort" { self.read_half(from, fixed, dst, line) } else { self.read_table(from, fixed, None, dst, line) }
            }
            _ => Ok(false),
        }
    }

    fn is_address(&mut self, dst: &Operand, line: &Line) -> Result<bool, Refused> {
        let low = match *dst {
            Operand::Scalar { code, .. } => line.write(Reg::scalar(code)),
            Operand::Vector { reg, .. } => line.write(Reg::vector(reg)),
            _ => None,
        };
        Ok(low.map(|n| self.place_of(n)).transpose()?.flatten().is_some())
    }

    /// `v << by` of 64 bits: an index as bytes.
    fn shifted(&mut self, dst: &Operand, v: &Operand, by: &Operand, line: &Line) -> Result<bool, Refused> {
        let by = self.operand(by, 0, line)?;
        let low = self.operand(v, 0, line)?;
        let Some(k @ 1..=31) = self.known(by) else {
            let high = self.operand(v, 1, line)?;
            let both = self.shifted_by(low, high, by);
            self.result(dst, &both, line);
            return Ok(true);
        };
        let first = self.int(Op::ShiftLeft, &[low, by]);
        let Ok(high) = self.operand(v, 1, line) else {
            self.result(dst, &[first], line);
            return Ok(true);
        };
        let rest = self.word(32 - k);
        let (moved, carried) = (self.int(Op::ShiftLeft, &[high, by]), self.int(Op::ShiftRight, &[low, rest]));
        let second = self.int(Op::Or, &[moved, carried]);
        self.result(dst, &[first, second], line);
        Ok(true)
    }

    /// `(high, low) << by` for a number of bits that is only known at run time;
    /// the console takes it modulo 64, a shift of the clean program modulo 32.
    fn shifted_by(&mut self, low: Value, high: Value, by: Value) -> [Value; 2] {
        let (one, half, zero) = (self.word(1), self.word(32), self.word(0));
        let bit = self.int(Op::And, &[by, half]);
        let far = self.compare(Compare::IntNe, Scalar::U32, bit, zero);
        let moved = self.int(Op::ShiftLeft, &[low, by]);
        let first = self.select(far, zero, moved);
        // What passes into the high word, right for a shift by 0 too. Of a bit
        // alone, as in `1 << n`, nothing does.
        let mut near = match self.known(high) {
            Some(0) => zero,
            _ => self.int(Op::ShiftLeft, &[high, by]),
        };
        if self.known(low).is_none_or(|k| k > 1) {
            let rest = self.int(Op::ShiftRight, &[low, one]);
            let less = self.int(Op::Not, &[by]);
            let carried = self.int(Op::ShiftRight, &[rest, less]);
            near = if near == zero { carried } else { self.int(Op::Or, &[near, carried]) };
        }
        [first, self.select(far, moved, near)]
    }

    /// The words `from` leads to, one access each: a table's elements are found
    /// when all its reads are known.
    fn read_table(&mut self, from: Place, fixed: u32, more: Option<Value>, to: &Operand, line: &Line) -> Result<bool, Refused> {
        self.find_tables(from)?;
        let mut at = Offset { value: None, fixed };
        for by in from.more.into_iter().chain(more) {
            self.add_offset(&mut at, by);
        }
        let index = STRIDES.map(|stride| at.value.and_then(|v| self.elements(v, stride)));
        let base = from.base.wrapping_sub(self.tables.first);
        let (Operand::Scalar { dwords, .. } | Operand::Vector { dwords, .. }) = *to else { return Ok(false) };
        let mut parts = Vec::new();
        for k in 0..dwords {
            let index = index.map(|v| v.map(|v| self.moved(v)));
            let own = Offset { value: at.value, fixed: base.wrapping_add(at.fixed).wrapping_add(4 * u32::from(k)) };
            parts.push(self.table_word(own, base, index)?);
        }
        self.result(to, &parts, line);
        Ok(true)
    }

    /// The words behind the code, of which `from` is one.
    fn find_tables(&mut self, from: Place) -> Result<ResourceId, Refused> {
        if let Some(on) = self.tables.on {
            return Ok(on);
        }
        let Some((first, words)) = behind(&self.native.code, from.base) else {
            return self.refuse("a read of the code that finds no table");
        };
        self.d.p.resources.push(table(words));
        let on = ResourceId(self.d.p.resources.len() as u32 - 1);
        (self.tables.on, self.tables.first) = (Some(on), first);
        Ok(on)
    }

    fn table_word(&mut self, at: Offset, base: u32, index: [Option<(Value, Value)>; 4]) -> Result<Value, Refused> {
        let on = self.tables.on.map(|resource| Binding { resource, index: None, per_lane: false });
        let what = What::Load { mask: 1, level: None };
        let v = self.access(Access { on, at: Address::Bytes(at), what, field: None, coherent: false }, Ty::U32);
        self.now.push(Stmt::Let(v));
        if let Op::Access(access) = self.d.p.def(v).op {
            self.tables.reads.push(Read { access, at, base, index });
        }
        Ok(v)
    }

    /// An element of a table of 16 bits, which stand two in a word: `t[i >> 1]`
    /// moved down by the half that `i` is in.
    fn read_half(&mut self, from: Place, fixed: u32, to: &Operand, line: &Line) -> Result<bool, Refused> {
        self.find_tables(from)?;
        let at = from.base.wrapping_sub(self.tables.first).wrapping_add(fixed);
        let index = match from.more {
            Some(v) => self.elements(v, 2),
            None => Some(self.word(0)),
        };
        let Some(index) = index.filter(|_| at.is_multiple_of(2)) else {
            return self.refuse("a half of a table at an odd byte");
        };
        let [one, four, low] = [1, 4, 0xFFFF].map(|k| self.word(k));
        let start = self.word(at / 2);
        let index = self.int(Op::IntAdd, &[index, start]);
        let own = self.int(Op::ShiftRight, &[index, one]);
        let word = match self.known(own) {
            Some(k) => self.table_word(Offset { value: None, fixed: 4 * k }, 0, [None; 4])?,
            None => {
                let bytes = self.word(2);
                let bytes = self.int(Op::ShiftLeft, &[own, bytes]);
                let own = self.moved(own);
                self.table_word(Offset { value: Some(bytes), fixed: 0 }, 0, [None, None, None, Some(own)])?
            }
        };
        let half = self.int(Op::And, &[index, one]);
        let by = self.int(Op::ShiftLeft, &[half, four]);
        let moved = self.int(Op::ShiftRight, &[word, by]);
        let v = self.int(Op::And, &[moved, low]);
        self.result(to, &[v], line);
        Ok(true)
    }

    /// `v` and a number added to it, which is 0 until somebody sets it.
    fn moved(&mut self, v: Value) -> (Value, Value) {
        let more = self.define(Op::Constant(0), Ty::U32, &[], None);
        self.d.p.values[more.0 as usize].place = u32::MAX;
        (self.push(Op::IntAdd, Ty::U32, &[v, more], None), more)
    }

    /// `v / stride` where `v` is made as a product of it.
    fn elements(&mut self, v: Value, stride: u32) -> Option<Value> {
        if stride == 1 {
            return Some(v);
        }
        if let Some(k) = self.known(v) {
            return in_elements(k, stride).map(|k| self.word(k));
        }
        let d = *self.d.p.def(v);
        match d.op {
            Op::IntAdd => {
                let (a, b) = (self.elements(d.args[0], stride)?, self.elements(d.args[1], stride)?);
                Some(self.int(Op::IntAdd, &[a, b]))
            }
            Op::ShiftLeft | Op::IntMul | Op::UnsignedMul24 => {
                let k = self.known(d.args[1])?;
                let by = if d.op == Op::ShiftLeft { 1u32.checked_shl(k)? } else { k };
                if by == 0 {
                    return None;
                }
                if by.is_multiple_of(stride) {
                    let left = self.word(by / stride);
                    return Some(if by == stride { d.args[0] } else { self.int(Op::IntMul, &[d.args[0], left]) });
                }
                stride.is_multiple_of(by).then(|| self.elements(d.args[0], stride / by))?
            }
            _ if stride == 4 && low_zeros(&self.d.p, v) >= 2 => {
                let two = self.word(2);
                Some(self.int(Op::ShiftRight, &[v, two]))
            }
            _ => None,
        }
    }

    /// Gives each table its own words, and each read its element. Two tables
    /// are told apart where no read of the one can come into the other; else
    /// they stay one, which is as right.
    pub(super) fn tables_apart(&mut self) -> Result<(), Refused> {
        let Some(on) = self.tables.on else { return Ok(()) };
        let reads = std::mem::take(&mut self.tables.reads);
        let Bound::Held(words) = self.d.p.resources[on.0 as usize].bound.clone() else { return Ok(()) };
        let size = 4 * words.len() as u32;
        let mut starts: Vec<u32> = reads.iter().map(|r| r.base).filter(|&b| b != 0 && b < size && b % 4 == 0).collect();
        starts.sort_unstable();
        starts.dedup();
        let p = &self.d.p;
        // The first and the last byte a read may touch.
        let ways: Vec<(u32, u32)> = reads
            .iter()
            .map(|r| match r.at.value {
                None => (r.at.fixed, r.at.fixed),
                Some(v) => match r.at.fixed.checked_add(top(p, v)) {
                    Some(last) if last < 1 << 31 => (r.at.fixed, last),
                    _ => (0, size),
                },
            })
            .collect();
        starts.retain(|&s| ways.iter().any(|w| w.0 < s) && ways.iter().all(|w| w.1 < s || w.0 >= s));
        starts.insert(0, 0);
        starts.push(size);
        for t in starts.windows(2) {
            let own: Vec<&Read> = reads.iter().zip(&ways).filter(|(_, w)| (t[0]..t[1]).contains(&w.0)).map(|(r, _)| r).collect();
            let moves = own.iter().any(|r| r.at.value.is_some());
            let fits = |k: &usize| {
                let stride = STRIDES[*k];
                (t[1] - t[0]) % stride == 0 && own.iter().all(|r| r.at.value.is_none() || r.index[*k].is_some())
            };
            let Some(k) = (0..4).filter(|&k| moves || k == 3).find(fits) else {
                return self.refuse("a table of the program read off a word");
            };
            let stride = STRIDES[k];
            let to = if t[0] == 0 {
                on
            } else {
                self.d.p.resources.push(table(vec![]));
                ResourceId(self.d.p.resources.len() as u32 - 1)
            };
            let part = words[t[0] as usize / 4..t[1] as usize / 4].to_vec();
            self.d.p.resources[to.0 as usize] = Resource { shape: Shape::Structured { stride }, ..table(part) };
            for r in own {
                let at = r.at.fixed.wrapping_sub(t[0]);
                // A fixed part below the start belongs to an index that makes
                // up for it.
                let (whole, byte) = ((at as i32).div_euclid(stride as i32) as u32, at.wrapping_add(16 * stride) % stride);
                let index = match r.index[k] {
                    Some((sum, more)) if r.at.value.is_some() => {
                        self.d.p.values[more.0 as usize].op = Op::Constant(whole);
                        if whole == 0 { self.d.p.def(sum).args[0] } else { sum }
                    }
                    _ => self.constant(whole, Scalar::U32),
                };
                let a = &mut self.d.p.accesses[r.access.0 as usize];
                a.on = Some(Binding { resource: to, index: None, per_lane: false });
                a.at = Address::Element { index, byte: Offset { value: None, fixed: byte } };
            }
        }
        Ok(())
    }
}

/// Bytes as a number of elements; a place in front of another one is some below
/// zero, not a quarter of the largest word above it.
fn in_elements(bytes: u32, size: u32) -> Option<u32> {
    let (bytes, size) = (bytes as i32, size as i32);
    (bytes % size == 0).then(|| (bytes / size) as u32)
}

fn table(words: Vec<u32>) -> Resource {
    Resource {
        class: Class::Read,
        shape: Shape::Bytes,
        element: Element::None,
        channels: 0,
        bound: Bound::Held(words),
        layout: vec![],
        register: None,
        ordered: false,
    }
}
