//! Reads of arrays that the program holds itself.

use super::build::{Build, bytes, whole};
use tequila_ssa_decompiler::clean::{Address, Bound, Class, Clean, Input, Offset, Op, Shape, Ty};

/// The elements of an array: how many, and the words of each.
pub const SIZES: [(u32, u32); 6] = [(1, 4), (2, 3), (3, 4), (4, 1), (5, 2), (9, 4)];

/// Threads of one group; each reads its own element, and element 0 at a place
/// the program knows.
pub const THREADS: u32 = 16;

/// What an array of `rows` elements of `words` words holds: floats, and no word
/// twice.
pub fn holds(rows: u32, words: u32) -> Vec<u32> {
    (0..rows * words).map(|n| (n as f32 * 0.75 - 2.0).to_bits()).collect()
}

/// Stores, for each thread, an element as floats, the same as whole numbers,
/// and the second word on its own.
pub fn program(rows: u32, words: u32) -> Clean {
    let mut b = Build::new([THREADS, 1, 1]);
    let bound = Bound::Held(holds(rows, words));
    let table = b.resource(Class::Read, Shape::Structured { stride: 4 * words }, bound);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    let thread = b.input(Input::GroupIndex, Ty::U32);
    let count = b.u32(rows);
    let index = b.make(Op::UnsignedRem, Ty::U32, &[thread, count]);
    let size = b.u32(64);
    let to = b.make(Op::IntMul, Ty::U32, &[thread, size]);
    let zero = b.u32(0);
    for (n, (ty, index)) in [(Ty::F32, index), (Ty::U32, index), (Ty::F32, zero)].into_iter().enumerate() {
        let at = |fixed| Address::Element { index, byte: Offset { value: None, fixed } };
        let r = b.load(whole(table), at(0), Ty { width: words as u8, ..ty });
        b.store(whole(out), bytes(to, 16 * n as u32), r);
        if words > 1 && n == 0 {
            let r = b.load(whole(table), at(4), ty);
            b.store(whole(out), bytes(to, 48), r);
        }
    }
    b.finish()
}
