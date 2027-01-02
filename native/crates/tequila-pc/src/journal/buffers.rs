//! The engine's buffers: geometry and everything else that is no picture. What they are for, how they grow, and when each was last used.
//!
//! The engine says of each what it may be bound as. Which bytes the card really uses is heard in the frames that are watched
//! ([`crate::render::lives`], one a second at the most). Not heard: a program that takes the number of a view out of the game's own data. The engine finds
//! a good part of its geometry that way, and skinning writes so, thus "unused" here is "nobody heard of a use", and no more. Whether there are such views of
//! a large one at all is told beside it ([`by_number`]).
//!
//! Several buffers can show the same bytes. Here such are one *piece*, so that no byte counts twice.
use std::collections::HashMap;
use std::time::{Duration, Instant};

use tequila_journal::kinds::{BufferKind, BufferUse, ByNumber, LargeBuffer};
use tequila_journal::{UNKNOWN, note, wants};

use crate::render::lives::{Bytes, For};
use crate::render::recorder::Renderer;
use crate::system::memory;

/// For the file: what a piece is for, by what the engine lets it be bound as.
pub(super) const GROUPS: [&str; 6] = ["vertices", "indices", "written by programs", "constants", "read by programs", "nothing is said"];
/// The same for what bytes are used for, in the order of [`For`].
pub(super) const USES: [&str; 8] =
    ["vertices", "indices", "building structures for rays", "programs that read", "programs that can write", "constants", "copies", "arguments of the card's"];
/// Each of so many bytes is told of by itself, and how much of it was ever used, in parts of this size.
const LARGE: u64 = 4 << 20;
const PART: u64 = 64 << 10;
/// From so many bytes on a piece belongs to a class of size.
const CLASSES: [u64; 5] = [0, 64 << 10, 256 << 10, 1 << 20, LARGE];
/// How long nobody heard of a use.
const UNUSED: [Duration; 3] = [Duration::from_secs(10), Duration::from_secs(60), Duration::from_secs(180)];
const NOW_AND_THEN: Duration = Duration::from_secs(20);
/// A view of more than so many pieces names a whole stretch of memory: it says nothing of any of them.
const WIDE: usize = 64;

/// The group of what the engine says ([`Buffers::each`](crate::render::buffers::Buffers::each)).
pub(super) fn group(what: u64) -> usize {
    [1, 2, 0x80, 4, 8].iter().position(|bit| what & bit != 0).unwrap_or(GROUPS.len() - 1)
}

struct Piece {
    /// The first of its bytes that no piece before it has, and its end.
    from: u64,
    to: u64,
    /// The buffer it was made for.
    buffer: (u64, u64),
    shown: bool,
    /// It lies where the processor has no memory: the card's programs write it.
    alone: bool,
    what: u64,
    since: Instant,
    used: Option<Instant>,
    uses: u64,
    program: u64,
    /// Which parts of a large one were ever used, a bit for each.
    parts: Vec<u64>,
}

impl Piece {
    fn bytes(&self) -> u64 {
        self.to - self.from
    }

    fn unused(&self, now: Instant) -> Duration {
        now - self.used.unwrap_or(self.since)
    }

    /// Bytes from `from` to `to`, which touch it, are used.
    fn mark(&mut self, of: &Bytes, from: u64, to: u64, now: Instant) {
        self.used = Some(now);
        self.uses |= 1 << of.what as u64;
        if of.program != 0 {
            self.program = of.program;
        }
        for part in (from.max(self.from) - self.from) / PART..(to.min(self.to) - self.from).div_ceil(PART) {
            if let Some(word) = self.parts.get_mut(part as usize / 64) {
                *word |= 1 << (part % 64);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Before {
    /// In the order of their addresses, none over another.
    pieces: Vec<Piece>,
    /// For each group: how many came and their bytes, how many went and theirs.
    flow: [[u64; 4]; GROUPS.len()],
    looked: bool,
    told: Option<Instant>,
}

/// A buffer as the engine has it.
#[derive(Clone, Copy)]
struct There {
    at: u64,
    len: u64,
    shown: bool,
    what: u64,
}

pub(super) fn asks() -> bool {
    wants::<BufferUse>()
}

/// All buffers anew. (Takes its time: every few seconds.)
pub(super) fn look(renderer: &Renderer, before: &mut Before, now: Instant) {
    let mut there = Vec::new();
    renderer.buffers.each(|at, len, shown, what| there.push(There { at, len, shown, what }));
    let mut large: Vec<(u64, u64)> = there.iter().filter(|b| b.len >= LARGE).map(|b| (b.at, b.len)).collect();
    large.sort_unstable();
    large.dedup_by_key(|b| b.0);
    note!(Buffers { buffers: there.len() as u64, bytes: there.iter().map(|b| b.len).sum(), large: large.len() as u64, large_bytes: large.iter().map(|b| b.1).sum() });
    let [structures, bytes, beside, small, bare, dealt] = renderer.rays.structures();
    note!(RayStructures { structures, bytes, beside, small, bare, dealt });
    if !asks() && !wants::<LargeBuffer>() {
        return;
    }
    before.pieces(there, memory::in_pool, now);
    before.groups(now);
    if before.told.is_none_or(|then| now - then >= NOW_AND_THEN) {
        before.told = Some(now);
        before.tell(now);
        if wants::<ByNumber>() {
            let large: Vec<_> = before.pieces.iter().filter(|p| p.bytes() >= LARGE).map(|p| p.buffer).collect();
            by_number(&large, &renderer.space.addresses(), |each| renderer.views.of_bytes_by_number(each));
        }
    }
}

/// One of the card's addresses in the title's.
fn title(addresses: &[(u64, u64, u64)], card: u64) -> Option<u64> {
    let (va, len, at) = addresses[..addresses.partition_point(|a| a.0 <= card)].last()?;
    (card - va < *len).then(|| at.wrapping_add(card - va))
}

/// How many views show each of these buffers (address, bytes; in order): those that only read, those that can write, and the number of one.
fn views_of(all: &[(u64, u64)], addresses: &[(u64, u64, u64)], views: impl FnOnce(&mut dyn FnMut(u32, u64, u64, bool))) -> Vec<(u64, u64, u64)> {
    let mut of = vec![(0, 0, UNKNOWN); all.len()];
    views(&mut |number, card, len, write| {
        let Some(from) = title(addresses, card) else { return };
        let to = from.saturating_add(len);
        for n in (0..all.partition_point(|b| b.0 < to)).rev().take_while(|&n| all[n].0 + all[n].1 > from) {
            let (read, writes, one) = &mut of[n];
            if (write && *writes == 0) || *one == UNKNOWN {
                *one = number.into();
            }
            *if write { writes } else { read } += 1;
        }
    });
    of
}

fn by_number(all: &[(u64, u64)], addresses: &[(u64, u64, u64)], views: impl FnOnce(&mut dyn FnMut(u32, u64, u64, bool))) {
    for (&(buffer, bytes), (read, write, view)) in all.iter().zip(views_of(all, addresses, views)) {
        note!(ByNumber { buffer, bytes, read, write, view });
    }
}

/// What a whole frame used. `addresses`: see [`Space::addresses`](crate::render::space::Space::addresses).
pub(super) fn used(before: &mut Before, addresses: &[(u64, u64, u64)], bytes: &[Vec<Bytes>], now: Instant) {
    for (what, [ranges, pieces, bytes, wide]) in before.used(addresses, bytes, now).into_iter().enumerate().filter(|(_, sum)| sum[0] > 0) {
        note!(BufferUse { what: what as u64, ranges, pieces, bytes, wide });
    }
}

impl Before {
    fn pieces(&mut self, mut there: Vec<There>, alone: impl Fn(u64) -> bool, now: Instant) {
        there.retain(|b| b.at != 0 && b.len != 0);
        there.sort_unstable_by_key(|b| (b.at, std::cmp::Reverse(b.len)));
        let mut known: HashMap<(u64, u64), Piece> = self.pieces.drain(..).map(|p| (p.buffer, p)).collect();
        let mut all: Vec<Piece> = Vec::with_capacity(known.len());
        for b in there {
            let (from, to) = (all.last().map_or(b.at, |p| p.to.max(b.at)), b.at + b.len);
            if to <= from {
                // (Inside of the one before: what that is for, it is for too.)
                if let Some(p) = all.last_mut() {
                    p.what |= b.what & 0xffff;
                }
                continue;
            }
            let piece = known.remove(&(b.at, b.len)).map(|p| Piece { from, to, shown: b.shown, what: b.what, ..p });
            all.push(piece.unwrap_or_else(|| {
                let parts = if to - from >= LARGE { vec![0; (to - from).div_ceil(PART).div_ceil(64) as usize] } else { Vec::new() };
                Piece { from, to, buffer: (b.at, b.len), shown: b.shown, alone: alone(b.at), what: b.what, since: now, used: None, uses: 0, program: 0, parts }
            }));
        }
        self.pieces = all;
        // (What was there at the first look did not come.)
        for p in self.pieces.iter().filter(|p| p.since == now) {
            if self.looked {
                let flow = &mut self.flow[group(p.what)];
                (flow[0], flow[1]) = (flow[0] + 1, flow[1] + p.bytes());
            }
            if p.bytes() >= LARGE {
                note!(LargeBuffer { buffer: p.buffer.0, bytes: p.bytes(), there: 1, lived: 0 });
            }
        }
        for p in known.values() {
            let flow = &mut self.flow[group(p.what)];
            (flow[2], flow[3]) = (flow[2] + 1, flow[3] + p.bytes());
            if p.bytes() >= LARGE {
                note!(LargeBuffer { buffer: p.buffer.0, bytes: p.bytes(), there: 0, lived: (now - p.since).as_nanos() as u64 });
            }
        }
        self.looked = true;
    }

    /// The pieces that have a byte from `from` to `to`.
    fn within(&self, from: u64, to: u64) -> std::ops::Range<usize> {
        self.pieces.partition_point(|p| p.to <= from)..self.pieces.partition_point(|p| p.from < to)
    }

    /// Marks what is used. For each use: how many stretches of bytes, the pieces they are in, their bytes, each once, and how many were too wide.
    fn used(&mut self, addresses: &[(u64, u64, u64)], bytes: &[Vec<Bytes>], now: Instant) -> [[u64; 4]; USES.len()] {
        let title = |b: &Bytes| if b.card { title(addresses, b.at) } else { Some(b.at) };
        let mut all: Vec<(For, u64, u64, u64)> = bytes.iter().flatten().filter_map(|b| Some((b.what, title(b)?, b.len, b.program))).collect();
        all.sort_unstable();
        all.dedup();
        let mut sums = [[0; 4]; USES.len()];
        // (In the order of their addresses for each use: how far that use has come, and the last piece that counted.)
        let mut come: Option<(For, u64, usize)> = None;
        for (what, at, len, program) in all {
            let sum = &mut sums[what as usize];
            let to = at.saturating_add(len);
            let own = self.within(at, to);
            sum[0] += 1;
            if own.len() > WIDE {
                sum[3] += 1;
                continue;
            }
            let of = Bytes { what, at, card: false, len, program };
            for i in own {
                let (from, to) = (at.max(self.pieces[i].from), to.min(self.pieces[i].to));
                self.pieces[i].mark(&of, from, to, now);
                let (so_far, last) = come.filter(|c| c.0 == what).map_or((0, usize::MAX), |c| (c.1, c.2));
                sum[1] += u64::from(last == usize::MAX || i > last);
                sum[2] += to.saturating_sub(from.max(so_far));
                come = Some((what, to.max(so_far), if last == usize::MAX { i } else { i.max(last) }));
            }
        }
        sums
    }

    fn groups(&self, now: Instant) {
        if !wants::<BufferKind>() {
            return;
        }
        let mut sums = [[0u64; 8]; GROUPS.len()];
        for p in &self.pieces {
            let (bytes, unused) = (p.bytes(), p.unused(now));
            let of = |yes: bool| if yes { bytes } else { 0 };
            let idle = UNUSED.map(|least| of(unused >= least));
            let new = [1, bytes, of(p.shown), of(p.alone), idle[0], idle[1], idle[2], of(p.used.is_none() && now - p.since >= UNUSED[1])];
            sums[group(p.what)].iter_mut().zip(new).for_each(|(sum, new)| *sum += new);
        }
        for (what, ([pieces, bytes, beside, alone, idle_10, idle_60, idle_180, never], [_, came_bytes, _, went_bytes])) in sums.into_iter().zip(self.flow).enumerate() {
            note!(BufferKind { what: what as u64, pieces, bytes, beside, alone, idle_10, idle_60, idle_180, never, came_bytes, went_bytes });
        }
    }

    /// The large ones nobody was heard to use for a while: whether their bytes change is looked at ([`super::bytes`]).
    fn unheard(&self, now: Instant) -> Vec<super::bytes::Wanted> {
        let idle = self.pieces.iter().filter(|p| p.bytes() >= LARGE && p.unused(now) >= UNUSED[1]);
        idle.map(|p| super::bytes::Wanted { at: p.buffer.0, bytes: p.buffer.1, since: p.since }).collect()
    }

    /// By size, and each of the large ones.
    fn tell(&self, now: Instant) {
        super::bytes::wanted(self.unheard(now));
        let mut sums: HashMap<(usize, usize), [u64; 3]> = HashMap::new();
        for p in &self.pieces {
            let class = CLASSES.partition_point(|least| *least <= p.bytes()) - 1;
            let sum = sums.entry((group(p.what), class)).or_default();
            *sum = [sum[0] + 1, sum[1] + p.bytes(), sum[2] + if p.unused(now) >= UNUSED[1] { p.bytes() } else { 0 }];
        }
        for ((what, class), [pieces, bytes, idle_60]) in sums {
            note!(BufferSize { what: what as u64, least: CLASSES[class], pieces, bytes, idle_60 });
        }
        for p in self.pieces.iter().filter(|p| p.bytes() >= LARGE) {
            let touched: u64 = p.parts.iter().map(|word| u64::from(word.count_ones())).sum();
            note!(LargeBufferLook {
                buffer: p.buffer.0,
                bytes: p.bytes(),
                what: group(p.what) as u64,
                bound: p.what,
                alone: p.alone.into(),
                uses: p.uses,
                age: (now - p.since).as_nanos() as u64,
                idle: p.unused(now).as_nanos() as u64,
                touched: 100.0 * touched as f64 / p.bytes().div_ceil(PART) as f64,
                program_high: p.program >> 32,
                program_low: p.program & 0xffff_ffff
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    fn there(at: u64, len: u64, what: u64) -> There {
        There { at, len, shown: false, what }
    }

    fn uses(what: For, at: u64, len: u64) -> Bytes {
        Bytes { what, at, card: false, len, program: 0 }
    }

    #[test]
    fn a_byte_counts_once_however_many_buffers_show_it() {
        let (mut b, t) = (Before::default(), Instant::now());
        // The second lies in the first; the third begins in it and goes on.
        b.pieces(vec![there(1000, 400, 8), there(1100, 100, 1), there(1300, 200, 2), there(5000, 50, 0)], |at| at == 5000, t);
        let of = |b: &Before| b.pieces.iter().map(|p| (p.from, p.to, group(p.what), p.alone)).collect::<Vec<_>>();
        assert_eq!(of(&b), [(1000, 1400, 0, false), (1400, 1500, 1, false), (5000, 5050, 5, true)]);
        assert_eq!(b.flow, [[0; 4]; 6], "what was there from the beginning did not come");
        b.pieces(vec![there(1000, 400, 8), there(9000, 60, 4)], |_| false, t + S);
        assert_eq!(b.pieces[0].since, t, "it is the same one");
        assert_eq!((b.flow[3], b.flow[1], b.flow[5]), ([1, 60, 0, 0], [0, 0, 1, 100], [0, 0, 1, 50]));
    }

    #[test]
    fn views_by_number_are_counted_for_each_buffer_they_touch() {
        let views = |each: &mut dyn FnMut(u32, u64, u64, bool)| {
            let all = [(3, 7000, 10, false), (4, 7050, 100, false), (9, 7110, 10, true), (12, 7110, 10, true), (20, 9900, 10, true)];
            all.into_iter().for_each(|(n, at, len, write)| each(n, at, len, write));
        };
        // (7000 of the card's is 2000 of the title's; 9900 nobody knows.)
        let of = views_of(&[(2000, 100), (2100, 100), (5000, 100)], &[(7000, 500, 2000)], views);
        assert_eq!(of, [(2, 0, 3), (1, 2, 9), (0, 0, UNKNOWN)]);
    }

    #[test]
    fn a_use_marks_the_pieces_it_touches() {
        let (mut b, t) = (Before::default(), Instant::now());
        b.pieces(vec![there(1000, 100, 1), there(2000, 100, 1), there(3000, 100, 8)], |_| false, t);
        // One of the card's addresses, 7000 for the title's 2000; and one nobody knows.
        let card = |at| Bytes { card: true, program: 5, ..uses(For::Reads, at, 10) };
        let all = [
            vec![uses(For::Vertices, 1000, 50), uses(For::Vertices, 1020, 50), uses(For::Vertices, 1000, 50)],
            vec![card(7040), card(9900), uses(For::Vertices, 2000, 4)],
        ];
        let sums = b.used(&[(7000, 500, 2000)], &all, t + S);
        assert_eq!(sums[For::Vertices as usize], [3, 2, 74, 0]);
        assert_eq!(sums[For::Reads as usize], [1, 1, 10, 0]);
        assert_eq!(b.pieces.iter().map(|p| (p.uses, p.used.is_some(), p.program)).collect::<Vec<_>>(), [(1, true, 0), (1 | 1 << 3, true, 5), (0, false, 0)]);
        assert_eq!(b.pieces[2].unused(t + 9 * S), 9 * S);
    }

    #[test]
    fn a_view_of_everything_says_nothing_and_a_large_piece_knows_its_parts() {
        let (mut b, t) = (Before::default(), Instant::now());
        let mut all: Vec<There> = (0..100).map(|i| there(1000 + 10 * i, 10, 1)).collect();
        all.push(there(1 << 30, LARGE, 8));
        b.pieces(all, |_| false, t);
        let sums = b.used(&[], &[vec![uses(For::Reads, 1000, 1000), uses(For::Reads, (1 << 30) + PART, PART + 1)]], t);
        assert_eq!(sums[For::Reads as usize], [2, 1, PART + 1, 1]);
        assert_eq!(b.pieces[..100].iter().filter(|p| p.used.is_some()).count(), 0);
        assert_eq!(b.pieces[100].parts, [0b110]);
    }
}
