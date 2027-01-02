//! Pass 6: instructions to the clean program. Registers hold words without a
//! type, so every word is a `U32` here and is read as something else through
//! `Op::Bits`; a pass on the clean program finds the types. What several ways
//! bring is a `Join`.

use crate::hash::{Map as HashMap, Set as HashSet};

use super::Refused;
use super::blocks::{Block, Inst};
use super::conditions::Cond;
use super::container::{Native, Root};
use super::flow::{Flow, Item};
use super::gfx10::{Fields, NULL, Operand, Valu};
use super::lanes::{Counts, Lanes, Over, Uses, Way};
use super::registers::Reg;
use super::stages::Record;
use super::values::{Line, NEVER, Num, Origin};
use crate::clean::{
    Access, AccessId, Address, Body, Clean, Compare, Def, FloatMode, Input, Interface, Join, Level, Op, RootKind, RootSlot, Scalar, Scan,
    Stage, Stmt, Ty, Value, What,
};

#[path = "lift_arrays.rs"]
mod arrays;
#[path = "lift_asked.rs"]
mod asked;
#[path = "lift_causes.rs"]
pub(super) mod causes;
#[path = "lift_cubes.rs"]
mod cubes;
#[path = "lift_elements.rs"]
mod elements;
#[path = "lift_fields.rs"]
mod fields;
#[path = "lift_float.rs"]
mod float;
#[path = "lift_image.rs"]
mod image;
#[path = "lift_int.rs"]
mod int;
#[path = "lift_left.rs"]
mod left;
#[path = "lift_long.rs"]
mod long;
#[path = "lift_memory.rs"]
mod memory;
#[path = "lift_mesh.rs"]
mod mesh;
#[path = "lift_packed.rs"]
mod packed;
#[path = "lift_rays.rs"]
mod rays;
#[path = "lift_resources.rs"]
mod resources;
#[path = "lift_ring.rs"]
mod ring;
#[path = "lift_size.rs"]
mod size;
#[path = "lift_vertex.rs"]
mod vertex;
#[path = "lift_stage.rs"]
mod stage;
#[path = "lift_tables.rs"]
mod tables;

/// A clean program whose control is still a graph.
#[derive(Clone)]
pub struct Draft {
    pub p: Clean,
    pub nodes: Vec<DraftNode>,
    pub graph: super::values::Graph,
    /// Joins that hold nothing, and why.
    pub broken: Vec<(Join, Refused)>,
    /// Halves that lines leave alone in registers that hold no number.
    pub nobodys: HashMap<Value, Refused>,
    /// Of a program with ray walks: the ways that bring no number to a join.
    pub left: Vec<(left::Gone, Refused)>,
    /// The nodes from here on are those of the ray queries.
    pub first_of_walks: usize,
    /// The parts of ray walks, until they are read.
    pub rays: super::rays::Parts,
}

#[derive(Debug, Clone, Default)]
pub struct DraftNode {
    pub lines: Vec<Stmt>,
    pub exit: DraftExit,
    /// What to store on the way to the node named.
    pub sets: Vec<(usize, Join, Value)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DraftExit {
    All(usize),
    Split { when: Value, yes: usize, no: usize },
    #[default]
    End,
}

impl DraftExit {
    pub fn targets(self) -> Vec<usize> {
        match self {
            DraftExit::All(t) => vec![t],
            DraftExit::Split { yes, no, .. } => vec![yes, no],
            DraftExit::End => vec![],
        }
    }
}

struct Lift<'a, 'b> {
    native: &'a Native,
    blocks: &'a [Block],
    flow: &'a Flow,
    lanes: &'a mut Lanes<'b>,
    d: Draft,
    of: Vec<Option<Value>>,
    /// The lines of the node being made.
    now: Vec<Stmt>,
    constants: HashMap<(u32, Scalar), Value>,
    /// The words of this node already read as something else.
    read: HashMap<(Value, Scalar), Value>,
    /// What two ways worked out alike, made once more in this node.
    alike: HashMap<(Value, Value), Value>,
    /// The instruction being read, for refusals and places.
    at: usize,
    /// Per number of the first half of a lane count: what is counted, from
    /// which start, and the mask it is of.
    counts: HashMap<Num, (Value, Value, Over, Vec<Option<Cond>>)>,
    live: Vec<bool>,
    /// Numbers no value stands for, and why: an address or a descriptor is
    /// none. It matters only where a line reads one as a number.
    missing: HashMap<Num, Refused>,
    /// The high word of a number of 64 bits with a fraction, and the same number
    /// in 32 bits. The low word is zero.
    doubles: HashMap<Value, Value>,
    /// Numbers that are the first half of an interpolation, and of what.
    halfway: HashMap<Num, Operand>,
    /// The program walks a ray tracing structure: what is not understood may
    /// be part of a walk.
    traces: bool,
    /// The node being made.
    node: usize,
    /// Lane masks the line reads as numbers.
    held: Vec<super::lanes::Word>,
    /// The answer of the scalar line being read goes to a select.
    selects: bool,
    distances: vertex::Distances,
    /// Values that are pieces of a resource's size.
    pieces: HashMap<Value, size::Piece>,
    /// The arrays the program holds behind its code.
    tables: tables::Tables,
    mesh: mesh::Starts,
    /// The reasons found so far, where the reading goes on behind them.
    causes: Option<causes::Causes>,
    ring: ring::Ring,
}

/// The draft; and where `go_on` is said, all reasons why it is none: it stands
/// for the program only if there are none.
pub(super) fn lift(
    native: &Native,
    blocks: &[Block],
    flow: Flow,
    lanes: &mut Lanes,
    go_on: bool,
) -> Result<(Draft, Vec<Refused>), Refused> {
    let root = |r| match r {
        Root::Constants => RootKind::Constants { words: 0 },
        Root::Address => RootKind::Address,
        Root::StaticSampler => RootKind::StaticSampler,
        Root::ResourceHeap => RootKind::ResourceHeap,
        Root::SamplerHeap => RootKind::SamplerHeap,
        Root::Table => RootKind::Table,
    };
    let mut p = Clean {
        stage: Stage::Compute { threads: native.threads },
        interface: Interface::default(),
        wave: if native.wave64 { 64 } else { 32 },
        // Another mode is refused with the record: see [`stages::unread`].
        float: FloatMode { keep_denormals_32: Some(false), keep_denormals_16: Some(true) },
        helpers: false,
        helpers_count: false,
        root: native
            .params
            .iter()
            .map(|r| RootSlot {
                slot: r.slot,
                kind: match root(r.root) {
                    RootKind::Constants { .. } => RootKind::Constants { words: r.words },
                    k => k,
                },
                user_data: r.user_data,
                words: r.words,
                register: r.register,
            })
            .collect(),
        resources: vec![],
        group_bytes: native.group_bytes(),
        joins: vec![],
        values: vec![],
        accesses: vec![],
        bodies: vec![vec![]],
        main: Body(0),
        routed: 0,
        turned: Default::default(),
    };
    if native.stage != Record::Compute {
        p.of_stage(native, blocks);
    }
    let numbers = flow.graph.origin.len();
    let graph = flow.graph.without_lines();
    let mut l = Lift {
        native,
        blocks,
        flow: &flow,
        lanes,
        d: Draft {
            p,
            nodes: vec![DraftNode::default(); flow.nodes.len()],
            graph,
            broken: vec![],
            nobodys: HashMap::default(),
            left: vec![],
            first_of_walks: flow.nodes.len(),
            rays: Default::default(),
        },
        of: vec![None; numbers],
        now: vec![],
        constants: HashMap::default(),
        read: HashMap::default(),
        alike: HashMap::default(),
        at: 0,
        counts: HashMap::default(),
        live: vec![false; numbers],
        missing: HashMap::default(),
        doubles: HashMap::default(),
        halfway: HashMap::default(),
        traces: Lift::traces(blocks),
        node: 0,
        held: vec![],
        selects: false,
        pieces: HashMap::default(),
        tables: tables::Tables::default(),
        distances: Default::default(),
        mesh: Default::default(),
        causes: go_on.then(Default::default),
        ring: Default::default(),
    };
    l.mark_live();
    l.nodes()?;
    let causes = l.all_causes();
    if !causes.is_empty() {
        return Ok((l.d, causes));
    }
    l.one_channel();
    l.tables_apart()?;
    l.distances_agree()?;
    Ok((l.d, causes))
}

impl Lift<'_, '_> {
    /// A texture with atomics has one channel, whatever a store into it says.
    fn one_channel(&mut self) {
        let p = &mut self.d.p;
        for k in 0..p.accesses.len() {
            let Access { on: Some(on), what: What::Atomic { .. }, .. } = p.accesses[k] else { continue };
            p.resources[on.resource.0 as usize].channels = 1;
            for a in p.accesses.iter_mut().filter(|a| a.on.is_some_and(|b| b.resource == on.resource)) {
                if let (Address::Texel(_), What::Store { mask, data }) = (a.at, &mut a.what)
                    && let d = &p.values[data.0 as usize]
                    && d.op == Op::Vector
                {
                    (*mask, *data) = (1, d.args[0]);
                }
            }
        }
    }

    fn mark_live(&mut self) {
        let g = &self.flow.graph;
        let mut open: Vec<Num> = Vec::new();
        for &n in &g.order {
            for (item, line) in self.flow.nodes[n].items.iter().zip(&g.lines[n]) {
                if let Item::Line { block, line: i, .. } = item
                    && self.blocks[*block].insts[*i].has_effect()
                {
                    open.extend(line.reads.iter().map(|r| r.1));
                }
            }
            open.extend(g.lines[n].last().iter().flat_map(|l| &l.reads).map(|r| r.1));
        }
        while let Some(n) = open.pop() {
            if n == NEVER || std::mem::replace(&mut self.live[n.0 as usize], true) {
                continue;
            }
            match g.origin[n.0 as usize] {
                Origin::Entry(_) => {}
                Origin::Line { block, line } => open.extend(g.lines[block][line].reads.iter().map(|r| r.1)),
                Origin::Phi { block, phi } => open.extend(&g.phis[block][phi].args),
            }
        }
    }

    fn is_live(&self, n: Num) -> bool {
        n != NEVER && self.live[n.0 as usize]
    }

    fn nodes(&mut self) -> Result<(), Refused> {
        let flow = self.flow;
        let g = &flow.graph;
        let mut joined = Vec::new();
        for &n in &g.order {
            self.ring.node = n;
            self.node = n;
            for (k, phi) in g.phis[n].iter().enumerate() {
                if !self.is_live(phi.num) {
                    continue;
                }
                let mut args: Vec<Num> = phi.args.iter().copied().filter(|&a| a != NEVER && a != phi.num).collect();
                args.sort_unstable();
                args.dedup();
                if let [a] = args[..]
                    && g.dominates(g.home(a), n)
                    && let Some(v) = self.of[a.0 as usize]
                {
                    self.of[phi.num.0 as usize] = Some(v);
                    continue;
                }
                if let Some(bits) = self.one_word(phi.num) {
                    self.of[phi.num.0 as usize] = Some(self.word(bits));
                    continue;
                }
                if let Some(j) = self.joined_place(phi) {
                    joined.push((n, k, j));
                    continue;
                }
                let ty = if phi.reg.is_flag() { Ty::BOOL } else { Ty::U32 };
                self.d.p.joins.push(ty);
                let j = Join(self.d.p.joins.len() as u32 - 1);
                let v = self.push(Op::Join(j), ty, &[], None);
                self.of[phi.num.0 as usize] = Some(v);
                joined.push((n, k, j));
            }
            for (item, line) in flow.nodes[n].items.iter().zip(&g.lines[n]) {
                if let Err(why) = self.item(item, line) {
                    self.pass_over(why, line)?;
                }
            }
            let asked = &g.lines[n][flow.nodes[n].items.len()];
            self.d.nodes[n].exit = match flow.nodes[n].exit {
                Way::All(t) => DraftExit::All(t),
                Way::Split { when, yes, no } => {
                    let when = match self.condition(when, asked) {
                        Ok(when) => when,
                        Err(why) if self.traces => self.nothing_asked(why),
                        Err(why) => {
                            self.pass_over(why, asked)?;
                            self.define(Op::Undefined, Ty::BOOL, &[], None)
                        }
                    };
                    DraftExit::Split { when, yes, no }
                }
                Way::End => {
                    if let Err(why) = self.ring_end() {
                        self.pass_over(why, asked)?;
                    }
                    DraftExit::End
                }
            };
            self.d.nodes[n].lines = std::mem::take(&mut self.now);
            self.read.clear();
            self.alike.clear();
        }
        let (mut gone, mut doubtful) = (Vec::new(), Vec::new());
        for (n, k, j) in joined {
            for (&p, &a) in g.before[n].iter().zip(&g.phis[n][k].args) {
                if a == NEVER || a == g.phis[n][k].num {
                    continue;
                }
                let reg = g.phis[n][k].reg;
                let v = match self.joined_offset(a, g.phis[n][k].num) {
                    Ok(None) => self.number(a, reg),
                    Ok(Some(v)) => Ok(v),
                    Err(why) => Err(why),
                };
                // Where the reading goes on, what stands in owes the reason.
                let v = match v.and_then(|v| self.owed(v).cloned().map_or(Ok(v), Err)) {
                    Ok(v) => v,
                    Err(_) if self.is_place(a) && self.kept_by_arrays(g.phis[n][k].num) => {
                        self.define(Op::Undefined, Ty::U32, &[], None)
                    }
                    // What the register was before the program had something
                    // for it: a descriptor, a mask, a place in the triangle.
                    Err(why) => {
                        gone.push(((p, n, j), why));
                        continue;
                    }
                };
                let v = self.read_as(v, Scalar::U32);
                self.d.nodes[p].lines.append(&mut self.now);
                self.read.clear();
                self.alike.clear();
                match self.d.half_of_nobody(v).cloned() {
                    Some(why) if !self.traces => doubtful.push((((p, n, j), why), v)),
                    _ => self.d.nodes[p].sets.push((n, j, v)),
                }
            }
        }
        self.d.leave_unasked(&mut gone, doubtful);
        // What is not read may still be part of a walk.
        if self.traces {
            self.d.broken.extend(gone.iter().map(|(g, why)| (g.2, why.clone())));
            self.d.left = gone;
            return Ok(());
        }
        self.d.left_over(gone);
        let found = self.d.unread(|v| self.owed(v).cloned());
        found.into_iter().try_for_each(|why| self.pass_over(why, &Line::default()))
    }

    /// The constant that every way brings to `n`: a compiler loads one again
    /// where it needs the register in between.
    fn one_word(&self, n: Num) -> Option<u32> {
        let (mut open, mut seen, mut word) = (vec![n], HashSet::from_iter([n]), None);
        while let Some(n) = open.pop() {
            let bits = match *self.flow.graph.origin.get(n.0 as usize)? {
                Origin::Entry(_) => return None,
                Origin::Phi { block, phi } => {
                    open.extend(self.flow.graph.phis[block][phi].args.iter().filter(|&&a| seen.insert(a)));
                    continue;
                }
                Origin::Line { block, line } => {
                    let Item::Line { block, line, .. } = self.flow.nodes[block].items.get(line)? else { return None };
                    let inst = &self.blocks[*block].insts[*line];
                    let plain = |v: &Valu| v.sdwa.is_none() && v.dpp.is_none() && v.neg | v.abs == 0 && v.omod == 0 && !v.clamp;
                    let src = match &inst.fields {
                        Fields::Sop { src, .. } if inst.name() == "s_mov_b32" => &src[0],
                        Fields::Valu(v) if inst.name() == "v_mov_b32" && plain(v) => &v.src[0],
                        _ => return None,
                    };
                    match *src {
                        Operand::Literal(x) => x,
                        Operand::Const(c @ 128..=192) => u32::from(c - 128),
                        Operand::Const(c @ 193..=208) => (192 - i32::from(c)) as u32,
                        _ => return None,
                    }
                }
            };
            if word.is_some_and(|w| w != bits) {
                return None;
            }
            word = Some(bits);
        }
        word
    }

    fn item(&mut self, item: &Item, line: &Line) -> Result<(), Refused> {
        match item {
            Item::Keep { cond, .. } | Item::Any { cond, .. } => {
                let to = line.writes[0].1;
                if self.is_live(to) {
                    let mut v = self.condition(*cond, line)?;
                    if matches!(item, Item::Any { .. }) {
                        v = self.push(Op::AnyLane, Ty::BOOL, &[v], None);
                    }
                    self.of[to.0 as usize] = Some(v);
                }
            }
            Item::Count { cond, how, .. } => {
                let to = line.writes[0].1;
                if self.is_live(to) {
                    let c = self.condition(*cond, line)?;
                    let v = self.count(*how, c)?;
                    self.of[to.0 as usize] = Some(v);
                }
            }
            Item::Line { block, line: i, uses } => {
                self.held.clone_from(&uses.masks);
                let inst = &self.blocks[*block].insts[*i];
                let wanted = line.writes.iter().any(|w| self.is_live(w.1));
                if wanted || inst.has_effect() {
                    self.at = inst.offset();
                    let mut after = self.blocks[*block].insts[i + 1..].iter();
                    let reader = after.find(|x| x.touched.reads.contains(&Reg::SCC));
                    self.selects = reader.is_some_and(|x| x.name().starts_with("s_cselect"));
                    let made = self.instruction(inst, line, uses);
                    if self.traces {
                        if let Err(why) = made {
                            self.unread(inst, line, &why);
                        }
                    } else if inst.has_effect() {
                        made?;
                    } else if let Err(why) = made {
                        self.missing.extend(line.writes.iter().map(|w| (w.1, why.clone())));
                    }
                }
            }
        }
        Ok(())
    }

    fn refuse<T>(&self, what: impl Into<String>) -> Result<T, Refused> {
        Err(Refused::not_yet(self.at, what))
    }

    fn instruction(&mut self, inst: &Inst, line: &Line, uses: &Uses) -> Result<(), Refused> {
        use super::gfx10::Fields;
        if self.table_line(inst, line)? || self.mesh_line(inst, line)? || self.ring_line(inst, line)? {
            return Ok(());
        }
        if self.traces && self.ray_line(inst, line)? {
            return Ok(());
        }
        match &inst.fields {
            // The console waits for its stores where the source has a barrier.
            Fields::Sop { .. } if inst.name() == "s_waitcnt_vscnt" => {
                let v = self.define(Op::DeviceBarrier, Ty::U32, &[], None);
                self.now.push(Stmt::Do(v));
                Ok(())
            }
            Fields::Sop { dst, src, imm } => self.scalar(inst.name(), dst.as_ref(), src, *imm, line, uses),
            Fields::Sopp { imm } if inst.name() == "s_barrier" => {
                let v = self.define(Op::GroupBarrier { meets: *imm != super::barriers::SEEN_ONLY }, Ty::U32, &[], None);
                self.now.push(Stmt::Do(v));
                Ok(())
            }
            Fields::Valu(v) if inst.name().starts_with("v_interp") => self.interpolate_half(inst.name(), v, line),
            Fields::Valu(v) if super::arrays::array(inst).is_some() => self.element(inst, v, line),
            Fields::Valu(v) => self.vector(inst.name(), v, line, uses),
            Fields::Copy => Ok(()),
            Fields::Wave { below, src, dst, .. } => self.over_wave(inst.name(), *below, src, dst, line, uses),
            Fields::Vintrp { dst, src, attr } => self.interpolate(inst.name(), dst, src, attr, line),
            Fields::Exp { target, src, compr, .. } => self.export(*target, src, *compr, line),
            Fields::Kill { .. } => {
                self.now.push(Stmt::Kill);
                Ok(())
            }
            Fields::Helper { .. } => {
                let v = self.push(Op::IsHelper, Ty::BOOL, &[], None);
                self.answer(line, v);
                Ok(())
            }
            _ => self.memory(inst, line),
        }
    }

    // Values.

    fn define(&mut self, op: Op, ty: Ty, args: &[Value], want: Option<Scalar>) -> Value {
        let mut all = [Value::NONE; 4];
        for (to, &a) in all.iter_mut().zip(args) {
            *to = want.map_or(a, |s| self.read_as(a, s));
        }
        // The console's compiler makes these of `precise` alone: a plain product
        // takes 0 times anything as 0, and a plain sum of products is fused. Of
        // halves there is one product only.
        let precise = op == Op::MulAdd || op == Op::FloatMul && ty.scalar == Scalar::F32;
        self.d.p.add(Def { op, ty, args: all, uniform: false, precise, place: self.at as u32 })
    }

    /// The same bits read as another kind of number.
    fn read_as(&mut self, v: Value, s: Scalar) -> Value {
        let d = *self.d.p.def(v);
        if d.ty == Ty::one(s) || d.ty.scalar == Scalar::Bool {
            return v;
        }
        if let Op::Constant(bits) = d.op {
            return self.constant(bits, s);
        }
        if d.op == Op::Bits && self.d.p.ty(d.args[0]) == Ty::one(s) {
            return d.args[0];
        }
        if let Some(&r) = self.read.get(&(v, s)) {
            return r;
        }
        let r = self.push(Op::Bits, Ty::one(s), &[v], None);
        self.read.insert((v, s), r);
        r
    }

    fn push(&mut self, op: Op, ty: Ty, args: &[Value], want: Option<Scalar>) -> Value {
        let v = self.define(op, ty, args, want);
        self.now.push(Stmt::Let(v));
        v
    }

    fn constant(&mut self, bits: u32, scalar: Scalar) -> Value {
        if let Some(&v) = self.constants.get(&(bits, scalar)) {
            return v;
        }
        let v = self.define(Op::Constant(bits), Ty::one(scalar), &[], None);
        self.d.p.values[v.0 as usize].place = u32::MAX;
        self.constants.insert((bits, scalar), v);
        v
    }

    fn word(&mut self, bits: u32) -> Value {
        self.constant(bits, Scalar::U32)
    }

    fn known(&self, v: Value) -> Option<u32> {
        self.d.p.constant(v)
    }

    /// An operation on whole words.
    fn int(&mut self, op: Op, args: &[Value]) -> Value {
        if matches!(op, Op::ShiftLeft | Op::ShiftRight) && self.known(args[1]) == Some(0) {
            return args[0];
        }
        if let Some(v) = self.size_step(op, args) {
            return v;
        }
        // `x + a + b` with two constants, as in `x - 1 + 1`.
        if op == Op::IntAdd
            && let Some(b) = self.known(args[1])
            && let d = *self.d.p.def(args[0])
            && d.op == Op::IntAdd
            && let Some(a) = self.known(d.args[1])
        {
            let sum = a.wrapping_add(b);
            if sum == 0 {
                return d.args[0];
            }
        }
        self.push(op, Ty::U32, args, Some(Scalar::U32))
    }

    /// An operation on floats of one size.
    fn float(&mut self, op: Op, s: Scalar, args: &[Value]) -> Value {
        self.push(op, Ty::one(s), args, Some(s))
    }

    fn compare(&mut self, c: Compare, s: Scalar, a: Value, b: Value) -> Value {
        self.push(Op::Compare(c), Ty::BOOL, &[a, b], Some(s))
    }

    /// `when ? yes : no` of whole words.
    fn select(&mut self, when: Value, yes: Value, no: Value) -> Value {
        self.push(Op::Select, Ty::U32, &[when, yes, no], Some(Scalar::U32))
    }

    fn negated(&mut self, c: Value) -> Value {
        if self.d.p.def(c).op == Op::BoolNot {
            return self.d.p.def(c).args[0];
        }
        self.push(Op::BoolNot, Ty::BOOL, &[c], None)
    }

    /// The number a register held when the program started, or was given since.
    fn number(&mut self, n: Num, reg: Reg) -> Result<Value, Refused> {
        if n == NEVER {
            let ty = if reg.is_flag() { Ty::BOOL } else { Ty::U32 };
            return Ok(self.define(Op::Undefined, ty, &[], None));
        }
        if let Some(v) = self.of[n.0 as usize] {
            return Ok(v);
        }
        let Origin::Entry(r) = self.flow.graph.origin[n.0 as usize] else {
            if self.traces
                && let Ok(Some(v)) = self.scene_word(n)
            {
                self.of[n.0 as usize] = Some(v);
                return Ok(v);
            }
            if let Some(v) = self.descriptor_word(n)? {
                self.of[n.0 as usize] = Some(v);
                return Ok(v);
            }
            let why = self.missing.get(&n).cloned();
            let why = why.unwrap_or_else(|| Refused::not_yet(self.at, "a descriptor or an address read as a number"));
            return self.stand_in(n, reg, why);
        };
        if let Some(v) = self.ring_start(r) {
            return Ok(v);
        }
        if r.is_vector() && matches!(self.native.stage, Record::Pixel(_) | Record::Vertex(_) | Record::Geometry) {
            let v = self.begins(r.0 - Reg::vector(0).0)?;
            // One value for one register, where it has no line of its own.
            if !matches!(self.native.stage, Record::Pixel(_)) {
                self.of[n.0 as usize] = Some(v);
            }
            return Ok(v);
        }
        if r.is_flag() {
            return self.refuse("a condition asked for before its answer");
        }
        let compute = self.native.stage == Record::Compute;
        let parts = if compute { u16::from(self.native.thread_id_parts()) } else { 0 };
        // A vector register the program starts without: the half a line keeps
        // of a word whose other half it writes, never what somebody reads.
        let empty = r.is_spilled() || r.is_vector() && r.0 - Reg::vector(0).0 >= parts;
        let op = if empty { Op::Undefined } else { Op::Input(self.input(r)?) };
        let v = self.define(op, Ty::U32, &[], None);
        self.d.p.values[v.0 as usize].place = u32::MAX;
        self.of[n.0 as usize] = Some(v);
        Ok(v)
    }

    /// What a register holds when the program starts.
    fn input(&self, r: Reg) -> Result<Input, Refused> {
        if r.is_vector() {
            let n = (r.0 - Reg::vector(0).0) as u8;
            return match n {
                0..3 if n < self.native.thread_id_parts() => Ok(Input::ThreadInGroup(n)),
                _ => self.refuse("a vector register read before it is written"),
            };
        }
        let code = r.0 as u8;
        let (group, _) = self.native.system_registers();
        if let Some(c) = group.iter().position(|&g| g == Some(code)) {
            return Ok(Input::GroupId(c as u8));
        }
        for p in &self.native.params {
            if p.root == Root::Constants && (p.user_data..p.user_data + p.words as u8).contains(&code) {
                return Ok(Input::RootConstant { slot: p.slot, word: code - p.user_data });
            }
        }
        self.refuse("a scalar register read before it is written")
    }

    /// Word `k` of an operand.
    fn operand(&mut self, op: &Operand, k: u8, line: &Line) -> Result<Value, Refused> {
        let reg = match *op {
            Operand::Scalar { code: NULL, .. } => return Ok(self.word(0)),
            Operand::Scalar { code, .. } => Reg::scalar(code + k),
            Operand::Vector { reg, .. } => Reg::vector(reg + u16::from(k)),
            Operand::Literal(x) => return Ok(self.word(if k == 0 { x } else { 0 })),
            Operand::Const(c) => return self.inline(c, k),
            Operand::Attr { .. } => return self.refuse("an attribute"),
        };
        match line.read(reg) {
            Some(n) if self.is_group_start(n) => self.refuse("the group's number times its lanes"),
            Some(n) => self.number(n, reg),
            None => self.mask_word(reg, line),
        }
    }

    fn inline(&mut self, code: u8, k: u8) -> Result<Value, Refused> {
        let bits = match code {
            128..=192 => u32::from(code - 128),
            193..=208 => (192 - i32::from(code)) as u32,
            240..=248 if k == 0 => [
                0x3F00_0000,
                0xBF00_0000,
                0x3F80_0000,
                0xBF80_0000,
                0x4000_0000,
                0xC000_0000,
                0x4080_0000,
                0xC080_0000,
                0x3E22_F983,
            ][usize::from(code - 240)],
            _ => return self.refuse(format!("the operand {code}")),
        };
        // The second word of a 64-bit integer carries its sign on.
        Ok(self.word(if k == 0 { bits } else { ((bits as i32) >> 31) as u32 }))
    }

    /// Gives the numbers a line writes at `op` their values.
    fn result(&mut self, op: &Operand, values: &[Value], line: &Line) {
        for (k, &v) in values.iter().enumerate() {
            let reg = match *op {
                Operand::Scalar { code, .. } => Reg::scalar(code + k as u8),
                Operand::Vector { reg, .. } => Reg::vector(reg + k as u16),
                _ => return,
            };
            if let Some(n) = line.write(reg) {
                self.of[n.0 as usize] = Some(v);
            }
        }
    }

    /// Gives the line's condition bit or lane mask its value.
    fn answer(&mut self, line: &Line, v: Value) {
        if let Some(w) = line.writes.iter().find(|w| w.0.is_flag()) {
            self.of[w.1.0 as usize] = Some(v);
        }
    }

    fn answers(&self, line: &Line) -> bool {
        line.writes.iter().any(|w| w.0.is_flag() && self.is_live(w.1))
    }

    /// A condition as a value, from the answers the line reads.
    fn condition(&mut self, c: Cond, line: &Line) -> Result<Value, Refused> {
        let Some((atom, no, yes)) = self.lanes.conds.split(c) else {
            return Ok(self.constant(c.0, Scalar::Bool));
        };
        // `!(a || b)` is one question, not two opposite ones.
        if self.all_opposite(c) {
            let c = self.lanes.conds.not(c);
            let v = self.condition(c, line)?;
            return Ok(self.negated(v));
        }
        let flag = Reg::flag(atom as u16);
        let own = match line.read(flag) {
            Some(n) => self.number(n, flag)?,
            None => return self.refuse("a condition nobody answers"),
        };
        Ok(match (yes, no) {
            (Cond::ALWAYS, Cond::NEVER) => own,
            (Cond::NEVER, Cond::ALWAYS) => self.negated(own),
            (_, Cond::NEVER) => {
                let y = self.condition(yes, line)?;
                self.push(Op::BoolAnd, Ty::BOOL, &[own, y], None)
            }
            (Cond::NEVER, _) => {
                let (n, o) = (self.condition(no, line)?, self.negated(own));
                self.push(Op::BoolAnd, Ty::BOOL, &[o, n], None)
            }
            (Cond::ALWAYS, _) => {
                let n = self.condition(no, line)?;
                self.push(Op::BoolOr, Ty::BOOL, &[own, n], None)
            }
            (_, Cond::ALWAYS) => {
                let (y, o) = (self.condition(yes, line)?, self.negated(own));
                self.push(Op::BoolOr, Ty::BOOL, &[o, y], None)
            }
            _ => {
                let (y, n) = (self.condition(yes, line)?, self.condition(no, line)?);
                self.push(Op::Select, Ty::BOOL, &[own, y, n], Some(Scalar::Bool))
            }
        })
    }

    /// Whether `c` is `!a && !b` or `!a || !b`, of two answers or more.
    fn all_opposite(&self, mut c: Cond) -> bool {
        let mut both = None;
        for n in 0.. {
            let Some((_, no, yes)) = self.lanes.conds.split(c) else { return n > 1 && c == Cond::ALWAYS };
            let and = match (yes, no) {
                (Cond::NEVER, Cond::ALWAYS) => return n > 0,
                (Cond::NEVER, _) => true,
                (_, Cond::ALWAYS) => false,
                _ => return false,
            };
            if both.is_some_and(|b| b != and) {
                return false;
            }
            both = Some(and);
            c = if and { no } else { yes };
        }
        false
    }

    /// What is counted of the lanes here that have `c`.
    fn count(&mut self, how: Counts, c: Value) -> Result<Value, Refused> {
        Ok(match how {
            Counts::All => self.push(Op::CountLanes, Ty::U32, &[c], None),
            Counts::Below => self.push(Op::CountBelow, Ty::U32, &[c], None),
            Counts::First if self.known(c) == Some(1) => {
                let n = self.push(Op::LaneIndex, Ty::U32, &[], None);
                self.push(Op::FirstLane, Ty::U32, &[n], None)
            }
            Counts::First => return self.refuse("the first lane of some that run"),
        })
    }

    /// The same for the mask a line takes, which may have been counted before.
    fn counted(&mut self, how: Counts, uses: &Uses, line: &Line) -> Result<Value, Refused> {
        match uses.over {
            Over::Here => {
                let c = self.taken(uses, line)?;
                self.count(how, c)
            }
            Over::Every => Ok(self.push(Op::LaneIndex, Ty::U32, &[], None)),
            Over::There(atom) => {
                let flag = Reg::flag(atom as u16);
                match line.read(flag) {
                    Some(n) => self.number(n, flag),
                    None => self.refuse("a count nobody made"),
                }
            }
            Over::Unknown => self.refuse("lanes counted that are elsewhere"),
        }
    }

    /// The condition a line takes as an operand.
    fn taken(&mut self, uses: &Uses, line: &Line) -> Result<Value, Refused> {
        match uses.conds.first() {
            Some(&Some(c)) => self.condition(c, line),
            _ => self.refuse("a mask of unknown make taken as an operand"),
        }
    }

    fn access(&mut self, mut a: Access, ty: Ty) -> Value {
        // Coordinates are floats where a sampler takes them.
        let how = match &mut a.what {
            What::Sample { how, .. } | What::Gather { how, .. } | What::Lod { how } => Some(how),
            _ => None,
        };
        if let Some(how) = how {
            let mut float = |v: &mut Value| *v = self.read_as(*v, Scalar::F32);
            how.against.iter_mut().chain(&mut how.least).for_each(&mut float);
            match &mut how.level {
                Level::Bias(v) | Level::Exact(v) => float(v),
                Level::Slopes(all) => all.iter_mut().flatten().for_each(&mut float),
                Level::Implicit | Level::Zero => {}
            }
            if let Address::Texel(at) = &mut a.at {
                at.iter_mut().flatten().for_each(&mut float);
            }
        } else {
            let mut all = vec![];
            a.each_value(|v| all.push(v));
            for v in all {
                if self.d.p.ty(v) == Ty::F32 {
                    let w = self.read_as(v, Scalar::U32);
                    a.each_value_mut(|x| if *x == v { *x = w });
                }
            }
        }

        self.d.p.accesses.push(a);
        let id = AccessId(self.d.p.accesses.len() as u32 - 1);
        self.define(Op::Access(id), ty, &[], None)
    }
}
