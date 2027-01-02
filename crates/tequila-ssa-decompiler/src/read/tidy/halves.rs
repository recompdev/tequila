//! Two variables of 16 bits that shared a register: a join of a word that is
//! put together from two halves and only taken apart again is a join of each.

use crate::hash::Map as HashMap;

use super::replace;
use crate::clean::{Clean, Def, Join, Op, Scalar, Stmt, Ty, Value};
use crate::edit::each_line;

/// What is known of a join: it is put together somewhere, it is only taken
/// apart, and the type of its halves.
#[derive(Clone, Copy)]
struct Seen {
    packed: bool,
    apart: bool,
    half: Option<Scalar>,
}

pub fn halves(p: &mut Clean) -> bool {
    let word = |t: Ty| t.width == 1 && matches!(t.scalar, Scalar::U32 | Scalar::I32 | Scalar::F32);
    let mut seen: Vec<Seen> = p.joins.iter().map(|&t| Seen { packed: false, apart: word(t), half: None }).collect();
    let join = |p: &Clean, v: Value| if let Op::Join(j) = p.def(v).op { Some(j.0 as usize) } else { None };
    for s in p.bodies.iter().flatten() {
        match *s {
            Stmt::Let(v) | Stmt::Do(v) => {
                let d = *p.def(v);
                p.each_arg(v, |a| {
                    let Some(j) = join(p, a) else { return };
                    match (d.op, &mut seen[j].half) {
                        (Op::Half(_), Some(t)) if *t != d.ty.scalar => *t = Scalar::U16,
                        (Op::Half(_), t) => *t = Some(d.ty.scalar),
                        _ => seen[j].apart = false,
                    }
                });
            }
            Stmt::Set(j, v) => {
                seen[j.0 as usize].packed |= p.def(v).op == Op::PackHalves;
                if let Some(from) = join(p, v) {
                    seen[from].apart = false;
                }
            }
            Stmt::If { when, .. } => {
                if let Some(j) = join(p, when) {
                    seen[j].apart = false;
                }
            }
            _ => {}
        }
    }
    let mut two: HashMap<Join, ([Join; 2], Ty)> = HashMap::default();
    for (j, s) in seen.iter().enumerate() {
        if let Seen { packed: true, apart: true, half: Some(t) } = *s {
            let ty = Ty::one(t);
            let first = p.joins.len() as u32;
            p.joins.extend([ty, ty]);
            two.insert(Join(j as u32), ([Join(first), Join(first + 1)], ty));
        }
    }
    if two.is_empty() {
        return false;
    }
    let mut reads: HashMap<Value, [Value; 2]> = HashMap::default();
    let mut same: HashMap<Value, Value> = HashMap::default();
    each_line(p, |e, s| {
        match *s {
            Stmt::Set(j, v) => {
                let Some(&(to, ty)) = two.get(&j) else { return false };
                let d = *e.p.def(v);
                for (k, to) in to.into_iter().enumerate() {
                    let own = if d.op == Op::PackHalves { Some(d.args[k]) } else { None };
                    // The same bits, as they were before they went into a word.
                    let bare = |h: Value| if e.p.def(h).op == Op::Bits { e.p.def(h).args[0] } else { h };
                    let own = own.map(|h| if e.p.ty(bare(h)) == ty { bare(h) } else { h });
                    let half = match own {
                        Some(h) if e.p.ty(h) == ty => h,
                        Some(h) => e.make(Op::Bits, ty, &[h], v),
                        None => e.make(Op::Half(k as u8), ty, &[v], v),
                    };
                    e.line(Stmt::Set(to, half));
                }
                e.drop_line();
            }
            Stmt::Let(v) => {
                let d = *e.p.def(v);
                let Op::Join(j) = d.op else { return false };
                let Some(&(from, ty)) = two.get(&j) else { return false };
                let read = |j: Join| Def { op: Op::Join(j), ty, ..d };
                let own = from.map(|j| e.effect(read(j)));
                reads.insert(v, own);
                e.drop_line();
            }
            _ => return false,
        }
        true
    });
    // On its own: a body inside another may come before the line it reads.
    each_line(p, |e, s| {
        let Stmt::Let(v) = *s else { return false };
        let d = *e.p.def(v);
        let (Op::Half(k), Some(own)) = (d.op, reads.get(&d.args[0])) else { return false };
        let h = own[usize::from(k & 1)];
        if e.p.ty(h) == d.ty {
            same.insert(v, h);
        } else {
            let bits = e.def(Op::Bits, d.ty, &[h], v);
            e.p.values[v.0 as usize] = bits;
        }
        true
    });
    replace(p, |v| same.get(&v).copied());
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Build;
    use crate::clean::{Input, check};

    #[test]
    fn a_register_of_two_halves_is_two_variables() {
        let mut b = Build::new([1; 3]);
        let half = Ty::one(Scalar::F16);
        let x = b.input(Input::ThreadInGroup(0), Ty::U32);
        let x = b.make(Op::UnsignedToFloat, Ty::F32, &[x]);
        let one = b.make(Op::ToHalf, half, &[x]);
        let bits = b.make(Op::Bits, Ty::one(Scalar::U16), &[one]);
        let zero = b.u32(0);
        let j = b.join(zero);
        let when = b.make(Op::IsFirstLane, Ty::BOOL, &[]);
        b.choose(
            when,
            |b| {
                let pack = b.make(Op::PackHalves, Ty::U32, &[bits, bits]);
                b.line(Stmt::Set(j, pack));
            },
            |b| b.line(Stmt::Set(j, zero)),
        );
        let r = b.read(j);
        let low = b.make(Op::Half(0), half, &[r]);
        let high = b.make(Op::Half(1), half, &[r]);
        let _ = b.make(Op::FloatAdd, half, &[low, high]);
        let mut p = b.finish();
        assert!(halves(&mut p));
        assert_eq!(check::check(&p), Ok(()));
        let sets: Vec<Stmt> = p.bodies.iter().flatten().copied().filter(|s| matches!(s, Stmt::Set(..))).collect();
        assert_eq!(sets[2..4], [Stmt::Set(Join(j.0 + 1), one), Stmt::Set(Join(j.0 + 2), one)]);
        assert!(!halves(&mut p));
    }

    #[test]
    fn a_half_taken_in_a_body_inside_is_found_too() {
        let mut b = Build::new([1; 3]);
        let half = Ty::one(Scalar::F16);
        let zero = b.u32(0);
        let j = b.join(zero);
        let x = b.make(Op::UnsignedToFloat, Ty::F32, &[zero]);
        let h = b.make(Op::ToHalf, half, &[x]);
        let h = b.make(Op::Bits, Ty::one(Scalar::U16), &[h]);
        let when = b.make(Op::IsFirstLane, Ty::BOOL, &[]);
        let nothing = |_: &mut Build| {};
        // The body inside is written first, before the line that it reads.
        b.choose(
            when,
            |b| {
                let pack = b.make(Op::PackHalves, Ty::U32, &[h, h]);
                b.line(Stmt::Set(j, pack));
                let r = b.read(j);
                b.choose(when, |b| _ = b.make(Op::Half(0), half, &[r]), nothing);
            },
            nothing,
        );
        let mut p = b.finish();
        assert!(super::halves(&mut p));
        assert_eq!(check::check(&p), Ok(()));
        let of_join = |v: Value| matches!(p.def(v).op, Op::Half(_)) && matches!(p.def(p.def(v).args[0]).op, Op::Join(_));
        let halves = |s: &&Stmt| matches!(s, Stmt::Let(v) if of_join(*v));
        assert_eq!(p.bodies.iter().flatten().filter(halves).count(), 0);
    }
}
