//! A package's raw archive members (`hash_<16 hex digits>`) turned into an `LCP1` patch of the stock archive: each body is packed again chunk by chunk
//! into the sizes the archive's signed table states, and every chunk that changes becomes one range. Nothing is written to the game folder, and the keys
//! are read from the player's own game executable.
//!
//! The archive is read with `or-io`. The planner ([`plan`], [`chunk_content`], [`deflate_to`], [`fill`], [`padding`]) follows
//! `crates/io/or-io/src/container/rpf/rpf9/gta6_patch.rs` of <https://github.com/ragetools/openrage>, which keeps the bytes it would write to itself.
//! MIT License, Copyright (c) 2026 OpenRage contributors; the licence text is in `ATTRIBUTION.md`.
use anyhow::{Context, Result, bail, ensure};
use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use larp_modman::lcp1;
use or_io::container::rpf::gta6_chunk_table::{Chunk, entry_chunks};
use or_io::container::rpf::gta6_content::{decrypt_extent, framing_reject_reason};
use or_io::container::rpf::gta6_patch::{
    HARDER_BOUND, OPTIMAL_CAP, harder_deflate, harder_margin, optimal_deflate,
};
use or_io::container::rpf::{Gta6Entry, Gta6Mount, GtaViKeys};
use or_io::gta6::hash::name_hash64;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// The content cipher the reader opens.
const CIPHER: u16 = 17;

/// The hash a raw member is named by.
fn member_hash(name: &str) -> Option<u64> {
    let hex = name.strip_prefix("hash_")?;
    (hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u64::from_str_radix(hex, 16).ok())
        .flatten()
}

/// Whether `rel`, a file of a package, is a raw archive member. Under a folder the game or a loader knows it is a mod's own file.
pub(super) fn is_member(rel: &str) -> bool {
    let mut parts: Vec<_> = rel.split('/').collect();
    parts.pop().is_some_and(|file| member_hash(file).is_some())
        && !parts.iter().any(|dir| {
            ["mods", "plugins", "scripts", "profiles"]
                .iter()
                .any(|known| dir.eq_ignore_ascii_case(known))
        })
}

/// The archives of `game` that `rel` may name, each with the path inside: a folder `x.rpf` holds paths of that archive, and a folder `x` beside a game
/// file `x.rpf` begins one, with or without itself.
fn candidates(game: &Path, rel: &str) -> Vec<(String, String)> {
    let parts: Vec<_> = rel.split('/').collect();
    let mut found = Vec::new();
    for (at, part) in parts.iter().enumerate().take(parts.len().saturating_sub(1)) {
        let part = part.to_ascii_lowercase();
        if part.ends_with(".rpf") {
            if game.join(&part).is_file() {
                found.push((part, parts[at + 1..].join("/")));
            }
        } else {
            let archive = format!("{part}.rpf");
            if game.join(&archive).is_file() {
                found.push((archive.clone(), parts[at..].join("/")));
                found.push((archive, parts[at + 1..].join("/")));
            }
        }
    }
    found
}

fn named(entry: &Gta6Entry, path: &str) -> bool {
    member_hash(path).is_some_and(|hash| entry.name64 == hash)
        || entry.name64 == name_hash64(path.as_bytes())
}

/// The row `path` names, through nested archives.
fn locate(file: &mut File, keys: &GtaViKeys, path: &str) -> Result<Option<(Gta6Mount, usize)>> {
    let mut mount = Gta6Mount::open_root(file, keys)?;
    let mut rest = path;
    loop {
        if let Some(at) = mount.archive.entries.iter().position(|e| named(e, rest)) {
            return Ok(Some((mount, at)));
        }
        let mut step = None;
        for (cut, _) in rest.rmatch_indices('/') {
            let head = &rest[..cut];
            let Some(entry) = mount
                .archive
                .entries
                .iter()
                .find(|e| named(e, head) || named(e, &format!("{head}.rpf")))
            else {
                continue;
            };
            if mount.entry_begins_archive(file, entry)? {
                step = Some((cut, entry.clone()));
                break;
            }
        }
        let Some((cut, nested)) = step else {
            return Ok(None);
        };
        mount = mount.open_nested(file, &nested, keys)?;
        rest = &rest[cut + 1..];
    }
}

/// One chunk's stored bytes replaced.
pub(super) struct Write {
    pub(super) offset: u64,
    pub(super) old: Vec<u8>,
    pub(super) new: Vec<u8>,
}

fn read_at(file: &mut File, at: u64, len: u64) -> Result<Vec<u8>> {
    ensure!(
        at.checked_add(len)
            .is_some_and(|end| file.metadata().is_ok_and(|m| end <= m.len())),
        "the entry runs past the end of the archive"
    );
    file.seek(SeekFrom::Start(at))?;
    let mut data = vec![0; usize::try_from(len)?];
    file.read_exact(&mut data)?;
    Ok(data)
}

/// What puts `body` in the place of row `index`, with every size kept.
fn plan(
    file: &mut File,
    keys: &GtaViKeys,
    mount: &Gta6Mount,
    index: usize,
    body: &[u8],
) -> Result<Vec<Write>> {
    let entry = &mount.archive.entries[index];
    ensure!(!entry.is_nested_archive(), "it is an archive itself");
    let start = mount
        .absolute_start(entry)
        .context("the entry states no place")?;
    let (at, len, real) = match (entry.stored, entry.real) {
        (Some(stored), Some(real)) => (start, stored, Some(real)),
        _ => {
            let nested = mount
                .archive
                .entry_extra(entry.index as usize)
                .and_then(|x| x.nested)
                .context("the entry states no size")?;
            let (at, len) = nested.ciphered_body_extent(start);
            (at, len, None)
        }
    };
    // (A stated size of the archive's table, which a damaged one could make huge.)
    ensure!(
        len <= lcp1::MAX_TOTAL as u64,
        "the entry is too large to patch"
    );
    let raw = read_at(file, at, len)?;
    let mut plain = raw.clone();
    if let Some(cipher) = entry.cipher {
        ensure!(
            cipher.cipher_type == CIPHER,
            "it is under an unknown cipher"
        );
        if let Some(why) = framing_reject_reason(&cipher.framing, len) {
            bail!("{why}");
        }
        let mut failed = None;
        decrypt_extent(&mut plain, &cipher.framing, &cipher.iv, |slice, ctr| {
            if failed.is_none() {
                failed = keys.content_decrypt(cipher.key_id, ctr, slice).err();
            }
        });
        if let Some(why) = failed {
            return Err(why.into());
        }
    }
    let chunks = match entry_chunks(&mount.archive, entry.index as usize)? {
        Some(chunks) => chunks,
        None => {
            let chunk = lone_chunk(&plain, real).context("it has no chunk table")?;
            // A ciphered body without one is read by a walk that may split it otherwise.
            if entry.cipher.is_some() {
                let held = chunk_content(&plain[..chunk.stored as usize], &chunk).map(|(_, c)| c);
                ensure!(
                    held.is_some()
                        && mount.read_entry_decrypted(&mut *file, entry, keys).ok() == held,
                    "it has no chunk table"
                );
            }
            vec![chunk]
        }
    };
    let want: u64 = chunks.iter().map(|c| u64::from(c.inflated)).sum();
    ensure!(
        real.is_none_or(|r| r == want),
        "its chunks do not add up to its size"
    );
    ensure!(
        body.len() as u64 == want,
        "the new body is {} bytes and the game's table has room for exactly {want}",
        body.len()
    );
    let (mut pos, mut cursor) = (0usize, 0usize);
    let mut writes = Vec::new();
    for (number, chunk) in chunks.iter().enumerate() {
        let (stored, inflated) = (chunk.stored as usize, chunk.inflated as usize);
        let old = plain
            .get(pos..pos + stored)
            .context("a chunk runs past the entry")?;
        let piece = &body[cursor..cursor + inflated];
        let (framed, content) = chunk_content(old, chunk).context("a chunk does not unpack")?;
        if content != piece {
            let new = if chunk.zlib {
                deflate_to(piece, framed, stored).with_context(|| {
                    format!("chunk {number} does not pack into its {stored} bytes")
                })?
            } else {
                piece.to_vec()
            };
            let was = &raw[pos..pos + stored];
            // (A counter cipher keys a byte by its place alone, so the change in the clear is the change in the file.)
            let new = new
                .iter()
                .zip(old)
                .zip(was)
                .map(|((n, p), r)| n ^ p ^ r)
                .collect();
            writes.push(Write {
                offset: at + pos as u64,
                old: was.to_vec(),
                new,
            });
        }
        pos = (pos + stored + 15) & !15;
        cursor += inflated;
    }
    Ok(writes)
}

/// The one chunk of an entry without a chunk table: a stream that unpacks to its real size, or else the bytes themselves.
fn lone_chunk(plain: &[u8], real: Option<u64>) -> Option<Chunk> {
    let inflated = u32::try_from(real?).ok()?;
    let n = inflated as usize;
    if n > lcp1::MAX_TOTAL {
        return None;
    }
    let heads = [inflate_head(plain, true, n), inflate_head(plain, false, n)];
    for head in &heads {
        if let Ok(Some((used, out))) = head {
            let stored = u32::try_from(*used).ok()?;
            return (out.len() == n).then_some(Chunk {
                inflated,
                stored,
                zlib: true,
            });
        }
    }
    (heads.iter().all(Result::is_err) && n <= plain.len()).then_some(Chunk {
        inflated,
        stored: inflated,
        zlib: false,
    })
}

/// A chunk's content, and whether its stream has a zlib head.
fn chunk_content(stored: &[u8], chunk: &Chunk) -> Option<(bool, Vec<u8>)> {
    if !chunk.zlib {
        return Some((false, stored.to_vec()));
    }
    let n = chunk.inflated as usize;
    [true, false]
        .into_iter()
        .find_map(|framed| match inflate_head(stored, framed, n) {
            Ok(Some((used, out))) if used <= stored.len() && out.len() == n => Some((framed, out)),
            _ => None,
        })
}

/// The stream at the head of `bytes`: how much of them it takes and what it holds, if it ends within `cap` bytes.
fn inflate_head(
    bytes: &[u8],
    zlib: bool,
    cap: usize,
) -> Result<Option<(usize, Vec<u8>)>, flate2::DecompressError> {
    let mut unpack = Decompress::new(zlib);
    let mut out = Vec::with_capacity(cap.saturating_add(1));
    let status = unpack.decompress_vec(bytes, &mut out, FlushDecompress::Finish)?;
    Ok((status == Status::StreamEnd).then(|| (unpack.total_in() as usize, out)))
}

fn deflate(content: &[u8], level: u32, zlib: bool) -> Option<Vec<u8>> {
    let mut pack = Compress::new(Compression::new(level), zlib);
    let mut out = Vec::with_capacity(content.len() + content.len() / 8 + 64);
    match pack.compress_vec(content, &mut out, FlushCompress::Finish) {
        Ok(Status::StreamEnd) => Some(out),
        _ => None,
    }
}

/// `content` as a stream of exactly `len` bytes: the shortest level of the deflater, else the slower optimal parses.
fn deflate_to(content: &[u8], zlib: bool, len: usize) -> Option<Vec<u8>> {
    let best = (0..=9)
        .filter_map(|level| deflate(content, level, zlib))
        .min_by_key(Vec::len);
    if let Some(out) = best.and_then(|s| fill(&s, zlib, len)) {
        return Some(out);
    }
    if content.len() > OPTIMAL_CAP {
        return None;
    }
    let optimal = optimal_deflate(content, zlib)?;
    if let Some(out) = fill(&optimal, zlib, len) {
        return Some(out);
    }
    if optimal.len().saturating_sub(len) > harder_margin(len) {
        return None;
    }
    let harder = harder_deflate(content, zlib, len, HARDER_BOUND, &mut || true).ok()?;
    fill(&harder, zlib, len)
}

/// `stream` filled to `len` bytes: with empty blocks ahead of it, else with zeros behind its end, which the game ignores.
fn fill(stream: &[u8], zlib: bool, len: usize) -> Option<Vec<u8>> {
    let slack = len.checked_sub(stream.len())?;
    let Some(pad) = padding(slack) else {
        return Some([stream, &vec![0u8; slack][..]].concat());
    };
    let (head, rest) = stream.split_at_checked(if zlib { 2 } else { 0 })?;
    Some([head, &pad[..], rest].concat())
}

/// Empty DEFLATE blocks of exactly `n` bytes; none for 1 to 4 and 8, which no run of them fills.
fn padding(n: usize) -> Option<Vec<u8>> {
    let (groups, used): (&[usize], usize) = match n % 5 {
        0 => (&[], 0),
        1 => (&[1], 6),
        2 => (&[2], 7),
        4 => (&[3], 9),
        _ => (&[1, 2], 13),
    };
    let rest = n.checked_sub(used)?;
    let mut out = Vec::with_capacity(n);
    for &k in groups.iter().chain(std::iter::repeat_n(&0, rest / 5)) {
        // `k` empty fixed blocks of 10 bits, then an empty stored one.
        let mut head = vec![0u8; (10 * k + 3).div_ceil(8)];
        for i in 0..k {
            let bit = 10 * i + 1;
            head[bit / 8] |= 1 << (bit % 8);
        }
        out.extend_from_slice(&head);
        out.extend_from_slice(&[0, 0, 0xFF, 0xFF]);
    }
    Some(out)
}

/// One `LCP1` file for each game archive the members change.
pub(super) struct Converted {
    /// The archive, such as `name.rpf`.
    pub(super) archive: String,
    pub(super) members: usize,
    /// Nothing: the game file has these bytes already.
    pub(super) ranges: usize,
    pub(super) patch: Vec<u8>,
}

/// `members` are each a path of the package and the file. Every one of an archive has to fit, or none of that archive is patched.
pub(super) fn convert(game: &Path, members: &[(String, PathBuf)]) -> (Vec<Converted>, Vec<String>) {
    let mut refused = Vec::new();
    match keys(game) {
        Ok(keys) => {
            let done = convert_with(game, &keys, members, &mut refused);
            (done, refused)
        }
        Err(why) => (Vec::new(), vec![format!("raw archive entries ({why:#})")]),
    }
}

fn keys(game: &Path) -> Result<GtaViKeys> {
    let exe = game.join(crate::config::GAME_EXE);
    ensure!(
        exe.is_file(),
        "{} is not in the game folder",
        crate::config::GAME_EXE
    );
    GtaViKeys::for_install_with(None, Some(&exe))?.context("no keys for this game executable")
}

fn convert_with(
    game: &Path,
    keys: &GtaViKeys,
    members: &[(String, PathBuf)],
    refused: &mut Vec<String>,
) -> Vec<Converted> {
    // By archive: the writes, how many members, and the first reason against it.
    let mut archives: std::collections::BTreeMap<String, (Vec<Write>, usize, Option<String>)> =
        Default::default();
    for (rel, from) in members {
        let file = rel.rsplit('/').next().unwrap_or(rel);
        let choices = candidates(game, rel);
        let Some(first) = choices.first() else {
            refused.push(format!("{file} (no game archive is named by its folders)"));
            continue;
        };
        let mut failed = None;
        let mut planned = None;
        for (archive, inner) in &choices {
            let result = (|| -> Result<Option<Vec<Write>>> {
                let mut stock = File::open(game.join(archive))?;
                let Some((mount, index)) = locate(&mut stock, keys, inner)? else {
                    return Ok(None);
                };
                let mut body = Vec::new();
                File::open(from)?
                    .take(lcp1::MAX_TOTAL as u64 + 1)
                    .read_to_end(&mut body)?;
                plan(&mut stock, keys, &mount, index, &body).map(Some)
            })();
            match result {
                Ok(Some(writes)) => {
                    planned = Some((archive.clone(), writes));
                    break;
                }
                Ok(None) => {}
                Err(why) => {
                    failed = Some((archive.clone(), format!("{file}: {why:#}")));
                    break;
                }
            }
        }
        match (planned, failed) {
            (Some((archive, writes)), _) => {
                let slot = archives.entry(archive).or_default();
                slot.0.extend(writes);
                slot.1 += 1;
            }
            (None, failed) => {
                let (archive, why) =
                    failed.unwrap_or_else(|| (first.0.clone(), format!("{file} is not in it")));
                archives.entry(archive).or_default().2.get_or_insert(why);
            }
        }
    }
    let mut out = Vec::new();
    for (archive, (mut writes, count, why)) in archives {
        if let Some(why) = why {
            refused.push(format!("the entries for {archive} ({why})"));
            continue;
        }
        // (Such as the same member shipped twice.)
        writes.sort_by(|a, b| (a.offset, &a.new).cmp(&(b.offset, &b.new)));
        writes.dedup_by(|a, b| a.offset == b.offset && a.new == b.new);
        let ranges: Vec<_> = writes
            .into_iter()
            .map(|w| lcp1::Range {
                file: archive.clone(),
                offset: w.offset,
                old: Sha256::digest(&w.old).into(),
                new: Sha256::digest(&w.new).into(),
                bytes: w.new.into(),
            })
            .collect();
        let patch = lcp1::encode(&ranges);
        if !ranges.is_empty()
            && let Err(why) = lcp1::parse(&patch, |b| Sha256::digest(b).into())
        {
            refused.push(format!("the entries for {archive} ({why})"));
            continue;
        }
        out.push(Converted {
            archive,
            members: count,
            ranges: ranges.len(),
            patch,
        });
    }
    out
}

#[cfg(test)]
#[path = "rpf9_tests.rs"]
mod tests;
