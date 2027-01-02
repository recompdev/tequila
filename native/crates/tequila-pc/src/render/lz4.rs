// SPDX-License-Identifier: GPL-3.0-or-later
//! LZ4 blocks (the public block format) in a small frame, for what the Fast-Stream Cache unpacks with the processor.
//!
//! What is packed is cut into pieces of [`PIECE`] bytes that know nothing of each other. In front of each stand eight bytes: how long it is packed
//! (with [`AS_IS`]: it is not) and a sum of those packed bytes. So a piece is unpacked within a core's own cache, whatever the level's size, and
//! copied from there to memory that is slow to read; several threads can share a large level; and bytes the drive got wrong are noticed before
//! anybody sees them.
//!
//! Compressed texture blocks seldom repeat as a whole, but what stands at the same place in each is alike: end colours with end colours, indices with
//! indices. So a piece is packed in the [`Order`] of its bytes that a look at its beginning finds best.

use std::arch::x86_64::*;
use std::ptr;

/// Bytes of a piece, unpacked.
pub(crate) const PIECE: usize = 256 << 10;
const HEAD: usize = 8;
const AS_IS: u32 = 1 << 31;
/// The [`Order`] stands here.
const ORDER: u32 = 29;
const LENGTH: u32 = (1 << ORDER) - 1;
/// How much of a piece is looked at to choose its order.
const LOOK: usize = 16 << 10;

/// How the bytes of a piece stand before they are packed. What is behind the last whole block stays where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
enum Order {
    Plain = 0,
    /// Of every 8 bytes the first four, then of every 8 the other four: BC1's colours and indices.
    Halves = 1,
    /// Of every 16 bytes the first, then of every 16 the second, and so on.
    Planes = 2,
}

impl Order {
    const ALL: [Order; 3] = [Order::Plain, Order::Halves, Order::Planes];

    fn sorted(self, raw: &[u8], out: &mut Vec<u8>) {
        let (step, wide) = match self {
            Order::Plain => (16, 16),
            Order::Halves => (8, 4),
            Order::Planes => (16, 1),
        };
        out.clear();
        let whole = raw.len() / 16 * 16;
        for from in (0..step).step_by(wide) {
            raw[..whole].chunks_exact(step).for_each(|block| out.extend_from_slice(&block[from..from + wide]));
        }
        out.extend_from_slice(&raw[whole..]);
    }

    /// Writes the bytes of `from` to where they belong, 16 at a time and in order.
    ///
    /// # Safety
    /// `to` can be written to for as many bytes as `from` has, and is no part of it.
    unsafe fn restore(self, from: &[u8], to: *mut u8) {
        let whole = from.len() / 16 * 16;
        // SAFETY: of `whole` bytes every 8 (16) are read from each half (plane), which are as long together, and `whole` are written.
        unsafe {
            match self {
                Order::Plain => return ptr::copy_nonoverlapping(from.as_ptr(), to, from.len()),
                Order::Halves => {
                    let (a, b) = (from.as_ptr(), from.as_ptr().add(whole / 2));
                    for n in (0..whole / 2).step_by(8) {
                        let (a, b) = (_mm_loadl_epi64(a.add(n).cast()), _mm_loadl_epi64(b.add(n).cast()));
                        _mm_storeu_si128(to.add(n * 2).cast(), _mm_unpacklo_epi32(a, b));
                    }
                }
                Order::Planes => {
                    let plane = whole / 16;
                    let wide = plane / 16 * 16;
                    for n in (0..wide).step_by(16) {
                        let mut v: [__m128i; 16] = std::array::from_fn(|i| _mm_loadu_si128(from.as_ptr().add(i * plane + n).cast()));
                        // (Each time the first and the ninth, the second and the tenth ... are laid into each other. After four times it is turned.)
                        for _ in 0..4 {
                            let w = v;
                            for i in 0..8 {
                                v[i * 2] = _mm_unpacklo_epi8(w[i], w[i + 8]);
                                v[i * 2 + 1] = _mm_unpackhi_epi8(w[i], w[i + 8]);
                            }
                        }
                        for (i, v) in v.into_iter().enumerate() {
                            _mm_storeu_si128(to.add((n + i) * 16).cast(), v);
                        }
                    }
                    for n in wide..plane {
                        for i in 0..16 {
                            *to.add(n * 16 + i) = from[i * plane + n];
                        }
                    }
                }
            }
            ptr::copy_nonoverlapping(from.as_ptr().add(whole), to.add(whole), from.len() - whole);
        }
    }
}

const SHORTEST: usize = 4;
const FARTHEST: usize = 65535;
/// The format's rules for the end: the last match begins so far from it, and so many bytes are literals.
const LAST_MATCH: usize = 12;
const LAST_LITERALS: usize = 5;
const HASH_BITS: u32 = 15;
const NONE: u32 = u32::MAX;

/// The bytes are not what [`Packer::pack`] made for so many.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Damaged;

/// How hard to look for what was there before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Effort {
    /// One look for each place: for what is packed during play.
    Quick,
    /// So many looks at the most, and one place on before a match is taken.
    Thorough(u32),
}

/// Packs, with the memory it needs for that.
pub(crate) struct Packer {
    heads: Vec<u32>,
    before: Vec<u16>,
    sorted: Vec<u8>,
}

impl Default for Packer {
    fn default() -> Packer {
        Packer { heads: vec![NONE; 1 << HASH_BITS], before: Vec::new(), sorted: Vec::new() }
    }
}

impl Packer {
    pub(crate) fn pack(&mut self, raw: &[u8], effort: Effort) -> Vec<u8> {
        let mut out = Vec::with_capacity(raw.len() / 2 + 64);
        let mut sorted = std::mem::take(&mut self.sorted);
        for piece in raw.chunks(PIECE) {
            let order = self.order(piece, &mut sorted);
            let head = out.len();
            out.extend_from_slice(&[0; HEAD]);
            order.sorted(piece, &mut sorted);
            match effort {
                Effort::Quick => self.quick(&sorted, &mut out),
                Effort::Thorough(looks) => self.thorough(&sorted, looks, &mut out),
            }
            let mut mark = (order as u32) << ORDER;
            // (What saves next to nothing is not worth unpacking.)
            if out.len() - head - HEAD + piece.len() / 64 >= piece.len() {
                out.truncate(head + HEAD);
                out.extend_from_slice(piece);
                mark = AS_IS;
            }
            let (packed, sum) = (out.len() - head - HEAD, sum(&out[head + HEAD..]));
            out[head..head + 4].copy_from_slice(&(packed as u32 | mark).to_le_bytes());
            out[head + 4..head + HEAD].copy_from_slice(&sum.to_le_bytes());
        }
        self.sorted = sorted;
        out
    }

    /// The order in which the beginning of a piece packs best. (Another than its own has to be worth the sorting.)
    fn order(&mut self, piece: &[u8], sorted: &mut Vec<u8>) -> Order {
        // (From the middle: textures often begin with an edge that is all the same.)
        let from = (piece.len().saturating_sub(LOOK) / 2) & !15;
        let look = &piece[from..piece.len().min(from + LOOK)];
        let mut out = Vec::with_capacity(LOOK + 1024);
        let mut best = (usize::MAX, Order::Plain);
        for order in Order::ALL {
            order.sorted(look, sorted);
            out.clear();
            self.quick(sorted, &mut out);
            let len = out.len() + if order == Order::Plain { 0 } else { look.len() / 64 };
            if len < best.0 {
                best = (len, order);
            }
        }
        best.1
    }

    fn quick(&mut self, raw: &[u8], out: &mut Vec<u8>) {
        self.heads.fill(NONE);
        let Some(last) = raw.len().checked_sub(LAST_MATCH) else { return literals(raw, out) };
        let end = raw.len() - LAST_LITERALS;
        let (mut from, mut at, mut misses) = (0, 0, 0usize);
        while at <= last {
            let slot = &mut self.heads[hash(raw, at)];
            let seen = std::mem::replace(slot, at as u32) as usize;
            if seen >= at || at - seen > FARTHEST || four(raw, seen) != four(raw, at) {
                misses += 1;
                at += 1 + (misses >> 6);
                continue;
            }
            misses = 0;
            let (mut start, mut seen) = (at, seen);
            while start > from && seen > 0 && raw[start - 1] == raw[seen - 1] {
                (start, seen) = (start - 1, seen - 1);
            }
            let len = alike(raw, seen, start, end);
            sequence(&raw[from..start], start - seen, len, out);
            at = start + len;
            from = at;
            if at - 2 <= last {
                let slot = hash(raw, at - 2);
                self.heads[slot] = (at - 2) as u32;
            }
        }
        literals(&raw[from..], out);
    }

    fn thorough(&mut self, raw: &[u8], looks: u32, out: &mut Vec<u8>) {
        self.heads.fill(NONE);
        self.before.resize(PIECE, 0);
        let Some(last) = raw.len().checked_sub(LAST_MATCH) else { return literals(raw, out) };
        let end = raw.len() - LAST_LITERALS;
        let (mut from, mut at, mut noted) = (0, 0, 0);
        while at <= last {
            let Some(mut found) = self.longest(raw, at, end, looks, SHORTEST - 1, &mut noted) else {
                at += 1;
                continue;
            };
            while at < last && let Some(better) = self.longest(raw, at + 1, end, looks, found.1, &mut noted) {
                found = better;
                at += 1;
            }
            let (mut seen, mut len) = found;
            let mut start = at;
            while start > from && seen > 0 && raw[start - 1] == raw[seen - 1] {
                (start, seen, len) = (start - 1, seen - 1, len + 1);
            }
            sequence(&raw[from..start], start - seen, len, out);
            at = start + len;
            from = at;
        }
        literals(&raw[from..], out);
    }

    /// The longest match of what is at `at` (where it was before, how long it is) that is longer than `than`. Notes every place up to there.
    fn longest(&mut self, raw: &[u8], at: usize, end: usize, looks: u32, than: usize, noted: &mut usize) -> Option<(usize, usize)> {
        while *noted <= at {
            let slot = &mut self.heads[hash4(raw, *noted)];
            let back = (*noted).checked_sub(*slot as usize).filter(|&back| back <= FARTHEST).unwrap_or(0);
            self.before[*noted] = back as u16;
            *slot = *noted as u32;
            *noted += 1;
        }
        let (mut best, mut seen) = ((0, than), at);
        for _ in 0..looks {
            let back = self.before[seen] as usize;
            if back == 0 || at - (seen - back) > FARTHEST {
                break;
            }
            seen -= back;
            if at + best.1 < end && raw[seen + best.1] == raw[at + best.1] && four(raw, seen) == four(raw, at) {
                let len = alike(raw, seen, at, end);
                if len > best.1 {
                    best = (seen, len);
                }
            }
        }
        (best.1 > than).then_some(best)
    }
}

fn four(raw: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(raw[at..at + 4].try_into().unwrap_or_default())
}

fn eight(raw: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(raw[at..at + 8].try_into().unwrap_or_default())
}

/// Of five bytes: four are seldom worth it where nothing looks twice.
fn hash(raw: &[u8], at: usize) -> usize {
    ((eight(raw, at) << 24).wrapping_mul(0x9E37_79B1_85EB_CA87) >> (64 - HASH_BITS)) as usize
}

fn hash4(raw: &[u8], at: usize) -> usize {
    (four(raw, at).wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
}

/// How many bytes from `a` and from `b` on are the same, up to `end`.
fn alike(raw: &[u8], a: usize, b: usize, end: usize) -> usize {
    let mut n = 0;
    while b + n + 8 <= end {
        let differ = eight(raw, a + n) ^ eight(raw, b + n);
        if differ != 0 {
            return n + (differ.trailing_zeros() / 8) as usize;
        }
        n += 8;
    }
    while b + n < end && raw[a + n] == raw[b + n] {
        n += 1;
    }
    n
}

fn more(mut n: usize, out: &mut Vec<u8>) {
    while n >= 255 {
        out.push(255);
        n -= 255;
    }
    out.push(n as u8);
}

fn sequence(literals: &[u8], back: usize, len: usize, out: &mut Vec<u8>) {
    let (l, m) = (literals.len(), len - SHORTEST);
    out.push((l.min(15) << 4 | m.min(15)) as u8);
    if l >= 15 {
        more(l - 15, out);
    }
    out.extend_from_slice(literals);
    out.extend_from_slice(&(back as u16).to_le_bytes());
    if m >= 15 {
        more(m - 15, out);
    }
}

fn literals(rest: &[u8], out: &mut Vec<u8>) {
    out.push((rest.len().min(15) << 4) as u8);
    if rest.len() >= 15 {
        more(rest.len() - 15, out);
    }
    out.extend_from_slice(rest);
}

/// Of the packed bytes, 32 at a time: to notice a drive's faults, not somebody's forgery.
fn sum(bytes: &[u8]) -> u32 {
    const BY: [u64; 4] = [0x9E37_79B1_85EB_CA87, 0xC2B2_AE3D_27D4_EB4F, 0x1656_67B1_9E37_79F9, 0x27D4_EB2F_1656_67C5];
    let mut lanes = BY;
    let mut all = bytes.chunks_exact(32);
    for part in &mut all {
        for (i, (lane, by)) in lanes.iter_mut().zip(BY).enumerate() {
            *lane = (*lane ^ eight(part, i * 8)).wrapping_mul(by).rotate_left(29);
        }
    }
    let mut sum = bytes.len() as u64;
    for &b in all.remainder() {
        sum = (sum ^ u64::from(b)).wrapping_mul(BY[0]).rotate_left(23);
    }
    for lane in lanes {
        sum = (sum ^ lane).wrapping_mul(BY[1]);
        sum ^= sum >> 32;
    }
    sum as u32
}

/// A piece of a frame: its packed bytes, and where its own belong.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Piece<'a> {
    packed: &'a [u8],
    mark: u32,
    sum: u32,
    pub(crate) at: usize,
    pub(crate) len: usize,
}

/// The pieces of a frame of `len` bytes unpacked. Nothing but what stands before each is looked at.
pub(crate) fn pieces(mut packed: &[u8], len: usize) -> Result<Vec<Piece<'_>>, Damaged> {
    let mut all = Vec::with_capacity(len.div_ceil(PIECE));
    let mut at = 0;
    while at < len {
        let (head, rest) = packed.split_at_checked(HEAD).ok_or(Damaged)?;
        let mark = four(head, 0);
        let (piece, rest) = rest.split_at_checked((mark & LENGTH) as usize).ok_or(Damaged)?;
        let one = Piece { packed: piece, mark: mark & !LENGTH, sum: four(head, 4), at, len: PIECE.min(len - at) };
        at += one.len;
        all.push(one);
        packed = rest;
    }
    if packed.is_empty() { Ok(all) } else { Err(Damaged) }
}

impl Piece<'_> {
    /// Unpacks it to memory that is only written to, from its beginning to its end: the card's upload memory is far too slow to unpack in, which
    /// reads what it wrote. `room`: kept from one call to the next. Nothing is written of a piece that is damaged.
    ///
    /// # Safety
    /// `to` can be written to for `self.len` bytes, by nobody else during the call.
    pub(crate) unsafe fn unpack(&self, to: *mut u8, room: &mut Vec<u8>) -> Result<(), Damaged> {
        if sum(self.packed) != self.sum {
            return Err(Damaged);
        }
        let order = Order::ALL.into_iter().find(|&o| (o as u32) << ORDER == self.mark);
        let (from, order) = match order {
            None if self.mark == AS_IS && self.packed.len() == self.len => (self.packed, Order::Plain),
            None => return Err(Damaged),
            Some(order) => {
                room.resize(PIECE, 0);
                let room = &mut room[..self.len];
                block(self.packed, room)?;
                (&*room, order)
            }
        };
        // SAFETY: as the caller says; `from` has `self.len` bytes and is no part of `to`.
        unsafe { order.restore(from, to) };
        Ok(())
    }
}

/// Unpacks what [`Packer::pack`] made of `out.len()` bytes. After an error `out` holds anything.
pub(crate) fn unpack(packed: &[u8], out: &mut [u8]) -> Result<(), Damaged> {
    let mut room = Vec::new();
    for piece in pieces(packed, out.len())? {
        // SAFETY: the piece's own part of `out`.
        unsafe { piece.unpack(out[piece.at..piece.at + piece.len].as_mut_ptr(), &mut room) }?;
    }
    Ok(())
}

/// One LZ4 block that fills `out` exactly. Whatever the bytes are, nothing outside of the two slices is touched.
fn block(src: &[u8], out: &mut [u8]) -> Result<(), Damaged> {
    /// Copies go by this, as long as both sides have as much left behind them.
    const WIDE: usize = 32;
    let (mut s, mut d) = (0usize, 0usize);
    let (sn, dn) = (src.len(), out.len());
    let (sp, dp) = (src.as_ptr(), out.as_mut_ptr());
    let long = |s: &mut usize| {
        let mut n = 0usize;
        loop {
            let b = *src.get(*s).ok_or(Damaged)?;
            *s += 1;
            n += usize::from(b);
            if b != 255 {
                return Ok(n);
            }
        }
    };
    loop {
        let token = *src.get(s).ok_or(Damaged)?;
        s += 1;
        let mut lits = usize::from(token >> 4);
        if lits == 15 {
            lits += long(&mut s)?;
        }
        if lits > sn - s || lits > dn - d {
            return Err(Damaged);
        }
        // SAFETY: both sides have `lits` bytes left (above). The wide copies write and read whole parts of `WIDE` that begin within those, so at
        // most `WIDE - 1` bytes past them, which are there as well.
        unsafe {
            if sn - s >= lits + WIDE && dn - d >= lits + WIDE {
                // (Most are short: one copy, and no guess of how many.)
                ptr::copy_nonoverlapping(sp.add(s), dp.add(d), WIDE);
                let mut n = WIDE;
                while n < lits {
                    ptr::copy_nonoverlapping(sp.add(s + n), dp.add(d + n), WIDE);
                    n += WIDE;
                }
            } else {
                ptr::copy_nonoverlapping(sp.add(s), dp.add(d), lits);
            }
        }
        (s, d) = (s + lits, d + lits);
        if s == sn {
            // (The last sequence has literals only.)
            return if d == dn { Ok(()) } else { Err(Damaged) };
        }
        let &[a, b] = src.get(s..s + 2).and_then(|two| two.first_chunk()).ok_or(Damaged)?;
        s += 2;
        let back = usize::from(u16::from_le_bytes([a, b]));
        let mut len = usize::from(token & 15);
        if len == 15 {
            len += long(&mut s)?;
        }
        len += SHORTEST;
        if back == 0 || back > d || len > dn - d {
            return Err(Damaged);
        }
        // SAFETY: the match lies within what is written (`back <= d`) and its copy within `out`. Copies of 16 (8) bytes are made only where the
        // distance is no shorter, in order, so each reads what is written already. They end at most `WIDE` bytes past the match, which are there.
        unsafe {
            let to = dp.add(d);
            let from = to.sub(back);
            if dn - d < len + WIDE {
                for n in 0..len {
                    *to.add(n) = *from.add(n);
                }
            } else if back >= 16 {
                ptr::copy_nonoverlapping(from, to, 16);
                ptr::copy_nonoverlapping(from.add(16), to.add(16), 16);
                let mut n = WIDE;
                while n < len {
                    ptr::copy_nonoverlapping(from.add(n), to.add(n), 16);
                    n += 16;
                }
            } else {
                // (A shorter distance: after eight bytes the same is there again a few times as far back.)
                let (mut n, mut far) = (0, back);
                if back < 8 {
                    while n < 8 {
                        *to.add(n) = *from.add(n);
                        n += 1;
                    }
                    far = 8usize.next_multiple_of(back);
                }
                while n < WIDE {
                    ptr::copy_nonoverlapping(to.add(n).sub(far), to.add(n), 8);
                    n += 8;
                }
                while n < len {
                    ptr::copy_nonoverlapping(to.add(n).sub(far), to.add(n), 8);
                    n += 8;
                }
            }
        }
        d += len;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn random(seed: u64) -> impl FnMut() -> u64 {
        let mut x = seed | 1;
        move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        }
    }

    /// Bytes as textures have them: some new, some from before, some all the same.
    fn mixed(len: usize, seed: u64) -> Vec<u8> {
        let (mut next, mut out) = (random(seed), Vec::with_capacity(len + 512));
        while out.len() < len {
            let n = 1 + next() as usize % 300;
            match next() % 4 {
                0 => out.extend((0..n).map(|_| next() as u8)),
                1 => out.extend(std::iter::repeat_n(next() as u8, n)),
                _ if out.is_empty() => {}
                _ => {
                    let back = 1 + next() as usize % out.len().min(70_000);
                    (0..n).for_each(|_| out.push(out[out.len() - back]));
                }
            }
        }
        out.truncate(len);
        out
    }

    const EFFORTS: [Effort; 3] = [Effort::Quick, Effort::Thorough(1), Effort::Thorough(32)];

    #[test]
    fn everything_comes_back() {
        for effort in EFFORTS {
            let mut packer = Packer::default();
            for len in (0..80).chain([255, 256, 270, 4096, 65_535, 65_536, PIECE - 1, PIECE, PIECE + 1, PIECE * 2 + 77]) {
                for (n, raw) in [mixed(len, len as u64 + 7), vec![9; len], (0..len).map(|i| (i % 7) as u8).collect()].iter().enumerate() {
                    let packed = packer.pack(raw, effort);
                    let mut out = vec![0xAA; len];
                    assert_eq!(unpack(&packed, &mut out), Ok(()), "{effort:?} {len} {n}");
                    assert!(out == *raw, "{effort:?} {len} {n}");
                    assert!(packed.len() <= len + HEAD * len.div_ceil(PIECE), "never longer than the bytes and what stands before them");
                }
            }
        }
    }

    /// Each order by itself, with and without bytes behind the last whole block, and nothing written past the end.
    #[test]
    fn every_order_is_turned_back() {
        for len in (0..600).chain([4096, 65_537, PIECE - 3, PIECE]) {
            let raw = mixed(len, len as u64 + 1);
            for order in Order::ALL {
                let (mut sorted, mut out) = (Vec::new(), vec![0x55; len + 32]);
                order.sorted(&raw, &mut sorted);
                // SAFETY: `len` bytes, with more behind them.
                unsafe { order.restore(&sorted, out.as_mut_ptr()) };
                assert!(out[..len] == raw[..] && out[len..].iter().all(|&b| b == 0x55), "{order:?} {len}");
            }
        }
    }

    /// Blocks as BC1 and BC7 have them: what is alike stands at the same place in each, and the order that helps is found.
    #[test]
    fn the_order_is_chosen_by_what_is_in_it() {
        let mut next = random(5);
        let halves: Vec<u8> = (0..8192).flat_map(|n| { let i = next() as u32; [7, 7, 9, (n / 64) as u8].into_iter().chain(i.to_le_bytes()) }).collect();
        let planes: Vec<u8> = (0..4096).flat_map(|_| { let mut b = next().to_le_bytes().repeat(2); (0..16).step_by(2).for_each(|i| b[i] = i as u8); b }).collect();
        let mut packer = Packer::default();
        assert_eq!(packer.order(&halves, &mut Vec::new()), Order::Halves);
        assert_eq!(packer.order(&planes, &mut Vec::new()), Order::Planes);
        assert_eq!(packer.order(&[1; 5000], &mut Vec::new()), Order::Plain);
    }

    /// Streams written out by hand from the format's description, and the format's rules for the end of our own.
    #[test]
    fn blocks_are_those_of_the_format() {
        let mut out = [0; 17];
        assert_eq!(block(&[0x35, b'a', b'b', b'c', 3, 0, 0x50, b'1', b'2', b'3', b'4', b'5'], &mut out), Ok(()));
        assert_eq!(&out, b"abcabcabcabc12345");
        let mut long = vec![0xF0, 255, 3];
        long.extend([7; 273]);
        let mut out = [0; 273];
        assert_eq!(block(&long, &mut out), Ok(()));
        assert_eq!(out, [7; 273]);
        for effort in EFFORTS {
            let packed = Packer::default().pack(&[1; 1000], effort);
            assert_eq!(&packed[packed.len() - LAST_LITERALS..], [1; LAST_LITERALS], "the last bytes are literals");
            assert_eq!(packed[packed.len() - LAST_LITERALS - 1], (LAST_LITERALS as u8) << 4);
        }
    }

    #[test]
    fn damage_is_noticed_and_never_followed() {
        let raw = mixed(PIECE + 5000, 3);
        let packed = Packer::default().pack(&raw, Effort::Quick);
        let mut out = vec![0; raw.len()];
        let mut next = random(11);
        for _ in 0..200 {
            let mut bad = packed.clone();
            let at = next() as usize % bad.len();
            bad[at] ^= 1 << (next() % 8);
            assert_eq!(unpack(&bad, &mut out), Err(Damaged), "byte {at}");
        }
        for len in [0, 1, HEAD, packed.len() / 2, packed.len() - 1] {
            assert_eq!(unpack(&packed[..len], &mut out), Err(Damaged));
        }
        assert_eq!(unpack(&packed, &mut out[1..]), Err(Damaged));
        assert_eq!(unpack(&[&packed[..], &[0]].concat(), &mut out), Err(Damaged));
        // Without the sum's help: blocks of anything stay within their memory (with bytes around it that must not change).
        for n in 0..20_000 {
            let src: Vec<u8> = if n % 2 == 0 {
                (0..next() % 200).map(|_| next() as u8).collect()
            } else {
                let mut some = Vec::new();
                Packer::default().quick(&raw[..400], &mut some);
                let at = next() as usize % some.len();
                some[at] = next() as u8;
                some
            };
            let mut around = [0xEE; 500];
            let _ = block(&src, &mut around[50..450]);
            assert!(around[..50].iter().chain(&around[450..]).all(|&b| b == 0xEE), "{n}");
        }
    }
}
