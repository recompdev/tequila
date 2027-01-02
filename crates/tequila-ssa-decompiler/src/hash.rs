//! A fixed, fast hasher for the crate's lookup tables, all of them.
//!
//! The keys are small numbers and short records of them. The hash has no seed,
//! so a table gives its keys in the same order each run: one container gives one
//! program, in every process. A table of the standard library has another order
//! in each, and none is used here. Who walks a table sorts what he takes from it
//! all the same, where an output hangs on the order.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

pub(crate) type Map<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;
pub(crate) type Set<K> = HashSet<K, BuildHasherDefault<Fx>>;

/// The multiply-rotate hash rustc uses for its own tables.
#[derive(Default)]
pub struct Fx(u64);

impl Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for &w in words {
            self.write_u64(u64::from_le_bytes(w));
        }
        for &b in rest {
            self.write_u64(u64::from(b));
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
}
