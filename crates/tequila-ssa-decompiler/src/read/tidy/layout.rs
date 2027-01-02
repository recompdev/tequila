//! The fields of constant buffers and structures, from what is read and
//! written, and which field each access is on.

use super::arrays::{self, Reach};
use crate::clean::{Address, Atomic, Bound, Class, Clean, Field, FieldShape, Op, Resource, Scalar, Shape, Stmt, Value, What};

/// Resource, words and type of an access to a buffer that has fields. A place
/// in a constant buffer that moves is no field: such a buffer is told by rows.
fn reach(p: &Clean, v: Value) -> Option<(usize, Reach)> {
    let Op::Access(a) = p.def(v).op else { return None };
    let a = p.access(a);
    let on = a.on?.resource.0 as usize;
    let r = &p.resources[on];
    let (Address::Bytes(o) | Address::Element { byte: o, .. }) = a.at else { return None };
    // A place several ways bring says nothing of its step. It is one of words:
    // the console drops the two bits below.
    let step = o.value.map_or(0, |v| Some(arrays::step(p, v)).filter(|s| s.is_multiple_of(4)).unwrap_or(4));
    let has = match r.shape {
        Shape::Structured { .. } => true,
        _ => r.class == Class::Constants && step == 0,
    };
    let ty = match a.what {
        What::Store { data, .. } => p.ty(data),
        _ => p.ty(v),
    };
    let whole = o.fixed.is_multiple_of(4) && ty.scalar.bits() == 32;
    (has && whole).then_some((
        on,
        Reach { at: o.fixed, size: 4 * u32::from(ty.width), step, float: ty.scalar == Scalar::F32 },
    ))
}

/// An atomic that compares signed numbers.
fn signed(p: &Clean, v: Value) -> bool {
    let what = |a| p.access(a).what;
    matches!(p.def(v).op, Op::Access(a) if matches!(what(a), What::Atomic { op: Atomic::SignedMin | Atomic::SignedMax, .. }))
}

pub fn layout(p: &mut Clean) -> bool {
    let lines = p.bodies.iter().flatten().filter_map(|s| match *s {
        Stmt::Let(v) | Stmt::Do(v) => Some(v),
        _ => None,
    });
    let found: Vec<(Value, usize, Reach)> = lines.filter_map(|v| reach(p, v).map(|(on, r)| (v, on, r))).collect();
    let mut changed = false;
    for on in 0..p.resources.len() {
        let all: Vec<Reach> = found.iter().filter(|f| f.1 == on).map(|f| f.2).collect();
        let mut layout = fields(&p.resources[on], &all);
        // The smaller of two signed numbers is a question to a signed place.
        for (_, _, r) in found.iter().filter(|f| f.1 == on && signed(p, f.0)) {
            if let Some(f) = arrays::place(&layout, *r) {
                layout[f].scalar = Scalar::I32;
            }
        }
        changed |= p.resources[on].layout != layout;
        p.resources[on].layout = layout;
    }
    for (v, on, r) in found {
        let field = arrays::place(&p.resources[on].layout, r).map(|f| f as u32);
        if let Op::Access(a) = p.def(v).op {
            let own = &mut p.accesses[a.0 as usize].field;
            changed |= *own != field;
            *own = field;
        }
    }
    changed
}

fn fields(of: &Resource, all: &[Reach]) -> Vec<Field> {
    match of.shape {
        // An element of a table the program holds is one vector of one type,
        // whatever each read takes it for.
        Shape::Structured { stride } if matches!(of.bound, Bound::Held(_)) && all.iter().all(|r| r.step == 0) => {
            let scalar = if all.iter().all(|r| r.float) { Scalar::F32 } else { Scalar::U32 };
            let field = Field { at: 0, scalar, shape: FieldShape::Vector((stride / 4) as u8), array: None };
            Some(field).filter(|_| !all.is_empty()).into_iter().collect()
        }
        Shape::Structured { stride } if stride != 0 && !all.is_empty() => {
            arrays::fields(all, stride).unwrap_or_else(|| arrays::words(all, stride))
        }
        _ => runs(all, of.class == Class::Constants),
    }
}

/// Reads that touch the same words are of one field while it is no longer than
/// four words; in a constant buffer, whose rows are vectors, the words of one
/// row belong together when they have one type. Words read as floats and as
/// numbers are what most of their readers say.
pub(super) fn runs(all: &[Reach], rows: bool) -> Vec<Field> {
    let mut all = all.to_vec();
    let floats = |at: u32| all.iter().filter(|r| r.at == at).map(|r| if r.float { 1 } else { -1 }).sum::<i32>();
    let votes: Vec<i32> = all.iter().map(|r| floats(r.at)).collect();
    all.iter_mut().zip(votes).filter(|(_, n)| *n != 0).for_each(|(r, n)| r.float = n > 0);
    all.sort_unstable_by_key(|r| (r.at, r.size, r.float));
    let mut out: Vec<Reach> = Vec::new();
    for r in all {
        if let Some(l) = out.last_mut() {
            let end = (l.at + l.size).max(r.at + r.size);
            let shared = r.at < l.at + l.size;
            let near = if rows { l.at / 16 == (end - 1) / 16 } else { shared && end - l.at <= 16 };
            if near && (shared || l.float == r.float) {
                l.size = end - l.at;
                continue;
            }
            if shared {
                // They fit no vector.
                continue;
            }
        }
        out.push(r);
    }
    out.into_iter()
        .map(|r| Field {
            at: r.at,
            scalar: if r.float { Scalar::F32 } else { Scalar::U32 },
            shape: FieldShape::Vector((r.size / 4) as u8),
            array: None,
        })
        .collect()
}
