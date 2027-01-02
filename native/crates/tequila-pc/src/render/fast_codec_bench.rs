// SPDX-License-Identifier: GPL-3.0-or-later
//! What the Fast-Stream Cache's two codecs cost on the game's own textures. Measurements, run by hand on a build with optimisation:
//! `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p tequila-pc --lib fast_codec_bench -- --ignored --nocapture --test-threads=1`.
//!
//! `LARP_GAME_DIR` (or the folder below) is only ever read. `LARP_BENCH_MIB`: how much is taken, evenly from all of `data/ttdb`, or from the files
//! with `LARP_BENCH_POOL` in their path.

use std::os::windows::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use super::files_tiles::tests::{described, painted};
use super::files_tiles::{self as tiles, Key, Read, Rows};
use super::gdeflate_encode::Codec;
use super::gdeflate_loader::{dstorage_dir, raw_len};
use super::lz4::{self, Effort, Packer};

const GAME: &str = "C:/Games/Grand Theft Auto VI/game";

/// A level as the cache keeps it.
pub(super) struct Level {
    pub(super) format: u32,
    /// Texels, of whole blocks.
    pub(super) size: [u32; 2],
    pub(super) rows: Rows,
    pub(super) raw: Vec<u8>,
}

/// A texture file (`RDS5` with an `ETPF` directory, as `system/files/dgtex.rs` has them).
struct Pool {
    file: std::fs::File,
    table: Vec<u64>,
    /// What each texture is, and where its bytes begin.
    textures: Vec<(Key, u64)>,
}

fn words(bytes: &[u8]) -> Vec<u64> {
    bytes.chunks_exact(8).map(|b| u64::from_le_bytes(b.try_into().unwrap())).collect()
}

/// The two words of a directory as the description the engine makes of them when it registers a file (0x1451FB680). (`None`: none of the plain ones.)
fn key(a: u64, b: u64) -> Option<Key> {
    let large = a >> 56 & 7 == 0 && b >> 51 & 3 == 0;
    let (format, kind) = ((a >> 35 & 0x7F) as u32, a >> 53 & 3);
    if kind == 0 || kind == 3 || a >> 42 & 0x7FF != 0 || matches!(format, 20 | 40 | 55 | 118) {
        return None;
    }
    let (mut width, mut height) = ((a & 0x3FFF) as u32 + 1, (a >> 14 & 0x3FFF) as u32 + 1);
    if matches!(format, 70..=84 | 94..=99) {
        (width, height) = (width.next_multiple_of(4), height.next_multiple_of(4));
    }
    let levels = ((a >> 32 & 7) + (a >> 28 & 0xF)) as u32;
    Some([3, 0, 0, 0, width, 0, height, 1 | levels << 16, format, 1, 0, if large { 0x10A } else { 0x105 }, 0x30_0000, 0])
}

impl Pool {
    fn open(path: &Path) -> Option<Pool> {
        let file = std::fs::File::open(path).ok()?;
        let mut head = [0; 16];
        file.seek_read(&mut head, 0).ok()?;
        let count = u32::from_le_bytes(head[4..8].try_into().ok()?) as usize;
        if !head.starts_with(b"RDS5") || count < 2 {
            return None;
        }
        let mut table = vec![0; count * 8];
        file.seek_read(&mut table, 16).ok()?;
        let mut pool = Pool { file, table: words(&table), textures: Vec::new() };
        let start = pool.read(0, 16)?;
        let count = u32::from_le_bytes(start[8..12].try_into().ok()?) as usize;
        let all = words(&pool.read(0, 16 + 16 * count as u64)?[16..]);
        pool.textures = all.chunks_exact(2).filter_map(|w| Some((key(w[0], w[1])?, (w[1] & 0x1F_FFFF) * 4096))).collect();
        Some(pool)
    }

    /// `bytes` of what is unpacked, from `at` on.
    fn read(&self, at: u64, bytes: u64) -> Option<Vec<u8>> {
        let place = |w: u64| (w & 0x3FF_FFFF) * 256;
        let first = |w: u64| (w >> 30 & 0x3F_FFFF) * 4096;
        let tables = larp_formats::bcpack::Tables::builtin().ok()?;
        let mut unpacker = larp_deflate::Decompressor::new()?;
        let mut out = Vec::new();
        let mut n = self.table.partition_point(|&w| first(w) <= at).checked_sub(1)?;
        let skip = (at - first(self.table[n])) as usize;
        while (out.len() as u64) < skip as u64 + bytes {
            let (w, next) = (self.table[n], *self.table.get(n + 1)?);
            let (raw, kind) = ((first(next) - first(w)) as usize, w >> 26 & 0xF);
            let stored = (place(next) - place(w) - if kind == 0 { 0 } else { w >> 52 }) as usize;
            let mut packed = vec![0; if kind == 0 { stored.min(raw).min(skip + bytes as usize - out.len()) } else { stored }];
            self.file.seek_read(&mut packed, place(w)).ok()?;
            let from = out.len();
            out.resize(from + if kind == 0 { packed.len() } else { raw }, 0);
            match kind {
                0 => out[from..].copy_from_slice(&packed),
                1..=7 => larp_formats::bcpack::decode(kind as u8, &packed, &mut out[from..], &tables).ok()?,
                _ => _ = unpacker.zlib(&packed, &mut out[from..]).ok()?,
            }
            n += 1;
        }
        Some(out[skip..][..bytes as usize].to_vec())
    }
}

/// The rows of every level of a texture, as `gdeflate_bridge` keeps them.
fn levels(key: &Key, tiled: &[u8], to: &mut Vec<Level>) {
    let image = tiles::layout(key).unwrap();
    let read = Read { bytes: tiled, offset: 0, image: &image, shift: 0 };
    for level in 0..image.desc.mips {
        let rows = Rows::of(&image, level, 256);
        let mut raw = vec![0; rows.bytes() as usize];
        if rows.bytes() <= 32 << 20 && read.lay(&[(level, 0)], &[(0, rows)], &mut raw) == [true] {
            raw.truncate(raw_len(&rows) as usize);
            let block = image.desc.block.max(1);
            to.push(Level { format: key[8], size: [rows.row / image.desc.element_bytes * block, rows.rows * block], rows, raw });
        }
    }
}

/// Levels of the game's textures, every so many-th of all there are. Made-up ones without the game. And the bytes of all.
pub(super) fn sample(most: u64) -> (Vec<Level>, u64, bool) {
    let game = std::env::var_os("LARP_GAME_DIR").map_or_else(|| PathBuf::from(GAME), PathBuf::from);
    let only = std::env::var("LARP_BENCH_POOL").unwrap_or_default();
    let (mut files, mut folders) = (Vec::new(), vec![game.join("data/ttdb")]);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "ttpf") && path.to_string_lossy().contains(&only) {
                files.push(path);
            }
        }
    }
    files.sort();
    let pools: Vec<Pool> = files.iter().filter_map(|f| Pool::open(f)).collect();
    let size = |key: &Key| tiles::layout(key).filter(|l| tiles::slices(l) == 1).map(|l| l.bytes_from(0));
    let all: Vec<(usize, Key, u64, u64)> =
        pools.iter().enumerate().flat_map(|(n, p)| p.textures.iter().filter_map(move |&(key, at)| Some((n, key, at, size(&key)?)))).collect();
    let bytes: u64 = all.iter().map(|t| t.3).sum();
    let mut out = Vec::new();
    if all.is_empty() {
        for (n, format) in [71, 98, 98, 83].into_iter().enumerate() {
            let key = described(3, 2048, 2048, 1, 12, format);
            levels(&key, &painted(&tiles::layout(&key).unwrap(), n as u32).0, &mut out);
        }
        return (out, bytes, false);
    }
    // (Every texture with the same chance, whatever its size: so the share of each kind is that of all of them.)
    let share = (most as f64 / bytes as f64 * 4_294_967_296.) as u64;
    let (mut taken, mut lost) = (0u64, 0);
    for (n, (pool, key, at, size)) in all.iter().enumerate() {
        if u64::from((n as u32).wrapping_mul(0x9E37_79B9)) < share {
            taken += size;
            match pools[*pool].read(*at, *size) {
                Some(tiled) => levels(key, &tiled, &mut out),
                None => lost += 1,
            }
        }
    }
    println!("{} files, {} plain textures of {:.1} GiB, {} MiB of them taken; {lost} not read", files.len(), all.len(), bytes as f64 / (1u64 << 30) as f64, taken >> 20);
    (out, bytes, true)
}

fn megabytes() -> u64 {
    std::env::var("LARP_BENCH_MIB").ok().and_then(|v| v.parse().ok()).unwrap_or(1024)
}

fn speed(bytes: u64, took: Duration) -> f64 {
    bytes as f64 / took.as_secs_f64() / 1e6
}

/// Every level through `work`, by so many threads each with what `make` gives it.
fn race<W>(levels: usize, threads: usize, make: impl Fn() -> W + Sync, work: impl Fn(&mut W, usize) + Sync) -> Duration {
    let (next, gate) = (AtomicUsize::new(0), std::sync::Barrier::new(threads + 1));
    std::thread::scope(|s| {
        let all: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut with = make();
                    gate.wait();
                    while let Some(n) = Some(next.fetch_add(1, Relaxed)).filter(|&n| n < levels) {
                        work(&mut with, n);
                    }
                })
            })
            .collect();
        gate.wait();
        let began = Instant::now();
        all.into_iter().for_each(|t| t.join().unwrap());
        began.elapsed()
    })
}

#[test]
#[ignore = "a measurement (see the top of the file)"]
fn codecs_on_the_games_textures() {
    let (levels, everything, real) = sample(megabytes() << 20);
    let raw: u64 = levels.iter().map(|l| l.raw.len() as u64).sum();
    let pages = |n: u64| n.next_multiple_of(4096);
    println!("{} levels, {} MiB, {}", levels.len(), raw >> 20, if real { "the game's" } else { "made up" });
    let dir = dstorage_dir().unwrap();
    type Pack = Box<dyn FnMut(&[u8]) -> Vec<u8>>;
    let gdeflate = Codec::open(&dir).is_some();
    let dir = &dir;
    let lz4 = |effort| move || -> Pack { let mut p = Packer::default(); Box::new(move |raw: &[u8]| p.pack(raw, effort)) };
    let gd = |level| move || -> Pack { let mut c = Codec::open(dir).unwrap(); Box::new(move |raw: &[u8]| c.compress(raw, level).unwrap()) };
    let mut all: Vec<(String, Box<dyn Fn() -> Pack + Sync + '_>)> = vec![("LZ4 quick".into(), Box::new(lz4(Effort::Quick)))];
    for looks in [4, 16, 64] {
        all.push((format!("LZ4 {looks} looks"), Box::new(lz4(Effort::Thorough(looks)))));
    }
    if gdeflate {
        all.push(("GDeflate fastest".into(), Box::new(gd(-1))));
        all.push(("GDeflate default".into(), Box::new(gd(0))));
    }
    for (name, make) in &all {
        let packed: Vec<std::sync::OnceLock<Vec<u8>>> = levels.iter().map(|_| Default::default()).collect();
        let one = race(levels.len(), 1, make, |p, n| _ = packed[n].set(p(&levels[n].raw)));
        let many = race(levels.len(), 16, make, |p, n| _ = std::hint::black_box(p(&levels[n].raw)));
        let packed: Vec<Vec<u8>> = packed.into_iter().map(|p| p.into_inner().unwrap()).collect();
        let (len, on_disk) = packed.iter().fold((0u64, 0u64), |(a, b), p| (a + p.len() as u64, b + pages(p.len() as u64)));
        println!(
            "{name:>17}: {:5.1} % ({:5.1} % in pages, all of it {:.0} GiB), packs {:.0} MB/s with one thread, {:.0} with 16",
            100. * len as f64 / raw as f64, 100. * on_disk as f64 / raw as f64, everything as f64 / (1u64 << 30) as f64 * on_disk as f64 / raw as f64, speed(raw, one), speed(raw, many)
        );
        let mut by: std::collections::BTreeMap<u32, (u64, u64)> = Default::default();
        levels.iter().zip(&packed).for_each(|(l, p)| { let b = by.entry(l.format).or_default(); *b = (b.0 + l.raw.len() as u64, b.1 + p.len() as u64) });
        println!("{:>17}  by format: {}", "", by.iter().map(|(f, (r, p))| format!("{f}: {:.1} % of {} MiB", 100. * *p as f64 / *r as f64, r >> 20)).collect::<Vec<_>>().join(", "));
        for threads in [1, 2, 4, 8] {
            let took = if name.starts_with("LZ4") {
                race(levels.len(), threads, || vec![0u8; 32 << 20], |to, n| lz4::unpack(&packed[n], &mut to[..levels[n].raw.len()]).unwrap())
            } else {
                race(levels.len(), threads, || (Codec::open(dir).unwrap(), vec![0u8; 32 << 20]), |(c, to), n| assert!(c.unpack_to(&packed[n], &mut to[..levels[n].raw.len()])))
            };
            print!("{}{threads} threads unpack {:.0} MB/s", if threads == 1 { "                   " } else { ", " }, speed(raw, took));
        }
        println!();
        for (at, (level, packed)) in levels.iter().zip(&packed).enumerate().step_by(7) {
            let mut to = vec![0; level.raw.len()];
            if name.starts_with("LZ4") {
                lz4::unpack(packed, &mut to).unwrap();
                assert!(to == level.raw, "level {at}");
            }
        }
    }
}
