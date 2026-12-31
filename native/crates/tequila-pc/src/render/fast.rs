//! Maps by numbers of our own or addresses, looked at for every draw: nobody picks such keys to make them collide, so they need no more than
//! a multiplication. (The standard library's way took 3 % of the recording threads.)
use std::hash::{BuildHasherDefault, Hasher};

pub(crate) type Map<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<Sum>>;

#[derive(Clone, Copy)]
pub(crate) struct Sum(u64);

impl Default for Sum {
    #[inline]
    fn default() -> Sum {
        Sum(0x243f_6a88_85a3_08d3)
    }
}

impl Sum {
    /// Both halves of the product count: the low one alone leaves the low bits of an address on 256 bytes empty, which the maps take their
    /// places from.
    #[inline]
    fn add(&mut self, word: u64) {
        let product = u128::from(self.0 ^ word) * 0x9e37_79b9_7f4a_7c15;
        self.0 = product as u64 ^ (product >> 64) as u64;
    }
}

impl Hasher for Sum {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        words.iter().for_each(|w| self.add(u64::from_le_bytes(*w)));
        let n = rest.len();
        if n != 0 {
            let word = if n >= 4 {
                let lo = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
                let hi = u32::from_le_bytes([rest[n - 4], rest[n - 3], rest[n - 2], rest[n - 1]]);
                u64::from(lo) | (u64::from(hi) << ((n - 4) * 8))
            } else {
                u64::from(rest[0])
                    | (u64::from(rest[n >> 1]) << ((n >> 1) * 8))
                    | (u64::from(rest[n - 1]) << ((n - 1) * 8))
            };
            self.add(word);
        }
    }
    #[inline]
    fn write_u8(&mut self, n: u8) {
        self.add(n.into());
    }
    #[inline]
    fn write_u16(&mut self, n: u16) {
        self.add(n.into());
    }
    #[inline]
    fn write_u32(&mut self, n: u32) {
        self.add(n.into());
    }
    #[inline]
    fn write_u64(&mut self, n: u64) {
        self.add(n);
    }
    #[inline]
    fn write_u128(&mut self, n: u128) {
        self.add(n as u64);
        self.add((n >> 64) as u64);
    }
    #[inline]
    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }
    #[inline]
    fn write_i8(&mut self, n: i8) {
        self.add((n as u8).into());
    }
    #[inline]
    fn write_i16(&mut self, n: i16) {
        self.add((n as u16).into());
    }
    #[inline]
    fn write_i32(&mut self, n: i32) {
        self.add((n as u32).into());
    }
    #[inline]
    fn write_i64(&mut self, n: i64) {
        self.add(n as u64);
    }
    #[inline]
    fn write_i128(&mut self, n: i128) {
        self.write_u128(n as u128);
    }
    #[inline]
    fn write_isize(&mut self, n: isize) {
        self.add(n as usize as u64);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::{BuildHasher, Hash};

    fn sum(key: impl Hash) -> u64 {
        BuildHasherDefault::<Sum>::default().hash_one(key)
    }

    #[derive(Clone, Copy)]
    struct OrigSum(u64);

    impl Default for OrigSum {
        fn default() -> Self {
            Self(0x243f_6a88_85a3_08d3)
        }
    }

    impl OrigSum {
        #[inline]
        fn add(&mut self, word: u64) {
            let product = u128::from(self.0 ^ word) * 0x9e37_79b9_7f4a_7c15;
            self.0 = product as u64 ^ (product >> 64) as u64;
        }
    }

    impl Hasher for OrigSum {
        #[inline(never)]
        fn write(&mut self, bytes: &[u8]) {
            let (words, rest) = bytes.as_chunks::<8>();
            words.iter().for_each(|w| self.add(u64::from_le_bytes(*w)));
            if !rest.is_empty() {
                let mut last = [0; 8];
                last[..rest.len()].copy_from_slice(rest);
                self.add(u64::from_le_bytes(last));
            }
        }
        #[inline]
        fn write_u8(&mut self, n: u8) {
            self.add(n.into());
        }
        #[inline]
        fn write_u32(&mut self, n: u32) {
            self.add(n.into());
        }
        #[inline]
        fn write_u64(&mut self, n: u64) {
            self.add(n);
        }
        #[inline]
        fn write_usize(&mut self, n: usize) {
            self.add(n as u64);
        }
        #[inline]
        fn finish(&self) -> u64 {
            self.0
        }
    }

    #[test]
    fn fast_sum_is_bit_exact_with_original_for_all_lengths_and_ints() {
        let orig = |v: &dyn Fn(&mut OrigSum), n: &dyn Fn(&mut Sum)| {
            let mut a = OrigSum::default();
            let mut b = Sum::default();
            v(&mut a);
            n(&mut b);
            assert_eq!(b.finish(), a.finish());
        };
        for len in 0usize..=64 {
            let bytes: Vec<u8> = (0..len).map(|i| (i * 37 + 13) as u8).collect();
            let mut a = OrigSum::default();
            let mut b = Sum::default();
            a.write(&bytes);
            b.write(&bytes);
            assert_eq!(b.finish(), a.finish(), "byte slice len={len}");
        }
        for v in [0u16, 1, 0x1234, u16::MAX] {
            orig(&|h| h.write_u16(v), &|h| h.write_u16(v));
        }
        for v in [0u128, 1, 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210, u128::MAX] {
            orig(&|h| h.write_u128(v), &|h| h.write_u128(v));
        }
        for v in [i8::MIN, -1, 0, 1, i8::MAX] {
            orig(&|h| h.write_i8(v), &|h| h.write_i8(v));
        }
        for v in [i16::MIN, -1, 0, 1, i16::MAX] {
            orig(&|h| h.write_i16(v), &|h| h.write_i16(v));
        }
        for v in [i32::MIN, -42, -1, 0, 1, 42, i32::MAX] {
            orig(&|h| h.write_i32(v), &|h| h.write_i32(v));
        }
        for v in [i64::MIN, -1, 0, 1, i64::MAX] {
            orig(&|h| h.write_i64(v), &|h| h.write_i64(v));
        }
        for v in [i128::MIN, -1, 0, 1, i128::MAX] {
            orig(&|h| h.write_i128(v), &|h| h.write_i128(v));
        }
        for v in [isize::MIN, -1, 0, 1, isize::MAX] {
            orig(&|h| h.write_isize(v), &|h| h.write_isize(v));
        }
        let orig_one = BuildHasherDefault::<OrigSum>::default();
        let new_one = BuildHasherDefault::<Sum>::default();
        assert_eq!(new_one.hash_one([1u32, 2, 3]), orig_one.hash_one([1u32, 2, 3]));
        assert_eq!(new_one.hash_one([1u32, 2, 3, 4, 5, 6, 7, 8, 9, 10]), orig_one.hash_one([1u32, 2, 3, 4, 5, 6, 7, 8, 9, 10]));
        assert_eq!(new_one.hash_one((0x1234_5678u64, 7u32, 3u16, -9i32)), orig_one.hash_one((0x1234_5678u64, 7u32, 3u16, -9i32)));
    }

    #[test]
    #[ignore = "fast::Sum benchmark; run with --release --ignored --nocapture"]
    fn bench_fast_sum_old_vs_new() {
        const ITERS: usize = 5_000_000;
        let bench = |name: &str, f_old: &dyn Fn(u64) -> u64, f_new: &dyn Fn(u64) -> u64| {
            let mut to = Vec::with_capacity(7);
            let mut tn = Vec::with_capacity(7);
            for round in 0..7 {
                let run = |f: &dyn Fn(u64) -> u64| {
                    let t0 = std::time::Instant::now();
                    let mut acc = 0u64;
                    for i in 0..ITERS as u64 {
                        acc = acc.wrapping_add(f(std::hint::black_box(i)));
                    }
                    std::hint::black_box(acc);
                    t0.elapsed().as_nanos() as f64 / ITERS as f64
                };
                if round % 2 == 0 {
                    to.push(run(f_old));
                    tn.push(run(f_new));
                } else {
                    tn.push(run(f_new));
                    to.push(run(f_old));
                }
            }
            to.sort_by(f64::total_cmp);
            tn.sort_by(f64::total_cmp);
            println!("{name:<24}: orig {:.2} ns vs new {:.2} ns [{:.2}x]", to[3], tn[3], to[3] / tn[3]);
        };
        let o = BuildHasherDefault::<OrigSum>::default();
        let n = BuildHasherDefault::<Sum>::default();
        let b5 = [1u8, 2, 3, 4, 5];
        let b12 = [7u8; 12];
        let b40 = [9u8; 40];
        let u3 = [1u32, 2, 3];
        let u10 = [1u32, 2, 3, 4, 5, 6, 7, 8, 9, 10];
        let u14 = [1u32; 14];
        bench("(u64, u16, i32)", &|i| o.hash_one((i, i as u16, -(i as i32))), &|i| n.hash_one((i, i as u16, -(i as i32))));
        bench("[u32; 3] (12 B)", &|i| o.hash_one((i, u3)), &|i| n.hash_one((i, u3)));
        bench("[u32; 10] (40 B)", &|i| o.hash_one((i, u10)), &|i| n.hash_one((i, u10)));
        bench("[u32; 14] (56 B)", &|i| o.hash_one((i, u14)), &|i| n.hash_one((i, u14)));
        bench("&[u8] 5 B", &|i| o.hash_one((i, &b5[..])), &|i| n.hash_one((i, &b5[..])));
        bench("&[u8] 12 B", &|i| o.hash_one((i, &b12[..])), &|i| n.hash_one((i, &b12[..])));
        bench("&[u8] 40 B", &|i| o.hash_one((i, &b40[..])), &|i| n.hash_one((i, &b40[..])));
    }

    /// How many of 4,096 places 4,096 keys come to, by the low bits: about 63 % of them where the places are as good as thrown.
    fn spread(key: impl Fn(u64) -> u64) -> usize {
        (0..4096).map(|i| key(i) & 4095).collect::<std::collections::HashSet<_>>().len()
    }

    #[test]
    fn keys_a_step_apart_come_to_different_places() {
        for step in [1, 16, 32, 256, 0x1_0000, 0x20_0000] {
            let n = spread(|i| sum(0x1_6800_0000 + i * step));
            assert!(n > 2300, "{n} places for addresses {step} apart");
            let n = spread(|i| sum((0x1_6800_0000 + i * step, 256u32)));
            assert!(n > 2300, "{n} places for pairs {step} apart");
        }
        let mut map = Map::default();
        for i in 0..1000u64 {
            map.insert(Box::<[u32]>::from([i as u32, 7, 9]), i);
        }
        assert!((0..1000u64).all(|i| map.get(&[i as u32, 7, 9][..]) == Some(&i)));
        assert_ne!(sum(&[1u8, 2, 3][..]), sum(&[1u8, 2, 3, 0][..]));
    }
}
