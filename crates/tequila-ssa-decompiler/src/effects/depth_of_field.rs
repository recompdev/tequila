//! Depth of field: how far a pixel is out of focus is the radius of a circle,
//! before the focus below 0, held to 23 pixels where it is computed. 0 is in
//! focus, what the programs write themselves for everything between the two
//! ranges, so every such radius becomes 0.

use crate::clean::{Clean, Def, Op, Scalar, Ty, Value};
use crate::edit::replace;

const LARGEST: f32 = 23.0;

/// Whether `v` holds a radius to its largest size, on both sides of the focus
/// or on one.
fn is_radius(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    let is = |v: Value, x: f32| p.constant(v) == Some(x.to_bits());
    let ends = |low: Value, high: Value| is(high, LARGEST) && (is(low, -LARGEST) || is(low, 0.0));
    let [a, b, c, _] = d.args;
    match d.op {
        _ if d.ty != Ty::F32 => false,
        Op::FloatMedian => ends(a, b) || ends(b, a) || ends(a, c) || ends(c, a) || ends(b, c) || ends(c, b),
        // One end behind the other.
        Op::FloatMin | Op::FloatMax => [(a, b), (b, a)].iter().any(|&(end, inner)| {
            let inner = p.def(inner);
            let [x, y] = [inner.args[0], inner.args[1]];
            match (d.op, inner.op) {
                (Op::FloatMin, Op::FloatMax) => ends(x, end) || ends(y, end),
                (Op::FloatMax, Op::FloatMin) => ends(end, x) || ends(end, y),
                _ => false,
            }
        }),
        _ => false,
    }
}

pub(super) fn leave_out(p: &mut Clean) -> bool {
    let radius: Vec<bool> = (0..p.values.len() as u32).map(|v| is_radius(p, Value(v))).collect();
    if !radius.contains(&true) {
        return false;
    }
    let none = Def {
        op: Op::Constant(0),
        ty: Ty::one(Scalar::F32),
        args: [Value::NONE; 4],
        uniform: true,
        precise: false,
        place: u32::MAX,
    };
    let none = p.add(none);
    replace(p, |v| (radius.get(v.0 as usize) == Some(&true)).then_some(none))
}
