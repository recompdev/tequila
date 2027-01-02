// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! The resolve of the reflections on water takes no colour of a neighbour that
//! has none of this frame.
//!
//! It holds what it kept of the frames before inside the range of the colours
//! around a texel: three by three, and where one of them is black, which is its
//! word for no colour, others further out. Bit 29 of a texel's ray says that
//! nothing was traced there in this frame; all ones, which has the bit too, that
//! no ray belongs there. Wherever else it reads a colour it asks for the bit
//! first; around the texel it asks for nothing but black.
//!
//! The title makes the colour of an untraced ray black in front of this program,
//! where one of its neighbours was traced. To a texel without water, and to a ray
//! with no traced neighbour, nobody writes: there is the last colour that a ray
//! ever had there. At the edge of the water it widens the range, and light that
//! went out long ago stays inside it.
//!
//! Now a colour that is not black is asked for its ray, and with the bit it is
//! black: the program goes on as it does for one. A black one is not asked, so
//! nothing is read outside the picture that was not read before.

use tequila_ssa_decompiler::clean::{
    Access, AccessId, Address, Binding, Body, Class, Clean, Compare, Def, Join, Op, Scalar, Stmt, Ty, Value, What,
};
use tequila_ssa_decompiler::edit;

const NOT_TRACED: u32 = 1 << 29;
/// Five reads for a neighbour, in a loop that does two of them a turn.
const READS: usize = 10;

/// A load of one texel of a picture that is no list of pictures.
#[derive(Clone, Copy)]
struct Load {
    value: Value,
    from: Binding,
    at: Address,
}

fn load(p: &Clean, value: Value) -> Option<Load> {
    let Op::Access(a) = p.def(value).op else { return None };
    let &Access { on: Some(from), at: at @ Address::Texel(_), what: What::Load { .. }, .. } = p.access(a) else { return None };
    (from.index.is_none() && p.resources[from.resource.0 as usize].class == Class::Read).then_some(Load { value, from, at })
}

/// The ray that `s` asks for its bit, and the lines for one that was traced.
fn asked(p: &Clean, s: Stmt) -> Option<(Load, Body)> {
    let Stmt::If { when, then, other } = s else { return None };
    let traced = match p.def(when).op {
        Op::Compare(Compare::IntEq) => then,
        Op::Compare(Compare::IntNe) => other,
        _ => return None,
    };
    let beside = |v: Value, k: u32| {
        let [a, b, ..] = p.def(v).args;
        if p.constant(a) == Some(k) { Some(b) } else { (p.constant(b) == Some(k)).then_some(a) }
    };
    let bit = beside(when, 0).filter(|&v| p.def(v).op == Op::And)?;
    Some((load(p, beside(bit, NOT_TRACED)?)?, traced))
}

#[derive(Default)]
struct Found {
    /// The rays, and the colours read behind the question for the ray's bit.
    asked: Vec<(Load, Load)>,
    /// Every load of a texel, and how many loops it is in.
    all: Vec<(Load, u32)>,
}

fn walk(p: &Clean, body: Body, loops: u32, found: &mut Found) {
    for &s in p.body(body) {
        match s {
            Stmt::Let(v) => found.all.extend(load(p, v).map(|l| (l, loops))),
            Stmt::Loop { body, .. } => walk(p, body, loops + 1, found),
            Stmt::If { then, other, .. } => {
                if let Some((ray, traced)) = asked(p, s) {
                    let lines = p.body(traced).iter().filter_map(|s| if let Stmt::Let(v) = *s { load(p, v) } else { None });
                    let colours = lines.filter(|l| l.at == ray.at && p.ty(l.value) == Ty::of(Scalar::F32, 3));
                    found.asked.extend(colours.map(|l| (ray, l)));
                }
                walk(p, then, loops, found);
                walk(p, other, loops, found);
            }
            _ => {}
        }
    }
}

/// A ray, and the colours that are read without a question for theirs.
fn find(p: &Clean) -> Option<(Load, Vec<Value>)> {
    let mut found = Found::default();
    walk(p, p.main, 0, &mut found);
    let &(ray, colour) = found.asked.first()?;
    let same = |&(r, c): &(Load, Load)| (r.from, c.from) == (ray.from, colour.from);
    let open = |l: &Load| l.from == colour.from && !found.asked.iter().any(|(_, c)| c.value == l.value);
    let around: Vec<_> = found.all.iter().filter(|(l, _)| open(l)).collect();
    // Where the ray of one is read already it is changed, or another program.
    let known = |at: Address| found.all.iter().any(|(l, _)| l.from == ray.from && l.at == at);
    let fits = around.len() == READS && around.iter().all(|&&(l, loops)| loops == 2 && !known(l.at));
    (fits && found.asked.iter().all(same)).then(|| (ray, around.iter().map(|(l, _)| l.value).collect()))
}

pub(super) fn repair(p: &mut Clean) -> bool {
    let Some((ray, around)) = find(p) else { return false };
    let Op::Access(ray) = p.def(ray.value).op else { return false };
    edit::each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        let Op::Access(own) = e.p.def(v).op else { return false };
        if !around.contains(&v) {
            return false;
        }
        let [black, none, bit] = [(Scalar::F32, 0), (Scalar::U32, 0), (Scalar::U32, NOT_TRACED)].map(|(of, k)| e.constant(of, k));
        let title = e.effect(*e.p.def(v));
        let [r, g, b] = [0, 1, 2].map(|n| {
            let part = e.make(Op::Part(n), Ty::F32, &[title], v);
            e.make(Op::Compare(Compare::FloatLtGt), Ty::BOOL, &[black, part], v)
        });
        let some = e.make(Op::BoolOr, Ty::BOOL, &[g, b], v);
        let some = e.make(Op::BoolOr, Ty::BOOL, &[r, some], v);

        // The ray of the same texel, 0 for a black one.
        e.p.joins.push(Ty::U32);
        let held = Join(e.p.joins.len() as u32 - 1);
        e.line(Stmt::Set(held, none));
        let access = Access { at: e.p.access(own).at, ..*e.p.access(ray) };
        e.p.accesses.push(access);
        let of_lane = Def {
            op: Op::Access(AccessId(e.p.accesses.len() as u32 - 1)),
            ty: Ty::U32,
            args: [Value::NONE; 4],
            uniform: false,
            ..*e.p.def(v)
        };
        let its = e.p.add(of_lane);
        let [then, other] = [vec![Stmt::Let(its), Stmt::Set(held, its)], vec![]].map(|lines| {
            e.p.bodies.push(lines);
            Body(e.p.bodies.len() as u32 - 1)
        });
        e.line(Stmt::If { when: some, then, other });

        let its = e.effect(Def { op: Op::Join(held), ..of_lane });
        let bit = e.make(Op::And, Ty::U32, &[bit, its], v);
        let untraced = e.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[none, bit], v);
        e.p.values[v.0 as usize] = e.def(Op::Select, Ty::of(Scalar::F32, 3), &[untraced, black, title], v);
        true
    })
}
