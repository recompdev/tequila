//! Which point of the hit's triangle a program reads. A node holds up to four
//! triangles over the same points; the low bits of its pointer say which one,
//! and a byte of its last word in what order that one has them.

use super::view::View;
use crate::clean::{Op, Value};

/// The points in the node of each of its triangles.
const POINTS: [[u32; 3]; 4] = [[0, 1, 2], [1, 3, 2], [2, 3, 4], [2, 4, 0]];

/// The corner that `point` numbers, for a hit in `node`: the first, or the one
/// the first or the second barycentric goes with. The number is worked out for
/// each triangle and each order it can have, whatever else the words hold.
pub(super) fn corner(v: &View, point: Value, node: Value) -> Option<u8> {
    let node = v.key(v.one(node));
    let mut left = [true; 3];
    for triangle in 0..4 {
        for (first, second) in [(0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1)] {
            for other in [0x5A3C_96E1_u32, 0xA5C3_691E] {
                let order = other & !(0xF << (8 * triangle)) | (first | second << 2) << (8 * triangle);
                let known = Known { v, node, pointer: other & !7 | triangle, order };
                let n = known.number(point, 0)?;
                for (c, slot) in [3 - first - second, first, second].into_iter().enumerate() {
                    left[c] &= n == POINTS[triangle as usize][slot as usize];
                }
            }
        }
    }
    left.iter().position(|&c| c).map(|c| c as u8)
}

struct Known<'v, 'a> {
    v: &'v View<'a>,
    node: u32,
    pointer: u32,
    order: u32,
}

impl Known<'_, '_> {
    fn number(&self, x: Value, deep: usize) -> Option<u32> {
        let x = self.v.one(x);
        if let Some(k) = self.v.known(x) {
            return Some(k);
        }
        if self.v.key(x) == self.node {
            return Some(self.pointer);
        }
        if let Some(r) = self.v.d.rays.raw.get(&x) {
            let p = self.v.place(r.low)?;
            let own = p.node.is_some_and(|n| self.v.key(self.v.one(n)) == self.node) && !p.typed;
            return (own && p.at as i32 + r.at == 60).then_some(self.order);
        }
        if deep > 24 {
            return None;
        }
        let mut a = [0; 3];
        let args = self.v.args(x);
        for (n, &x) in a.iter_mut().zip(args) {
            *n = self.number(x, deep + 1)?;
        }
        Some(match self.v.op(x) {
            Op::And => a[0] & a[1],
            Op::Or => a[0] | a[1],
            Op::Xor => a[0] ^ a[1],
            Op::IntAdd => a[0].wrapping_add(a[1]),
            Op::IntSub => a[0].wrapping_sub(a[1]),
            Op::IntMul => a[0].wrapping_mul(a[1]),
            Op::UnsignedMul24 => (a[0] & 0xFF_FFFF).wrapping_mul(a[1] & 0xFF_FFFF),
            Op::ShiftLeft => a[0] << (a[1] & 31),
            Op::ShiftRight => a[0] >> (a[1] & 31),
            Op::UnsignedField => a[0].checked_shr(a[1] & 31)? & 1u32.checked_shl(a[2] & 31)?.wrapping_sub(1),
            _ => return None,
        })
    }
}
