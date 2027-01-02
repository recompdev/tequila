//! Non-cryptographic resource identifiers adapted from joe85/vehicle-workshop,
//! crates/rageconv/src/hashes.rs, copyright 2026 Joe Jungmann (0BSD).

pub fn joaat_bytes(s: &[u8]) -> u32 {
    joaat_bytes_seeded(s, 0)
}

/// Continue a name hash from the accumulator of a shared path prefix.
pub fn joaat_bytes_seeded(s: &[u8], mut h: u32) -> u32 {
    for &b in s {
        h = h.wrapping_add(b as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// joaat(name) with Python's default lower=True.
pub fn joaat(s: &str) -> u32 {
    joaat_bytes(s.to_ascii_lowercase().as_bytes())
}

const C1: u64 = 0x87C3_7B91_1142_53D5;
const C2: u64 = 0x4CF5_AD43_2745_937F;

fn fmix(mut k: u64) -> u64 {
    k ^= k >> 33;
    k = k.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    k ^= k >> 33;
    k = k.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    k ^ (k >> 33)
}

fn le(b: &[u8]) -> u64 {
    let mut v = 0u64;
    for (i, &x) in b.iter().enumerate() {
        v |= (x as u64) << (8 * i);
    }
    v
}

fn murmur3_x64_128(data: &[u8], seed: u64, low_byte_length: bool) -> (u64, u64) {
    let (mut h1, mut h2) = (seed, seed);
    let n = data.len();
    let nblocks = n / 16;
    for i in 0..nblocks {
        let mut k1 = le(&data[16 * i..16 * i + 8]);
        let mut k2 = le(&data[16 * i + 8..16 * i + 16]);
        k1 = k1.wrapping_mul(C1).rotate_left(31).wrapping_mul(C2);
        h1 ^= k1;
        h1 = h1
            .rotate_left(27)
            .wrapping_add(h2)
            .wrapping_mul(5)
            .wrapping_add(0x52DC_E729);
        k2 = k2.wrapping_mul(C2).rotate_left(33).wrapping_mul(C1);
        h2 ^= k2;
        h2 = h2
            .rotate_left(31)
            .wrapping_add(h1)
            .wrapping_mul(5)
            .wrapping_add(0x3849_5AB5);
    }
    let tail = &data[16 * nblocks..];
    if tail.len() > 8 {
        let k2 = le(&tail[8..])
            .wrapping_mul(C2)
            .rotate_left(33)
            .wrapping_mul(C1);
        h2 ^= k2;
    }
    if !tail.is_empty() {
        let k1 = le(&tail[..tail.len().min(8)])
            .wrapping_mul(C1)
            .rotate_left(31)
            .wrapping_mul(C2);
        h1 ^= k1;
    }
    let ln = if low_byte_length {
        (n & 0xFF) as u64
    } else {
        n as u64
    };
    h1 ^= ln;
    h2 ^= ln;
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    h1 = fmix(h1);
    h2 = fmix(h2);
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    (h1, h2)
}

/// GTA VI RPF9 / TTDB 64-bit name hash (textures/namehash.py name_hash).
pub fn fragment(name: &str) -> u64 {
    let t = name.replace('\\', "/").to_ascii_lowercase();
    murmur3_x64_128(t.as_bytes(), 0, true).0
}
