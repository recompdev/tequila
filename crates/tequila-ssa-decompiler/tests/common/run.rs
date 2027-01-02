// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! Runs a clean program on the processor, the lanes of a group in step: the
//! judge of what `write` makes of it. Small and plain, not fast.

#[path = "texels.rs"]
mod texels;

use std::sync::mpsc::{Receiver, Sender, channel};

use crate::compute::compute;
use tequila_ssa_decompiler::clean::*;
#[allow(unused_imports, reason = "for the test that runs the DXIL too")]
pub use texels::{Texture, size_at};

/// What a program reads and writes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Memory {
    /// The words of each resource, by its number in the program.
    pub buffers: Vec<Vec<u32>>,
    /// The textures, each with the number of its resource; `buffers` has no
    /// words for one.
    pub textures: Vec<(usize, Texture)>,
    /// The typed buffers of whole numbers, also those the program takes for
    /// buffers of elements.
    pub whole: Vec<usize>,
    /// The typed buffers of halves, two in a word: their views are of whole
    /// numbers of 16 bits, as the title's.
    pub halves: Vec<usize>,
    /// The words of each root slot of constants.
    pub root: Vec<Vec<u32>>,
    /// The program keeps its accesses inside group memory: one outside is a
    /// fault of it.
    pub group_is_held: bool,
}

/// What a pixel, vertex or mesh program is given, and what it leaves.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shaded {
    /// By parameter of the interface, then by lane.
    pub inputs: Vec<Vec<[u32; 4]>>,
    /// Of a pixel, the same at the three vertices of its triangle.
    pub corners: Vec<Vec<[[u32; 4]; 3]>>,
    /// Pixels that are no helpers.
    pub live: Vec<bool>,
    /// By parameter, then by lane; of a mesh, then by vertex and by triangle.
    pub outputs: Vec<Vec<[u32; 4]>>,
    pub primitives: Vec<Vec<[u32; 4]>>,
    pub triangles: Vec<[u32; 3]>,
    pub counts: [u32; 2],
}

/// The waves of a group one behind the other, each to its next meeting: who runs
/// has the memory and the words of the group.
struct Ring {
    next: Sender<(Memory, Vec<u32>)>,
    take: Receiver<(Memory, Vec<u32>)>,
    /// The lanes of this wave.
    all: Vec<bool>,
    met: u32,
}

const MISSED: &str = "a lane misses a meeting of its group";

struct Run<'a> {
    p: &'a Clean,
    ring: Option<Ring>,
    memory: &'a mut Memory,
    group_id: [u32; 3],
    threads: [u32; 3],
    group: Vec<u32>,
    /// By value, then by lane.
    values: Vec<Vec<[u32; 4]>>,
    joins: Vec<Vec<[u32; 4]>>,
    /// The lanes that ran each value's line together, the last time; empty for
    /// one without a line.
    ran: Vec<Vec<bool>>,
    /// Lanes that left for a loop, by its name: out of it, to its next turn.
    out: Vec<(Loop, Vec<bool>)>,
    again: Vec<(Loop, Vec<bool>)>,
    /// Turns begun, by all loops together.
    turns: u32,
    shaded: Shaded,
}

/// More turns than any test needs: a program that takes them does not end.
const TURNS: u32 = 1 << 21;

/// Runs `groups` one after another; the turns its loops took. An error for a
/// program that does not end.
pub fn run(p: &Clean, groups: [u32; 3], memory: &mut Memory) -> Result<u32, &'static str> {
    let Stage::Compute { threads } = p.stage else { panic!("a dispatch of another stage") };
    let lanes = threads.iter().product::<u32>() as usize;
    let mut turns = 0;
    for n in 0..groups.iter().product() {
        let group_id = [n % groups[0], n / groups[0] % groups[1], n / groups[0] / groups[1]];
        let mut r = Run { group_id, turns, ..Run::new(p, memory, threads, lanes) };
        r.body(p.main, vec![true; lanes])?;
        turns = r.turns;
    }
    Ok(turns)
}

/// Runs one group, `wave` lanes as far as they come before the next ones begin:
/// to their end, or to a meeting of the group, behind which the first go on when
/// all are there. That is what an adapter may do with a program. One that gives
/// something else then has lanes that hang on the order. An error where a wave
/// misses a meeting, or a lane of one.
#[allow(dead_code, reason = "not every user of this file has such programs")]
pub fn run_by_waves(p: &Clean, wave: usize, memory: &mut Memory) -> Result<(), &'static str> {
    let Stage::Compute { threads } = p.stage else { panic!("a dispatch of another stage") };
    let lanes = threads.iter().product::<u32>() as usize;
    let count = lanes.div_ceil(wave);
    let (mut next, takes): (Vec<_>, Vec<_>) = (0..count).map(|_| channel()).unzip();
    let group = vec![0; p.group_bytes.div_ceil(4) as usize];
    next[0].send((std::mem::take(memory), group)).unwrap();
    next.rotate_left(1);
    let ends = std::thread::scope(|scope| {
        let each = next.into_iter().zip(takes).enumerate().map(|(n, (next, take))| {
            scope.spawn(move || {
                let mut mine = Memory::default();
                let mut r = Run::new(p, &mut mine, threads, lanes);
                let all: Vec<bool> = (0..lanes).map(|lane| lane / wave == n).collect();
                r.ring = Some(Ring { next, take, all: all.clone(), met: 0 });
                r.take()?;
                r.body(p.main, all)?;
                r.pass()?;
                // The first wave gets what the last one leaves.
                if n == 0 {
                    r.take()?;
                }
                let met = r.ring.map(|ring| ring.met);
                Ok((met, mine))
            })
        });
        each.collect::<Vec<_>>().into_iter().map(|wave| wave.join().unwrap_or(Err("a wave fails"))).collect::<Vec<_>>()
    });
    let mut ends = ends.into_iter().collect::<Result<Vec<_>, _>>()?;
    if ends.iter().any(|end| end.0 != ends[0].0) {
        return Err(MISSED);
    }
    *memory = std::mem::take(&mut ends[0].1);
    Ok(())
}

/// Runs a vertex or pixel program for the lanes `given` has inputs of, or the
/// first group of a mesh program. Lanes `4k..4k + 3` of pixels are a quad: the
/// upper row, then the lower one.
pub fn shade(p: &Clean, lanes: usize, mut given: Shaded, memory: &mut Memory) -> Result<Shaded, &'static str> {
    let (threads, each, primitives) = match p.stage {
        Stage::Mesh { threads, vertices, primitives } => (threads, vertices as usize, primitives as usize),
        _ => ([lanes as u32, 1, 1], lanes, 0),
    };
    given.outputs = vec![vec![[0; 4]; each]; p.interface.outputs.len()];
    given.primitives = vec![vec![[0; 4]; primitives]; p.interface.primitives.len()];
    given.triangles = vec![[0; 3]; primitives];
    let mut r = Run { shaded: given, ..Run::new(p, memory, threads, lanes) };
    r.body(p.main, vec![true; lanes])?;
    Ok(r.shaded)
}

fn and(a: &[bool], b: impl Fn(usize) -> bool) -> Vec<bool> {
    a.iter().enumerate().map(|(n, &on)| on && b(n)).collect()
}

fn or(a: &[bool], b: &[bool]) -> Vec<bool> {
    a.iter().zip(b).map(|(a, b)| a | b).collect()
}

impl<'a> Run<'a> {
    fn new(p: &'a Clean, memory: &'a mut Memory, threads: [u32; 3], lanes: usize) -> Self {
        Run {
            p,
            ring: None,
            memory,
            group_id: [0; 3],
            threads,
            group: vec![0; p.group_bytes.div_ceil(4) as usize],
            values: vec![vec![[0; 4]; lanes]; p.values.len()],
            joins: vec![vec![[0; 4]; lanes]; p.joins.len()],
            ran: vec![vec![]; p.values.len()],
            out: vec![],
            again: vec![],
            turns: 0,
            shaded: Shaded::default(),
        }
    }

    /// Waits until it is this wave's turn.
    fn take(&mut self) -> Result<(), &'static str> {
        let Some(ring) = &self.ring else { return Ok(()) };
        (*self.memory, self.group) = ring.take.recv().map_err(|_| MISSED)?;
        Ok(())
    }

    fn pass(&mut self) -> Result<(), &'static str> {
        let Some(ring) = &self.ring else { return Ok(()) };
        ring.next.send((std::mem::take(self.memory), std::mem::take(&mut self.group))).map_err(|_| MISSED)
    }

    /// The group meets: the lanes `on` come by.
    fn meet(&mut self, on: &[bool]) -> Result<(), &'static str> {
        let Some(ring) = &mut self.ring else { return Ok(()) };
        ring.met += 1;
        if on != ring.all {
            return Err(MISSED);
        }
        self.pass()?;
        self.take()
    }

    /// Whether a lane is a pixel that is written, or no pixel.
    fn live(&self, lane: usize) -> bool {
        self.shaded.live.get(lane).copied().unwrap_or(true)
    }

    /// Runs a body for the lanes `on`; the lanes that come to its end.
    fn body(&mut self, b: Body, mut on: Vec<bool>) -> Result<Vec<bool>, &'static str> {
        let p = self.p;
        for &line in p.body(b) {
            if !on.contains(&true) {
                break;
            }
            match line {
                Stmt::Do(v) if self.p.def(v).op == (Op::GroupBarrier { meets: true }) => self.meet(&on)?,
                Stmt::Let(v) | Stmt::Do(v) => self.define(v, &on),
                Stmt::Set(j, v) => {
                    for n in (0..on.len()).filter(|&n| on[n]) {
                        self.joins[j.0 as usize][n] = self.value(v, n);
                    }
                }
                Stmt::If { when, then, other } => {
                    let yes = and(&on, |n| self.value(when, n)[0] != 0);
                    let no = and(&on, |n| !yes[n]);
                    let (yes, no) = (self.body(then, yes)?, self.body(other, no)?);
                    on = or(&yes, &no);
                }
                Stmt::Loop { name, body } => on = self.turns(name, body, on)?,
                Stmt::Break(l) | Stmt::Continue(l) => {
                    let list = if matches!(line, Stmt::Break(_)) { &mut self.out } else { &mut self.again };
                    let to = &mut list.iter_mut().rfind(|x| x.0 == l).unwrap().1;
                    *to = or(to, &on);
                    on.fill(false);
                }
                Stmt::Return => on.fill(false),
                Stmt::Kill => {
                    for lane in (0..on.len()).filter(|&n| on[n]) {
                        self.shaded.live[lane] = false;
                    }
                }
            }
        }
        Ok(on)
    }

    fn turns(&mut self, name: Loop, body: Body, mut on: Vec<bool>) -> Result<Vec<bool>, &'static str> {
        let none = vec![false; on.len()];
        self.out.push((name, none.clone()));
        while on.contains(&true) {
            self.turns += 1;
            if self.turns > TURNS {
                return Err("the program does not end");
            }
            self.again.push((name, none.clone()));
            let end = self.body(body, on)?;
            on = or(&end, &self.again.pop().unwrap().1);
        }
        Ok(self.out.pop().unwrap().1)
    }

    fn value(&self, v: Value, lane: usize) -> [u32; 4] {
        let n = lane as u32;
        let [x, y, _] = self.threads;
        let own = [n % x, n / x % y, n / x / y];
        let one = match self.p.def(v).op {
            Op::Constant(bits) => bits,
            Op::Undefined => 0xDEAD_BEEF,
            Op::Input(input) => match input {
                Input::GroupId(c) => self.group_id[usize::from(c)],
                Input::ThreadInGroup(c) => own[usize::from(c)],
                Input::DispatchThread(c) => {
                    let c = usize::from(c);
                    self.group_id[c] * self.threads[c] + own[c]
                }
                Input::GroupIndex => n,
                Input::RootConstant { slot, word } => self.memory.root[usize::from(slot)][usize::from(word)],
                Input::AtVertex { number, vertex, part } => {
                    self.shaded.corners[usize::from(number)][lane][usize::from(vertex)][usize::from(part)]
                }
                other => {
                    let (number, part) = self.p.interface.input(other).unwrap();
                    self.shaded.inputs[usize::from(number)][lane][usize::from(part)]
                }
            },
            _ => return self.values[v.0 as usize][lane],
        };
        [one, 0, 0, 0]
    }

    fn define(&mut self, v: Value, on: &[bool]) {
        self.ran[v.0 as usize] = on.to_vec();
        for lane in (0..on.len()).filter(|&n| on[n]) {
            let d = self.p.def(v);
            let made = match d.op {
                Op::Join(j) => self.joins[j.0 as usize][lane],
                Op::Access(a) if self.has_texels(self.p.access(a)) => {
                    let p = self.p;
                    self.texel_access(d, p.access(a), lane)
                }
                Op::Access(a) => {
                    let p = self.p;
                    self.access(p.access(a), d.ty, lane)
                }
                // The lanes run in step: there is nobody to wait for.
                Op::GroupBarrier { .. } | Op::DeviceBarrier => [0; 4],
                Op::IsHelper => [u32::from(!self.live(lane)), 0, 0, 0],
                op if op.info().effect => {
                    self.leave(d, lane);
                    [0; 4]
                }
                Op::Vector => std::array::from_fn(|n| match d.args[n] {
                    Value::NONE => 0,
                    a => self.value(a, lane)[0],
                }),
                Op::Part(n) => [self.value(d.args[0], lane)[usize::from(n)], 0, 0, 0],
                op if op.lanes().is_some() => self.between(d, on, lane),
                op => {
                    let count = d.args.iter().take_while(|&&a| a != Value::NONE).count();
                    let of = d.args[..count].first().map_or(d.ty.scalar, |&a| self.p.ty(a).scalar);
                    let args = d.args.map(|a| if a == Value::NONE { ([0; 4], 1) } else { (self.value(a, lane), self.p.ty(a).width) });
                    let mut made = [0; 4];
                    for (n, made) in made.iter_mut().enumerate().take(d.ty.width.into()) {
                        let args = args.map(|(a, width)| a[if width == 1 { 0 } else { n }]);
                        *made = compute(op, of, d.ty.scalar, &args[..count]).unwrap_or_else(|| panic!("{op:?} on {of:?} is not computed"));
                    }
                    made
                }
            };
            self.values[v.0 as usize][lane] = made;
        }
    }

    /// A line of the interface: something the program leaves.
    fn leave(&mut self, d: &Def, lane: usize) {
        if !self.live(lane) {
            return;
        }
        let args = d.args.map(|a| if a == Value::NONE { [0; 4] } else { self.value(a, lane) });
        let spread = |k: usize| if self.p.ty(d.args[k]).width == 1 { [args[k][0]; 4] } else { args[k] };
        let s = &mut self.shaded;
        let inside = |n: u32, most: u32| {
            assert!(n < most, "number {n} of a mesh that has {most}");
            n as usize
        };
        match d.op {
            Op::Output(n) => s.outputs[usize::from(n)][lane] = spread(0),
            Op::MeshCounts => s.counts = [args[0][0], args[1][0]],
            Op::VertexOutput(n) => s.outputs[usize::from(n)][inside(args[0][0], s.counts[0])] = spread(1),
            Op::PrimitiveOutput(n) => s.primitives[usize::from(n)][inside(args[0][0], s.counts[1])] = spread(1),
            Op::Triangle => s.triangles[inside(args[0][0], s.counts[1])] = [args[1][0], args[2][0], args[3][0]],
            op => panic!("the operation {op:?}"),
        }
    }

    /// What `lane` of the group gets from the others in its wave.
    fn between(&self, d: &Def, on: &[bool], lane: usize) -> [u32; 4] {
        let wave = usize::from(self.p.wave);
        let (first, me) = (lane / wave * wave, (lane % wave) as u32);
        let counted = |lane: usize| self.p.helpers_count || self.live(lane);
        let runs = |k: u32| (k as usize) < wave && on.get(first + k as usize) == Some(&true) && counted(first + k as usize);
        let slope = |from: u32, to: u32| {
            // Registers, whether or not the lane is here; none that no line made.
            let [from, to] = [from, to].map(|k| self.held(d.args[0], lane & !3 | k as usize));
            let Some((from, to)) = from.zip(to) else { return [0; 4] };
            std::array::from_fn(|n| (f32::from_bits(to[n]) - f32::from_bits(from[n])).to_bits())
        };
        let holds = |k: u32| runs(k) && self.value(d.args[0], first + k as usize)[0] != 0;
        let read = |k: u32| if runs(k) { self.value(d.args[0], first + k as usize) } else { [0; 4] };
        let lanes = 0..wave as u32;
        let one = match d.op {
            Op::LaneIndex => me,
            Op::CountBelow => (0..me).filter(|&k| holds(k)).count() as u32,
            Op::CountLanes => lanes.filter(|&k| holds(k)).count() as u32,
            Op::Ballot(word) => {
                let first = 32 * u32::from(word);
                (0..32).filter(|&k| holds(first + k)).fold(0, |all, k| all | 1 << k)
            }
            Op::Reduce(how) | Op::ScanBelow(how) => {
                let end = if matches!(d.op, Op::Reduce(_)) { wave as u32 } else { me };
                let mut all = [0; 4];
                for (n, all) in all.iter_mut().enumerate().take(d.ty.width.into()) {
                    let each = (0..end).filter(|&k| runs(k)).map(|k| read(k)[n]);
                    *all = fold(how, d.ty.scalar, each);
                }
                return all;
            }
            Op::AnyLane => u32::from(lanes.into_iter().any(holds)),
            Op::IsFirstLane => u32::from(!(0..me).any(runs)),
            Op::LaneRuns => u32::from(runs(self.value(d.args[0], lane)[0])),
            Op::FirstLane => return lanes.into_iter().find(|&k| runs(k)).map_or([0; 4], read),
            Op::CoarseDx => return slope(0, 1),
            Op::CoarseDy => return slope(0, 2),
            Op::FineDx => return slope(me & 2, me & 2 | 1),
            Op::FineDy => return slope(me & 1, me & 1 | 2),
            Op::LaneAt => return read(self.value(d.args[1], lane)[0]),
            Op::LaneSwizzle { and, or, xor } => {
                return read(me & !31 | (me & u32::from(and) | u32::from(or)) ^ u32::from(xor));
            }
            // A helper lane is a pixel of the quad like the others.
            Op::QuadSwizzle(pairs) => {
                let from = lane & !3 | usize::from(pairs) >> (2 * (me & 3)) & 3;
                if on.get(from) == Some(&true) {
                    return self.value(d.args[0], from);
                }
                // Of a pixel that is elsewhere its register, as on the console.
                let none = || if matches!(self.p.stage, Stage::Pixel { .. }) { [0; 4] } else { self.value(d.args[0], lane) };
                return self.held(d.args[0], from).unwrap_or_else(none);
            }
            op => panic!("the operation {op:?}"),
        };
        [one, 0, 0, 0]
    }

    /// The byte an access starts at, `None` past any buffer. The console adds
    /// without a wrap, but for group memory.
    fn byte(&self, a: &Access, lane: usize) -> Option<u32> {
        if let (None, Address::Bytes(o)) = (a.on, a.at) {
            return Some(o.value.map_or(0, |v| self.value(v, lane)[0]).wrapping_add(o.fixed));
        }
        let of = |o: Offset| u64::from(o.value.map_or(0, |v| self.value(v, lane)[0])) + u64::from(o.fixed);
        let at = match a.at {
            Address::Bytes(o) => of(o),
            Address::Element { index, byte } => {
                let Some(Binding { resource, .. }) = a.on else { panic!("elements of group memory") };
                let Shape::Structured { stride } = self.p.resources[resource.0 as usize].shape else {
                    panic!("elements of no structured buffer")
                };
                u64::from(self.value(index, lane)[0]) * u64::from(stride) + of(byte)
            }
            _ => panic!("the address {:?}", a.at),
        };
        u32::try_from(at).ok()
    }

    fn access(&mut self, a: &Access, ty: Ty, lane: usize) -> [u32; 4] {
        let number = a.on.map(|on| self.named(on, lane));
        if let What::Size { .. } = a.what {
            return [4 * self.memory.buffers[number.unwrap()].len() as u32, 0, 0, 0];
        }
        let ty = if let What::Store { data, .. } = a.what { self.p.ty(data) } else { ty };
        let (unit, width) = (ty.scalar.bits() / 8, usize::from(ty.width));
        // The low bits of the whole sum are dropped.
        let at = self.byte(a, lane).map(|at| at & !(unit - 1));
        if number.is_none() && self.memory.group_is_held {
            let end = at.map(|at| u64::from(at) + u64::from(unit) * width as u64);
            assert!(end.is_some_and(|end| end <= 4 * self.group.len() as u64), "{at:?} is outside group memory");
        }
        let mut made = [0; 4];
        // The word of component `k`, and its first bit there. Each word of
        // group memory has an address of its own, which wraps.
        let word = |k: usize| {
            let (at, more) = (at?, unit * k as u32);
            let at = if number.is_some() { u64::from(at) + u64::from(more) } else { at.wrapping_add(more).into() };
            Some((at as usize / 4, if unit == 2 { 8 * (at as u32 & 2) } else { 0 }))
        };
        let mask = if unit == 2 { 0xFFFF } else { u32::MAX };
        match a.what {
            What::Load { .. } => {
                let buffer = number.map_or(&self.group, |n| &self.memory.buffers[n]);
                for (k, made) in made.iter_mut().enumerate().take(width) {
                    *made = word(k).and_then(|(w, bit)| Some(buffer.get(w)? >> bit & mask)).unwrap_or(0);
                }
            }
            What::Store { .. } | What::Atomic { .. } if !self.live(lane) => {}
            What::Store { data, .. } => {
                let data = self.value(data, lane);
                let buffer = match number {
                    Some(n) => &mut self.memory.buffers[n],
                    None => &mut self.group,
                };
                for (k, data) in data.into_iter().enumerate().take(width) {
                    if let Some((word, bit)) = word(k).and_then(|(w, bit)| Some((buffer.get_mut(w)?, bit))) {
                        *word = *word & !(mask << bit) | (data & mask) << bit;
                    }
                }
            }
            What::Atomic { op, data, against } => {
                let data = self.value(data, lane)[0];
                let against = against.map(|v| self.value(v, lane)[0]);
                let buffer = match number {
                    Some(n) => &mut self.memory.buffers[n],
                    None => &mut self.group,
                };
                if let Some(word) = word(0).and_then(|(w, _)| buffer.get_mut(w)) {
                    made[0] = *word;
                    *word = atomic(op, *word, data, against);
                }
            }
            what => panic!("the access {what:?}"),
        }
        made
    }
}

fn atomic(op: Atomic, old: u32, data: u32, against: Option<u32>) -> u32 {
    let signed = |f: fn(i32, i32) -> i32| f(old as i32, data as i32) as u32;
    match op {
        Atomic::Add => old.wrapping_add(data),
        Atomic::Sub => old.wrapping_sub(data),
        Atomic::And => old & data,
        Atomic::Or => old | data,
        Atomic::Xor => old ^ data,
        Atomic::SignedMin => signed(i32::min),
        Atomic::SignedMax => signed(i32::max),
        Atomic::UnsignedMin => old.min(data),
        Atomic::UnsignedMax => old.max(data),
        Atomic::Swap => data,
        Atomic::CompareSwap => if against == Some(old) { data } else { old },
    }
}

/// The numbers of some lanes together; of none, the 0 of a sum.
fn fold(how: Scan, of: Scalar, each: impl Iterator<Item = u32>) -> u32 {
    let op = match how {
        Scan::FloatAdd => Op::FloatAdd,
        Scan::FloatMin => Op::FloatMin,
        Scan::FloatMax => Op::FloatMax,
        Scan::IntAdd => Op::IntAdd,
        Scan::UnsignedMin => Op::UnsignedMin,
        Scan::UnsignedMax => Op::UnsignedMax,
        Scan::SignedMin => Op::SignedMin,
        Scan::SignedMax => Op::SignedMax,
        Scan::And => Op::And,
        Scan::Or => Op::Or,
        Scan::Xor => Op::Xor,
    };
    each.reduce(|a, b| compute(op, of, of, &[a, b]).unwrap()).unwrap_or(0)
}
