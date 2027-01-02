//! The console's rules on what a mesh program makes. Its compiler adds them to
//! every program, D3D12 leaves each case open: a group without vertices, or
//! with more than was declared, draws nothing; a triangle with a corner that is
//! no vertex is not drawn. A card that gets one may hang.
//!
//! What the program itself shows never to happen is not asked.

use crate::hash::Set as HashSet;

use crate::clean::{Body, Clean, Compare, Def, Input, Op, Scalar, Stage, Stmt, Ty, Value};
use crate::edit::{Edit, each_line};
use crate::range::top;
use crate::write::dxil::Options;

pub(super) fn run(p: &mut Clean, _: &Options) -> bool {
    rules(p)
}

fn rules(p: &mut Clean) -> bool {
    let Stage::Mesh { vertices, primitives, .. } = p.stage else { return false };
    let Some((at, say)) = counts(p) else { return false };
    let [v, t, ..] = p.def(say).args;
    let filled = fill(p);
    let held = hold_counts(p, say, [vertices, primitives]);
    let guarded = guard_triangles(p, v);
    let asked = ask_of_the_group(p, at, say, [v, t]);
    keep_inside(p, say) | asked | filled | held | guarded
}

/// Where the program says its counts, and the line's value.
fn counts(p: &Clean) -> Option<(usize, Value)> {
    p.body(p.main).iter().enumerate().find_map(|(n, s)| match *s {
        Stmt::Do(v) if p.def(v).op == Op::MeshCounts => Some((n, v)),
        _ => None,
    })
}

/// Never 0, by the way it is made.
fn some(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    let adds = || p.constant(d.args[1]).is_some_and(|k| k > 0 && top(p, d.args[0]).checked_add(k).is_some());
    p.constant(v).map_or_else(|| d.op == Op::IntAdd && adds(), |k| k > 0)
}

/// Counts that make no sense are 0 of both, and no thread fills anything.
fn hold_counts(p: &mut Clean, say: Value, most: [u32; 2]) -> bool {
    let [v, t, ..] = p.def(say).args;
    let too_many = |p: &Clean, n: Value, most: u32| top(p, n) > most;
    // A group without triangles draws nothing by itself.
    let (ask_v, ask_t) = (too_many(p, v, most[0]) || !some(p, v), too_many(p, t, most[1]));
    if !ask_v && !ask_t {
        return false;
    }
    each_line(p, |e, line| {
        if *line != Stmt::Do(say) {
            return false;
        }
        let mut bad = None;
        if ask_v {
            // 0 less 1 is above every count.
            let (one, last) = (e.constant(Scalar::U32, 1), e.constant(Scalar::U32, most[0] - 1));
            let below = e.make(Op::IntSub, Ty::U32, &[v, one], say);
            bad = Some(e.make(Op::Compare(Compare::UnsignedLt), Ty::BOOL, &[last, below], say));
        }
        if ask_t {
            let last = e.constant(Scalar::U32, most[1]);
            let above = e.make(Op::Compare(Compare::UnsignedLt), Ty::BOOL, &[last, t], say);
            bad = Some(bad.map_or(above, |b| e.make(Op::BoolOr, Ty::BOOL, &[b, above], say)));
        }
        let Some(bad) = bad else { return false };
        let zero = e.constant(Scalar::U32, 0);
        let new = [v, t].map(|n| e.make(Op::Select, Ty::U32, &[bad, zero, n], say));
        let args = &mut e.p.values[say.0 as usize].args;
        (args[0], args[1]) = (new[0], new[1]);
        true
    })
}

/// A lane that asks whether its vertex is below a count of its own, of which the
/// group took the first lane's, asks the count of the group.
fn ask_of_the_group(p: &mut Clean, at: usize, say: Value, old: [Value; 2]) -> bool {
    // A store is made whatever the group draws.
    if p.accesses.iter().any(|a| a.writes()) {
        return false;
    }
    let new = p.def(say).args;
    let own = |mut v: Value| {
        while let Def { op: Op::FirstLane | Op::Bits, args: [x, ..], .. } = p.def(v) {
            v = *x;
        }
        v
    };
    let mut to = Vec::new();
    for c in made_after(p, at) {
        let d = p.def(c);
        let [index, n, ..] = d.args;
        if d.op != Op::Compare(Compare::UnsignedLt) || p.def(index).op != Op::Input(Input::GroupIndex) {
            continue;
        }
        let Some(k) = old.iter().position(|&old| own(old) == own(n)) else { continue };
        if new[k] != n && !(new[k] == old[k] && p.def(n).uniform) {
            to.push((c, new[k]));
        }
    }
    for &(c, n) in &to {
        p.values[c.0 as usize].args[1] = n;
    }
    !to.is_empty()
}

/// Lines that give the group something at one place: the place, how many there
/// are, and the lines.
struct Given {
    place: Value,
    count: Value,
    lines: Vec<Stmt>,
}

/// The place a line gives something to, and how many there are.
fn gives(p: &Clean, line: &Stmt, [vertices, triangles]: [Value; 2]) -> Option<(Value, Value)> {
    let Stmt::Do(v) = *line else { return None };
    let d = p.def(v);
    match d.op {
        Op::VertexOutput(_) => Some((d.args[0], vertices)),
        Op::Triangle | Op::PrimitiveOutput(_) => Some((d.args[0], triangles)),
        _ => None,
    }
}

/// The console's program asks in front of each export whether there is room for
/// it. Where no question the program asks itself says so, that one is asked
/// here: a vertex or a triangle past the count is no error a card reports.
fn keep_inside(p: &mut Clean, say: Value) -> bool {
    let [v, t, ..] = p.def(say).args;
    let mut changed = false;
    inside(p, p.main, [v, t], &mut Vec::new(), &mut changed);
    changed
}

/// `below`: the values that are less than another one, here.
fn inside(p: &mut Clean, body: Body, counts: [Value; 2], below: &mut Vec<[Value; 2]>, changed: &mut bool) {
    let old = std::mem::take(&mut p.bodies[body.0 as usize]);
    let mut new = Vec::with_capacity(old.len());
    let mut held: Vec<Given> = Vec::new();
    for line in old {
        if let Some((place, count)) = gives(p, &line, counts).filter(|&(n, count)| !fits(p, n, count, below)) {
            match held.iter_mut().find(|h| alike(p, h.count, count) && alike(p, h.place, place)) {
                Some(h) => h.lines.push(line),
                None => held.push(Given { place, count, lines: vec![line] }),
            }
            *changed = true;
            continue;
        }
        if !matches!(line, Stmt::Let(_) | Stmt::Do(_) | Stmt::Set(..)) {
            ask(p, &mut held, &mut new);
        }
        match line {
            Stmt::If { when, then, other } => {
                let known = below.len();
                says(p, when, below);
                inside(p, then, counts, below, changed);
                below.truncate(known);
                inside(p, other, counts, below, changed);
            }
            Stmt::Loop { body, .. } => inside(p, body, counts, below, changed),
            _ => {}
        }
        new.push(line);
    }
    ask(p, &mut held, &mut new);
    p.bodies[body.0 as usize] = new;
}

/// One question for the lines of each place.
fn ask(p: &mut Clean, held: &mut Vec<Given>, out: &mut Vec<Stmt>) {
    for Given { place: n, count, lines } in held.drain(..) {
        let Stmt::Do(first) = lines[0] else { unreachable!("a line that gives") };
        let (uniform, place) = (p.def(n).uniform && p.def(count).uniform, p.def(first).place);
        let args = [n, count, Value::NONE, Value::NONE];
        let when = p.add(Def { op: Op::Compare(Compare::UnsignedLt), ty: Ty::BOOL, args, uniform, precise: false, place });
        out.push(Stmt::Let(when));
        let [then, other] = [lines, vec![]].map(|lines| {
            p.bodies.push(lines);
            Body(p.bodies.len() as u32 - 1)
        });
        out.push(Stmt::If { when, then, other });
    }
}

/// What is below what where `when` is true.
fn says(p: &Clean, when: Value, below: &mut Vec<[Value; 2]>) {
    let d = p.def(when);
    match d.op {
        Op::Compare(Compare::UnsignedLt) => below.push([d.args[0], d.args[1]]),
        Op::BoolAnd => d.args[..2].iter().for_each(|&a| says(p, a, below)),
        _ => {}
    }
}

/// The same number: one value, or one made twice in the same way.
fn alike(p: &Clean, a: Value, b: Value) -> bool {
    let (x, y) = (p.def(a), p.def(b));
    a == b || x.op.pure() && (x.op, x.ty, x.args) == (y.op, y.ty, y.args)
}

/// Whether `n` is known to be below `count`.
fn fits(p: &Clean, n: Value, count: Value, below: &[[Value; 2]]) -> bool {
    let known = p.constant(count);
    let enough = |most: Value| alike(p, most, count) || known.zip(p.constant(most)).is_some_and(|(k, most)| most <= k);
    let most = top(p, n);
    known.is_some_and(|k| most < k) || most == 0 && some(p, count) || below.iter().any(|&[a, most]| alike(p, a, n) && enough(most))
}

/// The values made below line `at` of the main body.
fn made_after(p: &Clean, at: usize) -> HashSet<Value> {
    fn all(p: &Clean, lines: &[Stmt], out: &mut HashSet<Value>) {
        for s in lines {
            let mut inside = |b: Body| all(p, p.body(b), out);
            match *s {
                Stmt::If { then, other, .. } => [then, other].into_iter().for_each(&mut inside),
                Stmt::Loop { body, .. } => inside(body),
                Stmt::Let(v) => {
                    out.insert(v);
                }
                _ => {}
            }
        }
    }
    let mut out = HashSet::default();
    all(p, &p.body(p.main)[at + 1..], &mut out);
    out
}

/// A triangle that is not drawn is one point: vertex 0, three times.
fn guard_triangles(p: &mut Clean, vertices: Value) -> bool {
    each_line(p, |e, line| {
        let Stmt::Do(v) = *line else { return false };
        let Def { op: Op::Triangle, args: [which, a, b, c], .. } = *e.p.def(v) else { return false };
        let known = e.p.constant(vertices);
        let may_miss = |e: &Edit, n: Value| known.is_none_or(|k| top(e.p, n) >= k);
        let mut missing = None;
        for n in [a, b, c] {
            if may_miss(e, n) {
                let is = e.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[vertices, n], v);
                missing = Some(missing.map_or(is, |m| e.make(Op::BoolOr, Ty::BOOL, &[m, is], v)));
            }
        }
        let Some(missing) = missing else { return false };
        let zero = e.constant(Scalar::U32, 0);
        let [a, b, c] = [a, b, c].map(|n| {
            let ty = e.p.ty(n);
            let zero = if ty == Ty::U32 { zero } else { e.constant(ty.scalar, 0) };
            e.make(Op::Select, ty, &[missing, zero, n], v)
        });
        e.p.values[v.0 as usize].args = [which, a, b, c];
        true
    })
}

/// An output that no line writes is 0, beside one that some line does: the
/// runtime wants each one written, and nobody may depend on it.
fn fill(p: &mut Clean) -> bool {
    let mut beside = [None; 2];
    let mut written = [vec![false; p.interface.outputs.len()], vec![false; p.interface.primitives.len()]];
    crate::clean::each_line(p, p.main, &mut |s| {
        let Stmt::Do(v) = s else { return };
        match p.def(v).op {
            Op::VertexOutput(n) => {
                written[0][usize::from(n)] = true;
                beside[0].get_or_insert(v);
            }
            Op::PrimitiveOutput(n) => written[1][usize::from(n)] = true,
            Op::Triangle => {
                beside[1].get_or_insert(v);
            }
            _ => {}
        }
    });
    let mut changed = false;
    for (k, written) in written.into_iter().enumerate() {
        let Some(near) = beside[k].filter(|_| written.contains(&false)) else { continue };
        changed |= each_line(p, |e, line| {
            if *line != Stmt::Do(near) {
                return false;
            }
            for n in (0..written.len()).filter(|&n| !written[n]) {
                let list = if k == 0 { &e.p.interface.outputs } else { &e.p.interface.primitives };
                let ty = list[n].ty;
                let zero = e.constant(ty.scalar, 0);
                let value = if ty.width == 1 { zero } else { e.make(Op::Vector, ty, &[zero; 4][..usize::from(ty.width)], near) };
                let op = if k == 0 { Op::VertexOutput(n as u8) } else { Op::PrimitiveOutput(n as u8) };
                let Def { args: [which, ..], place, .. } = *e.p.def(near);
                let args = [which, value, Value::NONE, Value::NONE];
                let v = e.p.add(Def { op, ty, args, uniform: false, precise: false, place });
                e.line(Stmt::Do(v));
            }
            true
        });
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Build, bytes, whole};
    use crate::clean::{Bound, Class, Shape};
    use crate::run::{Memory, Shaded, shade};
    use crate::write::dxil::stage_tests::stages;

    /// The counts and the triangles of [`stages::mesh`] for a buffer that
    /// starts with `counts` and one triangle.
    fn made(counts: [u32; 2], corners: [u32; 3]) -> Shaded {
        let mut p = stages::mesh();
        assert!(rules(&mut p));
        crate::clean::check::check(&p).unwrap();
        let mut words = vec![7; 4096];
        words[..2].copy_from_slice(&counts);
        words[4..7].copy_from_slice(&corners);
        let mut memory = Memory { buffers: vec![words], ..Memory::default() };
        shade(&p, 16, Shaded::default(), &mut memory).unwrap()
    }

    #[test]
    fn counts_that_make_no_sense_draw_nothing() {
        for (asked, made_of) in [([6, 2], [6, 2]), ([0, 2], [0, 0]), ([13, 2], [0, 0]), ([6, 6], [0, 0]), ([6, 0], [6, 0])] {
            let s = made(asked, [0, 1, 2]);
            assert_eq!(s.counts, made_of, "{asked:?}");
            if made_of == [0, 0] {
                assert!(s.triangles.iter().all(|t| *t == [0; 3]) && s.outputs.iter().flatten().all(|v| *v == [0; 4]));
            }
        }
    }

    #[test]
    fn a_triangle_with_a_corner_that_is_no_vertex_is_a_point() {
        assert_eq!(made([6, 1], [0, 5, 2]).triangles[0], [0, 5, 2]);
        assert_eq!(made([6, 1], [0, 6, 2]).triangles[0], [0, 0, 0]);
    }

    /// Each lane of 8 reads its own two counts; the group has those of the first.
    /// Lane 0 to 3 have 4 triangles, the others `more`.
    fn counts_of_lanes(more: u32, stores: bool) -> Shaded {
        let mut b = Build::new([8, 1, 1]);
        b.p.stage = Stage::Mesh { threads: [8, 1, 1], vertices: 8, primitives: 8 };
        let words = b.resource(Class::Write, Shape::Bytes, Bound::Heap);
        let me = b.input(Input::GroupIndex, Ty::U32);
        let two = b.u32(2);
        let at = b.make(Op::ShiftLeft, Ty::U32, &[me, two]);
        // As the lifter leaves it: the count was in a register of floats.
        let own = b.load(whole(words), bytes(at, 0), Ty::F32);
        let all = b.make(Op::FirstLane, Ty::F32, &[own]);
        let [own, all] = [own, all].map(|v| b.make(Op::Bits, Ty::U32, &[v]));
        let (three, zero, one) = (b.u32(3), b.u32(0), b.u32(1));
        b.write(Op::MeshCounts, &[three, all]);
        if stores {
            b.store(whole(words), bytes(at, 64), me);
        }
        let mine = b.less(me, own);
        b.choose(mine, |b| b.write(Op::Triangle, &[me, zero, one, two]), |_| {});
        let mut p = b.finish();
        assert!(rules(&mut p));
        crate::clean::check::check(&p).unwrap();
        let mut buffer = vec![4; 64];
        buffer[4..8].fill(more);
        shade(&p, 8, Shaded::default(), &mut Memory { buffers: vec![buffer], ..Memory::default() }).unwrap()
    }

    #[test]
    fn no_triangle_is_past_the_count_of_the_group() {
        for stores in [false, true] {
            for more in [0, 4, 7, 200] {
                let s = counts_of_lanes(more, stores);
                assert_eq!(s.counts, [3, 4], "{more} {stores}");
                assert!(s.triangles[..4].iter().all(|t| *t == [0, 1, 2]), "{more} {stores}");
                assert!(s.triangles[4..].iter().all(|t| *t == [0; 3]), "{more} {stores}: {:?}", s.triangles);
            }
        }
    }

    #[test]
    fn what_a_program_asks_itself_is_not_asked_again() {
        let questions = |p: &Clean| p.values.iter().filter(|d| d.op == Op::Compare(Compare::UnsignedLt)).count();
        // The program as it is asks for both, and the counts ask twice.
        let mut p = stages::mesh();
        let before = questions(&p);
        rules(&mut p);
        assert_eq!(questions(&p), before + 2);
        // Vertices and triangles by one place that nothing holds: one question
        // for all of them, for the counts are one number.
        let mut b = Build::new([16, 1, 1]);
        b.p.stage = Stage::Mesh { threads: [16, 1, 1], vertices: 16, primitives: 16 };
        let words = b.resource(Class::Read, Shape::Bytes, Bound::Heap);
        let n = b.load(whole(words), bytes(None, 0), Ty::U32);
        b.write(Op::MeshCounts, &[n, n]);
        let me = b.input(Input::GroupIndex, Ty::U32);
        let zero = b.u32(0);
        b.write(Op::Triangle, &[me, zero, zero, zero]);
        b.write(Op::Triangle, &[me, zero, zero, zero]);
        let mut p = b.finish();
        rules(&mut p);
        crate::clean::check::check(&p).unwrap();
        let ifs = |p: &Clean| p.bodies.iter().flatten().filter(|s| matches!(s, Stmt::If { .. })).count();
        assert_eq!(ifs(&p), 1);
        assert_eq!(p.body(p.main).iter().filter(|s| matches!(**s, Stmt::Do(v) if p.def(v).op == Op::Triangle)).count(), 0);
    }

    #[test]
    fn what_the_program_shows_is_not_asked() {
        let mut b = Build::new([1; 3]);
        b.p.stage = Stage::Mesh { threads: [1; 3], vertices: 128, primitives: 128 };
        let me = b.input(Input::GroupIndex, Ty::U32);
        let id = b.input(Input::GroupId(0), Ty::U32);
        let (three, one, low) = (b.u32(3), b.u32(1), b.u32(127));
        let more = b.make(Op::And, Ty::U32, &[id, low]);
        let more = b.make(Op::IntAdd, Ty::U32, &[more, one]);
        b.write(Op::MeshCounts, &[three, more]);
        b.write(Op::Triangle, &[me, me, one, me]);
        let mut p = b.finish();
        assert!(!rules(&mut p));
        // The other way round, the corners are asked for and the counts are not.
        let say = p.body(p.main).iter().find_map(|s| if let Stmt::Do(v) = *s { Some(v) } else { None }).unwrap();
        p.values[say.0 as usize].args.swap(0, 1);
        assert!(rules(&mut p));
        assert_eq!(p.def(say).args[..2], [more, three]);
    }
}
