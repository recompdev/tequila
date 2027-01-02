//! Which resource an access is on: the descriptor in the registers is followed
//! back to the table, heap, root parameter or constants it was made from. This
//! needs the registers: a descriptor is no value of the clean program.

use super::super::container::{Kind, Param};
use super::super::gfx10::Fields;
use super::super::samplers;
use super::*;
use crate::clean::{Binding, Bound, Class, Element, Resource, ResourceId, Shape};
use crate::range::{low_zeros, top};

/// A place in memory a root parameter points to: fixed bytes, and more from a
/// register.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Pointer {
    pub param: Param,
    pub fixed: i64,
    pub more: Option<Value>,
    /// Lanes may have different ones.
    pub per_lane: bool,
}

/// Where one word of a descriptor comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    Fixed(u32),
    Loaded(Pointer),
    /// Word `n` of a root parameter.
    Param(Param, u8),
    Made(Num),
}

/// What the instruction says about the resource.
#[derive(Debug, Clone, Copy)]
pub(super) struct Asked {
    pub shape: Option<Shape>,
    pub element: Element,
    pub channels: u8,
    pub writes: bool,
    pub class: Option<Class>,
    /// It is read by element.
    pub elements: bool,
}

impl Asked {
    /// Bytes, by the class and stride the container gives.
    pub const BYTES: Asked =
        Asked { shape: None, element: Element::None, channels: 0, writes: false, class: None, elements: false };
    /// A texture that is asked for its size and never read. The width and the
    /// height come from the same bits whatever its shape is; what only one shape
    /// has, as the depth, is refused.
    pub const SIZE: Asked =
        Asked { shape: Some(Shape::Texture2D { array: false, samples: false }), element: Element::Float, channels: 1, writes: false, class: None, elements: false };
}

/// The same operands give the same word, wherever it is worked out.
fn of_its_numbers_alone(op: Op) -> bool {
    matches!(op, Op::IntAdd | Op::IntMul | Op::ShiftLeft | Op::ShiftRight | Op::And | Op::Or)
}

impl Lift<'_, '_> {
    /// The first number a word was copied from.
    pub(super) fn source_of(&mut self, mut n: Num) -> Result<Source, Refused> {
        let flow = self.flow;
        let blocks = self.blocks;
        loop {
            if n == NEVER {
                return self.refuse("a descriptor word nobody wrote");
            }
            let (block, line) = match flow.graph.origin[n.0 as usize] {
                Origin::Entry(r) => {
                    let code = r.0 as u8;
                    let own = |p: &&Param| {
                        r.is_scalar() && (p.user_data..p.user_data + p.words.min(64) as u8).contains(&code)
                    };
                    let param = self.native.params.iter().find(own);
                    return Ok(param.map_or(Source::Made(n), |p| Source::Param(*p, code - p.user_data)));
                }
                Origin::Phi { block, phi } => {
                    // The same word, loaded in each arm.
                    let args = &flow.graph.phis[block][phi].args;
                    if args.iter().any(|&a| a == NEVER || flow.graph.dominates(block, flow.graph.home(a))) {
                        return Ok(Source::Made(n));
                    }
                    let mut first = self.source_of(args[0])?;
                    for &a in &args[1..] {
                        let other = self.source_of(a)?;
                        match self.one_source(first, other) {
                            Some(one) => first = one,
                            None => return Ok(Source::Made(n)),
                        }
                    }
                    return Ok(if let Source::Made(_) = first { Source::Made(n) } else { first });
                }
                Origin::Line { block, line } => (block, line),
            };
            let Item::Line { block: b, line: i, .. } = &flow.nodes[block].items[line] else {
                return Ok(Source::Made(n));
            };
            let read = &flow.graph.lines[block][line];
            let inst = &blocks[*b].insts[*i];
            // Which word of the result it is.
            let word = |op: &Operand| match *op {
                Operand::Scalar { code, .. } => {
                    read.writes.iter().find(|w| w.1 == n).map_or(0, |w| w.0.0 as u8 - code)
                }
                _ => 0,
            };
            match &inst.fields {
                Fields::Sop { dst: Some(dst), src, .. } if inst.name().starts_with("s_mov_b") => {
                    let k = word(dst);
                    if let Operand::Scalar { code, .. } = src[0] {
                        match read.read(Reg::scalar(code + k)) {
                            Some(from) => n = from,
                            None => return Ok(Source::Made(n)),
                        }
                    } else {
                        let v = self.operand(&src[0], k, read)?;
                        return Ok(self.known(v).map_or(Source::Made(n), Source::Fixed));
                    }
                }
                // A word that a register keeps for each lane.
                Fields::Valu(v)
                    if inst.name() == "v_mov_b32" && v.neg | v.abs == 0 && v.sdwa.is_none() && v.dpp.is_none() =>
                {
                    let from = match v.src[0] {
                        Operand::Scalar { code, .. } => read.read(Reg::scalar(code)),
                        Operand::Vector { reg, .. } => read.read(Reg::vector(reg)),
                        _ => None,
                    };
                    match from {
                        Some(from) => n = from,
                        None => return Ok(Source::Made(n)),
                    }
                }
                Fields::Sop { src, .. } if inst.name() == "s_brev_b32" => {
                    let v = self.operand(&src[0], 0, read)?;
                    return Ok(self.known(v).map_or(Source::Made(n), |b| Source::Fixed(b.reverse_bits())));
                }
                Fields::Sop { imm: Some(i), .. } if inst.name() == "s_movk_i32" => {
                    return Ok(Source::Fixed(i32::from(*i as i16) as u32));
                }
                Fields::Smem { data: Some(d), base, offset, soffset, .. } if inst.name().starts_with("s_load_") => {
                    let mut p = self.pointer(base, read)?;
                    p.fixed += i64::from(*offset) + 4 * i64::from(word(d));
                    let by = self.offset_of(soffset, read)?;
                    self.further(&mut p, by);
                    p.per_lane |= self.differs(soffset, read);
                    return Ok(Source::Loaded(p));
                }
                _ => return Ok(Source::Made(n)),
            }
        }
    }

    /// The source that two ways have in common, if they have one. Each may have
    /// worked out the same offset in lines of its own.
    fn one_source(&mut self, a: Source, b: Source) -> Option<Source> {
        if a == b {
            return Some(a);
        }
        let (Source::Loaded(p), Source::Loaded(q)) = (a, b) else { return None };
        if (p.param, p.fixed) != (q.param, q.fixed) {
            return None;
        }
        let more = Some(self.one_value(p.more?, q.more?)?);
        Some(Source::Loaded(Pointer { more, per_lane: p.per_lane || q.per_lane, ..p }))
    }

    /// The same sum or shift of the same numbers, made again: the lines of
    /// either way are not seen behind both, what they both read is.
    fn one_value(&mut self, a: Value, b: Value) -> Option<Value> {
        if a == b {
            return Some(a);
        }
        if let Some(&v) = self.alike.get(&(a, b)) {
            return Some(v);
        }
        let (d, e) = (*self.d.p.def(a), *self.d.p.def(b));
        if d.op != e.op || !of_its_numbers_alone(d.op) {
            return None;
        }
        let args = [self.one_value(d.args[0], e.args[0])?, self.one_value(d.args[1], e.args[1])?];
        let v = self.int(d.op, &args);
        self.alike.insert((a, b), v);
        Some(v)
    }

    /// Whether both are one descriptor. Its index may be worked out anew for
    /// each of its words that is asked for.
    pub(super) fn same_binding(&self, a: Binding, b: Binding) -> bool {
        let same = match (a.index, b.index) {
            (Some(x), Some(y)) => self.same_number(x, y),
            (x, y) => x == y,
        };
        same && Binding { index: b.index, ..a } == b
    }

    /// Whether both are the same sum or shift of the same numbers.
    fn same_number(&self, a: Value, b: Value) -> bool {
        if a == b || self.known(a).is_some_and(|x| self.known(b) == Some(x)) {
            return true;
        }
        let (d, e) = (self.d.p.def(a), self.d.p.def(b));
        d.op == e.op && of_its_numbers_alone(d.op) && (0..2).all(|n| self.same_number(d.args[n], e.args[n]))
    }

    fn further(&mut self, p: &mut Pointer, by: Value) {
        match (self.known(by), p.more) {
            (Some(b), _) => p.fixed += i64::from(b),
            (None, None) => p.more = Some(by),
            (None, Some(m)) => p.more = Some(self.int(Op::IntAdd, &[m, by])),
        }
    }

    /// The offset of a load. A line further down may be asked for before it is
    /// read; the word it moves is there already.
    fn offset_of(&mut self, op: &Operand, line: &Line) -> Result<Value, Refused> {
        let (blocks, flow) = (self.blocks, self.flow);
        if let Operand::Scalar { code, .. } = *op
            && let Some(n) = line.read(Reg::scalar(code)).filter(|&n| n != NEVER)
            && let Origin::Line { block, line: at } = flow.graph.origin[n.0 as usize]
            && let Item::Line { block: b, line: i, .. } = &flow.nodes[block].items[at]
            && super::super::waterfall::per_lane(&blocks[*b].insts[*i])
            && let Fields::Valu(v) = &blocks[*b].insts[*i].fields
        {
            return self.operand(&v.src[0], 0, &flow.graph.lines[block][at]);
        }
        self.operand(op, 0, line)
    }

    /// Whether a scalar register holds a word per lane, or is made or read from
    /// memory with one. What another way brings to a register is not asked: the
    /// lines of a turn come one behind the other, and outside the turns the
    /// console has one word for all lanes.
    fn differs(&self, op: &Operand, line: &Line) -> bool {
        let Operand::Scalar { code, .. } = *op else { return false };
        let mut open: Vec<Num> = line.read(Reg::scalar(code)).into_iter().collect();
        let mut seen = crate::hash::Set::default();
        while let Some(n) = open.pop() {
            let Some(Origin::Line { block, line }) = self.flow.graph.origin.get(n.0 as usize).copied() else { continue };
            let Item::Line { block: b, line: i, .. } = &self.flow.nodes[block].items[line] else { continue };
            let inst = &self.blocks[*b].insts[*i];
            if !seen.insert(n) {
                continue;
            }
            if super::super::waterfall::per_lane(inst) {
                return true;
            }
            if matches!(inst.fields, Fields::Sop { .. } | Fields::Smem { .. }) {
                open.extend(self.flow.graph.lines[block][line].reads.iter().map(|r| r.1));
            }
        }
        false
    }

    /// The address in a pair of registers.
    pub(super) fn pointer(&mut self, base: &Operand, line: &Line) -> Result<Pointer, Refused> {
        let Operand::Scalar { code, .. } = *base else { return self.refuse("an address in no register") };
        match line.read(Reg::scalar(code)) {
            Some(n) => self.address(n),
            None => self.refuse("an address in a lane mask"),
        }
    }

    fn address(&mut self, n: Num) -> Result<Pointer, Refused> {
        let made = match self.source_of(n)? {
            Source::Param(param, 0) if param.root != Root::Constants => {
                return Ok(Pointer { param, fixed: 0, more: None, per_lane: false });
            }
            Source::Made(made) => made,
            _ => return self.refuse("an address that is itself read from memory"),
        };
        // A sum of an address and an offset.
        let flow = self.flow;
        let blocks = self.blocks;
        if let Origin::Line { block, line } = flow.graph.origin[made.0 as usize]
            && let Item::Line { block: b, line: i, .. } = &flow.nodes[block].items[line]
            && blocks[*b].insts[*i].name() == "s_add_u32"
            && let Fields::Sop { src, .. } = &blocks[*b].insts[*i].fields
        {
            let read = &flow.graph.lines[block][line];
            for (x, y) in [(0, 1), (1, 0)] {
                let Operand::Scalar { code, .. } = src[x] else { continue };
                let Some(from) = read.read(Reg::scalar(code)) else { continue };
                if let Ok(mut p) = self.address(from) {
                    let by = self.operand(&src[y], 0, read)?;
                    self.further(&mut p, by);
                    return Ok(p);
                }
            }
        }
        self.refuse("an address of unknown make")
    }

    /// The resource whose descriptor `op` holds.
    pub(super) fn resource(&mut self, op: &Operand, line: &Line, ask: Asked) -> Result<Binding, Refused> {
        let Operand::Scalar { code, dwords } = *op else { return self.refuse("a descriptor in no register") };
        let mut words = Vec::new();
        for k in 0..dwords {
            let Some(n) = line.read(Reg::scalar(code + k)) else { return self.refuse("a descriptor in a lane mask") };
            words.push(self.source_of(n)?);
        }
        let sampler = ask.class == Some(Class::Sampler);
        let fixed = words.iter().map(|w| if let Source::Fixed(x) = w { Some(*x) } else { None });
        if let Some(fixed) = fixed.collect::<Option<Vec<u32>>>()
            && sampler
        {
            let shape = ask.shape.unwrap_or(Shape::Sampler { compares: false });
            let bound = Bound::Fixed(match samplers::decode(&fixed, shape == Shape::Sampler { compares: true }) {
                Ok(s) => s,
                Err(why) => return self.refuse(why),
            });
            return Ok(self.bound(bound, Class::Sampler, shape, ask, None, None));
        }
        if let Source::Param(p, 0) = words[0]
            && p.root == Root::Address
        {
            return self.found(Bound::Root { slot: p.slot }, p, 0, None, ask);
        }
        let Source::Loaded(first) = words[0] else {
            return self.refuse("a descriptor chosen while the program runs");
        };
        let next = |k: usize| Source::Loaded(Pointer { fixed: first.fixed + 4 * k as i64, ..first });
        if words.iter().enumerate().any(|(k, w)| *w != next(k)) {
            return self.refuse("a descriptor put together from several");
        }
        self.whole(first, ask)
    }

    /// The resource whose descriptor starts at `first`.
    fn whole(&mut self, first: Pointer, ask: Asked) -> Result<Binding, Refused> {
        let size = if ask.class == Some(Class::Sampler) { 16 } else { 32 };
        let mut index = match first.more {
            Some(v) => Some(self.divided(v, size)?),
            None => None,
        };
        let on = if matches!(first.param.root, Root::ResourceHeap | Root::SamplerHeap) {
            let fixed = self.word((first.fixed / i64::from(size)) as u32);
            index = Some(match index {
                Some(v) if first.fixed == 0 => v,
                Some(v) => self.int(Op::IntAdd, &[v, fixed]),
                None => fixed,
            });
            self.found(Bound::Heap, first.param, 0, index, ask)?
        } else {
            let dword = (first.fixed / 4) as u32;
            let slot = first.param.slot;
            self.found(Bound::Table { slot, dword, count: Some(1) }, first.param, dword, index, ask)?
        };
        Ok(Binding { per_lane: first.per_lane, ..on })
    }

    /// The resource and the word of its descriptor that `n` is.
    pub(super) fn descriptor_at(&mut self, n: Num) -> Result<Option<(Binding, u8)>, Refused> {
        let Source::Loaded(at) = self.source_of(n)? else { return Ok(None) };
        if at.fixed < 0 || !matches!(at.param.root, Root::Table | Root::ResourceHeap) {
            return Ok(None);
        }
        let word = (at.fixed / 4 % 8) as u8;
        let first = Pointer { fixed: at.fixed - 4 * i64::from(word), ..at };
        let seen = self.seen_as(|s, n| matches!(s.source_of(n), Ok(Source::Loaded(p)) if s.same_place(p, first)));
        let ask = match seen {
            Some(ask) => ask,
            // Eight words are a texture's.
            None if self.loaded_words(n) != Some(4) => Asked::SIZE,
            None => Asked::BYTES,
        };
        Ok(Some((self.whole(first, ask)?, word)))
    }

    fn same_place(&self, a: Pointer, b: Pointer) -> bool {
        let sum = |v: Option<Value>| v.map(|v| self.d.p.def(v)).filter(|d| d.op == Op::IntAdd).map(|d| d.args);
        let alike = a.more == b.more || sum(a.more).is_some_and(|x| sum(b.more) == Some(x));
        (a.param, a.fixed) == (b.param, b.fixed) && alike
    }

    /// How many words the load that made `n` has read.
    fn loaded_words(&self, n: Num) -> Option<usize> {
        let Origin::Line { block, line } = self.flow.graph.origin[n.0 as usize] else { return None };
        Some(self.flow.graph.lines[block][line].writes.len())
    }

    /// What a number of descriptors keeps where the console makes a place in
    /// bytes of it, `<< up` in 32 bits: the engine has marks of its own in the
    /// bits above, and hands the number over with them.
    fn without_marks(&mut self, v: Value, up: u32) -> Value {
        let keeps = u32::MAX >> up;
        // The first lane's is one of the numbers the lanes have.
        let mut of = v;
        while self.d.p.def(of).op == Op::FirstLane {
            of = self.d.p.def(of).args[0];
        }
        if top(&self.d.p, of) <= keeps {
            return v;
        }
        let keeps = self.word(keeps);
        self.int(Op::And, &[v, keeps])
    }

    /// `v / size` where `v` is made as a product of it: the quotient of the
    /// product as it is, whose top was lost where it is made.
    pub(super) fn divided(&mut self, v: Value, size: u32) -> Result<Value, Refused> {
        let d = *self.d.p.def(v);
        let by = Some(d.args[1]).filter(|&b| b != Value::NONE).and_then(|b| self.known(b));
        match (d.op, by) {
            (Op::IntMul, Some(k)) if k == size => Ok(self.without_marks(d.args[0], size.ilog2())),
            (Op::ShiftLeft, Some(k)) if k < 32 && 1 << k >= size => {
                let v = self.without_marks(d.args[0], k);
                let k = self.word(k - size.ilog2());
                Ok(self.int(Op::ShiftLeft, &[v, k]))
            }
            // The first lane's one: of the number, as it is asked for.
            (Op::FirstLane, _) if self.is_multiple(d.args[0], size.ilog2()) => {
                let of = self.divided(d.args[0], size)?;
                Ok(self.push(Op::FirstLane, Ty::U32, &[of], None))
            }
            _ if self.is_multiple(v, size.ilog2()) => {
                let k = self.word(size.ilog2());
                Ok(self.int(Op::ShiftRight, &[v, k]))
            }
            // The compiler moves an index to a scalar register after the shift.
            (Op::FirstLane, _) => {
                let v = self.divided(d.args[0], size)?;
                Ok(self.push(Op::FirstLane, d.ty, &[v], None))
            }
            _ => self.refuse("a descriptor index that is no whole number of descriptors"),
        }
    }

    /// Whether the `zeros` low bits of `v` are 0, whichever way it came.
    fn is_multiple(&self, v: Value, zeros: u32) -> bool {
        let g = &self.flow.graph;
        let (mut open, mut seen) = (vec![v], crate::hash::Set::default());
        while let Some(v) = open.pop() {
            if low_zeros(&self.d.p, v) >= zeros || !seen.insert(v) {
                continue;
            }
            let d = self.d.p.def(v);
            match d.op {
                Op::FirstLane => open.push(d.args[0]),
                Op::IntAdd | Op::IntSub | Op::Or => open.extend(&d.args[..2]),
                Op::Select => open.extend(&d.args[1..3]),
                Op::Join(_) => {
                    let joined = g.phis.iter().flatten().find(|phi| self.of[phi.num.0 as usize] == Some(v));
                    let Some(phi) = joined else { return false };
                    for &a in phi.args.iter().filter(|&&a| a != NEVER) {
                        // A way back of a loop has no value yet.
                        let Some(from) = self.of[a.0 as usize] else { return false };
                        open.push(from);
                    }
                }
                _ => return false,
            }
        }
        true
    }

    fn found(
        &mut self,
        mut bound: Bound,
        param: Param,
        dword: u32,
        mut index: Option<Value>,
        ask: Asked,
    ) -> Result<Binding, Refused> {
        let samplers = ask.class == Some(Class::Sampler);
        let near = self.native.used.iter().filter(|u| {
            u.slot == param.slot
                && u.root == param.root
                && u.table_dword <= dword
                && (u.kind == Kind::Sampler) == samplers
        });
        let used = near.max_by_key(|u| u.table_dword).copied().filter(|_| bound != Bound::Heap);
        // Without an index the container names the descriptor itself.
        let used = used.filter(|u| index.is_some() || u.table_dword == dword);
        let class = match (ask.class, used.map(|u| u.kind)) {
            (Some(c), _) => c,
            (None, Some(Kind::Srv)) => Class::Read,
            (None, Some(Kind::Uav)) => Class::Write,
            (None, Some(Kind::Cbv)) => Class::Constants,
            _ if ask.writes => Class::Write,
            _ => Class::Read,
        };
        let stride = used.map_or(0, |u| u.stride);
        let shape = ask.shape.unwrap_or(match class {
            Class::Read | Class::Write if stride > 1 => Shape::Structured { stride },
            Class::Read | Class::Write if ask.elements => Shape::Structured { stride: 0 },
            _ => Shape::Bytes,
        });
        if let (Bound::Table { dword: own, count, .. }, Some(i)) = (&mut bound, index) {
            *count = None;
            if let Some(u) = used
                && u.table_dword != *own
            {
                let more = self.word((*own - u.table_dword) / if samplers { 4 } else { 8 });
                *own = u.table_dword;
                index = Some(self.int(Op::IntAdd, &[i, more]));
            }
        }
        Ok(self.bound(bound, class, shape, ask, used.map(|u| u.register), index))
    }

    fn bound(
        &mut self,
        bound: Bound,
        class: Class,
        shape: Shape,
        ask: Asked,
        register: Option<u32>,
        index: Option<Value>,
    ) -> Binding {
        let resources = &mut self.d.p.resources;
        // Numbers of 64 bits want a view of their own.
        let long = |e: Element| e == Element::Long;
        let same = |r: &Resource| {
            r.bound == bound && r.class == class && r.shape == shape && long(r.element) == long(ask.element)
        };
        let k = resources.iter().position(same).unwrap_or_else(|| {
            let (element, channels) = (ask.element, ask.channels);
            let layout = vec![];
            resources.push(Resource { class, shape, element, channels, bound, layout, register, ordered: false });
            resources.len() - 1
        });
        resources[k].channels = resources[k].channels.max(ask.channels);
        Binding { resource: ResourceId(k as u32), index, per_lane: false }
    }

    /// Whether a load of `inst` sees what other groups write; one of the ordered
    /// part does, and says so by its view. A view that is written there for no
    /// reason of its own is ordered too, which only costs time.
    pub(super) fn sees_others(&mut self, inst: &Inst, on: ResourceId, glc: bool) -> bool {
        let r = &mut self.d.p.resources[on.0 as usize];
        let written = r.class == Class::Write;
        r.ordered |= inst.ordered && written;
        glc && written && !inst.ordered
    }

    /// A buffer read through its root address alone; `None` for the address of
    /// a table or a heap, which hold descriptors.
    pub(super) fn root_buffer(&mut self, base: &Operand, line: &Line) -> Result<Option<(Binding, Pointer)>, Refused> {
        let p = self.pointer(base, line)?;
        if p.param.root != Root::Address {
            return Ok(None);
        }
        let ask = Asked { shape: Some(Shape::Bytes), ..Asked::BYTES };
        let on = self.found(Bound::Root { slot: p.param.slot }, p.param, 0, None, ask)?;
        Ok(Some((on, p)))
    }
}
