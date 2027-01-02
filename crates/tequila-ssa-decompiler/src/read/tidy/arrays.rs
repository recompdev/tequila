//! Lists inside the elements of a structured buffer: a place that moves by a
//! step is a member of a list of that step.
//!
//! The program shows the first byte, the step and the width of each access,
//! not where a list starts or ends. A list ends where the next thing starts;
//! where its members then do not fill it evenly, its first member is taken to
//! have words in front that nobody reads. What fits no list, as words read as
//! single ones here and as a row there, makes the element a list of words.

use crate::clean::{Clean, Field, FieldShape, Op, Scalar, Value};

/// Words a line reads or writes in an element, all in bytes. `step` 0: at a
/// fixed place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Reach {
    pub at: u32,
    pub size: u32,
    pub step: u32,
    pub float: bool,
}

/// A place this many steps behind the first of a list is still told as a
/// place in it, not as a list of its own: a loop that was written out reads
/// `list[i + 1]` and further.
const NEAR: u32 = 3;

/// A number `v` is a multiple of. The place in a list does not wrap, so a
/// product counts whole.
pub(super) fn step(p: &Clean, v: Value) -> u32 {
    let d = p.def(v);
    let common = |mut a: u32, mut b: u32| {
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    // A number that is always 0 is a multiple of all and shows no step.
    let zeros = |v| match crate::range::low_zeros(p, v) {
        32 => 1,
        n => 1 << n,
    };
    match d.op {
        Op::Constant(k) => k,
        Op::IntAdd => common(step(p, d.args[0]), step(p, d.args[1])),
        Op::IntMul => step(p, d.args[0]).saturating_mul(step(p, d.args[1])),
        Op::ShiftLeft => p.constant(d.args[1]).map_or(1, |k| step(p, d.args[0]).saturating_mul(1 << (k & 31))),
        Op::And => zeros(d.args[0]).max(zeros(d.args[1])),
        _ => zeros(v),
    }
}

#[derive(Debug)]
struct List {
    at: u32,
    step: u32,
    members: Vec<Reach>,
    count: u32,
}

impl List {
    /// The place of `r` in a member of the list, where it is in one.
    fn holds(&self, r: Reach) -> Option<u32> {
        let from = r.at.checked_sub(self.at)?;
        let near = from / self.step <= NEAR && (r.step == 0 || r.step == self.step);
        (near && from % self.step + r.size <= self.step).then_some(from % self.step)
    }

    fn end_of_first(&self) -> u32 {
        self.at + self.step
    }
}

/// The fields of an element of `stride` bytes, by place; `None` where they are
/// no more than words.
pub(super) fn fields(all: &[Reach], stride: u32) -> Option<Vec<Field>> {
    let mut lists: Vec<List> = Vec::new();
    let (mut moving, mut fixed): (Vec<Reach>, Vec<Reach>) = all.iter().partition(|r| r.step != 0);
    moving.sort_unstable();
    for r in moving {
        if r.size > r.step || r.at.saturating_add(r.size) > stride {
            return None;
        }
        if let Some(l) = lists.last_mut() {
            if l.holds(r).is_some() {
                l.members.push(r);
                continue;
            }
            if r.at < l.end_of_first() {
                return None;
            }
        }
        lists.push(List { at: r.at, step: r.step, members: vec![r], count: 0 });
    }
    fixed.retain(|&r| {
        let of = lists.iter_mut().rev().find(|l| l.holds(r).is_some());
        if let Some(l) = of {
            l.members.push(r);
            return false;
        }
        true
    });
    let mut out = super::layout::runs(&fixed, false);
    let ends: Vec<(u32, u32)> = out.iter().map(|f| (f.at, f.at + size(f))).collect();
    // From the last to the first: a list ends where the next thing starts.
    for k in (0..lists.len()).rev() {
        let before = lists[..k].last().map_or(0, List::end_of_first);
        let l = &mut lists[k];
        let before = ends.iter().filter(|e| e.0 < l.at).map(|e| e.1).fold(before, u32::max);
        let end = out.iter().map(|f| f.at).filter(|&at| at >= l.at).fold(stride, u32::min);
        let less = (l.step - (end - l.at) % l.step) % l.step;
        let last = l.members.iter().map(|r| (r.at - l.at) % l.step + r.size).max()?;
        if end != stride && last + less <= l.step && l.at >= before + less {
            l.at -= less;
        }
        l.count = (end - l.at) / l.step;
        let far = l.members.iter().map(|r| (r.at - l.at) / l.step).max()?;
        if l.count <= far {
            return None;
        }
        let of: Vec<Reach> =
            l.members.iter().map(|r| Reach { at: (r.at - l.at) % l.step, ..*r }).collect();
        // A member of whole rows is made of vectors.
        let mut own = super::layout::runs(&of, l.step.is_multiple_of(16));
        own.iter_mut().for_each(|f| f.at += l.at);
        if own.first().is_some_and(|f| f.at != l.at) {
            // The place where a member starts.
            own.insert(0, Field { at: l.at, scalar: Scalar::U32, shape: FieldShape::Vector(1), array: None });
        }
        own.iter_mut().for_each(|f| f.array = Some((l.count, l.step)));
        out.extend(own);
    }
    out.sort_by_key(|f| f.at);
    let over = out.windows(2).any(|w| w[0].at + size(&w[0]) > w[1].at);
    let lost = all.iter().any(|&r| place(&out, r).is_none());
    (!over && !lost).then_some(out)
}

/// An element as a list of its words.
pub(super) fn words(all: &[Reach], stride: u32) -> Vec<Field> {
    let floats = all.iter().filter(|r| r.float).count();
    let scalar = if 2 * floats > all.len() { Scalar::F32 } else { Scalar::U32 };
    vec![Field { at: 0, scalar, shape: FieldShape::Vector(1), array: Some((stride / 4, 4)) }]
}

pub(super) fn size(f: &Field) -> u32 {
    let FieldShape::Vector(n) = f.shape else { return 0 };
    4 * u32::from(n)
}

/// The field all of `r` is in; of a list of words the first word of it.
pub(super) fn place(fields: &[Field], r: Reach) -> Option<usize> {
    fields.iter().position(|f| {
        if let Some((count, 4)) = f.array {
            // `list[i - 1]` starts below the list.
            let first = i64::from(r.at as i32) - i64::from(f.at);
            let words = first / 4..first / 4 + i64::from(r.size / 4);
            return if r.step == 0 { words.start >= 0 && words.end <= count.into() } else { first.abs() < 4 * i64::from(count) };
        }
        let Some(from) = r.at.checked_sub(f.at) else { return false };
        match f.array {
            Some((count, step)) => {
                (r.step == 0 || r.step == step) && from / step < count && from % step + r.size <= size(f)
            }
            None => r.step == 0 && from + r.size <= size(f),
        }
    })
}
