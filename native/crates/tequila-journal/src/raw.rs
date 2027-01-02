//! Raw files beside a journal: everything the card was given, a row for each, as it was. A journal has a frame's sums and single events. This is for what
//! would be far too much of that: each draw of the seconds before a mark (`.mark-<n>.before.raw`), each draw of its burst with all it had bound
//! (`.mark-<n>.burst.raw` and `.mark-<n>.bound.raw`).
//!
//! A file is `TQRAW1`, a line with its columns (`name:bytes`, blanks between them), and rows of that many bytes, the lowest byte first. Numbers of programs and
//! targets are those of the journal's facts `drawn by` and `drawn into`. The rows are in the order they were handed over, thread by thread: their `time`
//! (microseconds since the journal began) and `draw` put them in order.
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::file::Journal;
use crate::summary;

const MAGIC: &str = "TQRAW1\n";

/// A row: its columns, and how it becomes bytes.
pub trait Row: Copy {
    const COLUMNS: &'static [(&'static str, usize)];
    const BYTES: usize;
    fn put(&self, to: &mut Vec<u8>);
    fn get(from: &[u8]) -> Self;
}

macro_rules! row {
    ($(#[$doc:meta])* $name:ident { $($(#[$of:meta])* $field:ident: $type:ty,)* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct $name { $($(#[$of])* pub $field: $type,)* }
        impl Row for $name {
            const COLUMNS: &'static [(&'static str, usize)] = &[$((stringify!($field), size_of::<$type>())),*];
            const BYTES: usize = 0 $(+ size_of::<$type>())*;
            fn put(&self, to: &mut Vec<u8>) {
                $(to.extend(self.$field.to_le_bytes());)*
            }
            fn get(mut from: &[u8]) -> Self {
                $(
                    let (own, rest) = from.split_at(size_of::<$type>());
                    let $field = <$type>::from_le_bytes(own.try_into().expect("as many as it has"));
                    from = rest;
                )*
                let _ = from;
                Self { $($field),* }
            }
        }
    };
}

/// What is not known in a column of 32 bits.
pub const UNSAID: u32 = u32::MAX;

row! {
    /// Something given to the card.
    Draw {
        /// Its number among all of them: they are counted as they are recorded, on many threads at once.
        draw: u32,
        /// Microseconds since the journal began.
        time: u32,
        frame: u32,
        /// The list's place, which it has until the card is through with it.
        list: u32,
        program: u32,
        into: u32,
        count: u32,
        instances: u32,
        thread: u32,
        work: u8,
    }
}

/// What an entry shows.
pub const NOTHING: u8 = 0;
/// Bytes of a buffer: `at` is their address in the engine's memory.
pub const BYTES: u8 = 1;
/// A texture the engine draws into: `at` is its number, as the journal's `Target` has it.
pub const TARGET: u8 = 2;
/// A texture of the game's files, or another one: `at` is the engine's object.
pub const TEXTURE: u8 = 3;

row! {
    /// Something that a draw or a dispatch had bound.
    Bound {
        draw: u32,
        /// `b` constants, `r` raw bytes, `t` read, `u` written, `T` and `U` the same by an address alone, `S` a structure for rays, `n` by its number alone
        /// (whether it is read or written only the program knows).
        letter: u8,
        slot: u8,
        entry: u32,
        what: u8,
        at: u64,
        len: u64,
    }
}

/// The head of a file of such rows.
pub fn head<R: Row>() -> Vec<u8> {
    let columns: Vec<_> = R::COLUMNS.iter().map(|(name, bytes)| format!("{name}:{bytes}")).collect();
    format!("{MAGIC}{}\n", columns.join(" ")).into_bytes()
}

/// Writes one: the rows as [`Row::put`] made them, in pieces.
pub fn write<R: Row>(to: &Path, pieces: impl Iterator<Item = impl AsRef<[u8]>>) -> Result<u64, String> {
    let said = |e: std::io::Error| format!("{}: {e}", to.display());
    let mut file = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(to).map_err(said)?);
    file.write_all(&head::<R>()).map_err(said)?;
    let mut rows = 0;
    for piece in pieces {
        let piece = piece.as_ref();
        file.write_all(piece).map_err(said)?;
        rows += (piece.len() / R::BYTES) as u64;
    }
    file.flush().map_err(said)?;
    Ok(rows)
}

/// All rows of one.
pub fn read<R: Row>(from: &Path) -> Result<Vec<R>, String> {
    let mut all = Vec::new();
    std::fs::File::open(from).and_then(|mut file| file.read_to_end(&mut all)).map_err(|e| format!("{}: {e}", from.display()))?;
    let rows = all.strip_prefix(&*head::<R>()).ok_or_else(|| format!("{}: this has other columns, or is no raw file", from.display()))?;
    Ok(rows.chunks_exact(R::BYTES).map(R::get).collect())
}

/// The names of the raw files of a mark.
pub fn beside(journal: &Path, mark: u64, what: &str) -> PathBuf {
    journal.with_extension(format!("mark-{mark}.{what}.raw"))
}

/// Any of them as a table for a spreadsheet, whatever its columns are.
pub fn table(from: &Path, to: &mut impl Write) -> Result<u64, String> {
    let all = std::fs::read(from).map_err(|e| format!("{}: {e}", from.display()))?;
    let wrong = || format!("{}: this is no raw file", from.display());
    let rest = all.strip_prefix(MAGIC.as_bytes()).ok_or_else(wrong)?;
    let end = rest.iter().position(|&b| b == b'\n').ok_or_else(wrong)?;
    let columns: Vec<(&str, usize)> = std::str::from_utf8(&rest[..end])
        .ok()
        .and_then(|line| {
            let column = |(name, n): (_, &str)| Some((name, n.parse().ok().filter(|n| (1..=8).contains(n))?));
            line.split(' ').map(|c| c.split_once(':').and_then(column)).collect::<Option<_>>()
        })
        .ok_or_else(wrong)?;
    let long: usize = columns.iter().map(|c| c.1).sum();
    let said = |e: std::io::Error| e.to_string();
    writeln!(to, "{}", columns.iter().map(|c| c.0).collect::<Vec<_>>().join(",")).map_err(said)?;
    let mut rows = 0;
    for mut row in rest[end + 1..].chunks_exact(long) {
        let mut line = String::new();
        for (i, (_, bytes)) in columns.iter().enumerate() {
            let (own, more) = row.split_at(*bytes);
            row = more;
            let mut word = [0; 8];
            word[..*bytes].copy_from_slice(own);
            let _ = write!(line, "{}{}", if i == 0 { "" } else { "," }, u64::from_le_bytes(word));
        }
        writeln!(to, "{line}").map_err(said)?;
        rows += 1;
    }
    Ok(rows)
}

fn name(names: &HashMap<u64, &str>, n: u32) -> String {
    names.get(&u64::from(n)).map_or_else(|| format!("program {n}"), |name| summary::short(name))
}

/// Buffers of the journal that were there at some time: address and bytes, each once.
fn buffers(journal: &Journal) -> BTreeMap<u64, u64> {
    let mut all = BTreeMap::new();
    for kind in ["LargeBuffer", "BufferMade"] {
        for r in journal.rows(kind, ["buffer", "bytes"]) {
            if let [Some(at), Some(bytes)] = r.is {
                let known = all.entry(at as u64).or_insert(0);
                *known = (*known).max(bytes as u64);
            }
        }
    }
    all
}

/// Who had memory bound in the burst of a mark. `at`: an address of the engine's memory in it; none: the largest buffers, each with who had it.
pub fn who(journal: &Journal, beside_journal: &Path, mark: u64, at: Option<u64>) -> Result<String, String> {
    /// Programs told of one buffer, and buffers told of.
    const PROGRAMS: usize = 12;
    const BUFFERS: usize = 40;
    let draws: HashMap<u32, Draw> = read::<Draw>(&beside(beside_journal, mark, "burst"))?.into_iter().map(|d| (d.draw, d)).collect();
    let bound = read::<Bound>(&beside(beside_journal, mark, "bound"))?;
    let frames = draws.values().map(|d| d.frame).collect::<std::collections::HashSet<_>>().len().max(1) as f64;
    let names = summary::burst::names(journal, "drawn by");
    let known = buffers(journal);
    let mut wanted: Vec<(u64, u64)> = match at {
        Some(at) => {
            let (from, bytes) = known.range(..=at).rev().find(|(from, bytes)| at - **from < **bytes).map_or((at, 1), |(from, bytes)| (*from, *bytes));
            vec![(from, bytes)]
        }
        None => known.into_iter().collect(),
    };
    wanted.sort_by_key(|&(at, bytes)| (std::cmp::Reverse(bytes), at));
    wanted.truncate(BUFFERS);
    let mut text = format!("Mark {mark}: {} draws and dispatches in {frames:.0} frames, with {} things bound.\n", draws.len(), bound.len());
    text.push_str("(Times a frame. t: read, u: written, b: constants, r: raw bytes, T and U: by an address alone, S: rays, n: by its number, read or written.)\n");
    for (from, bytes) in wanted {
        let mut by: BTreeMap<(u32, u8), (u64, u64, u64)> = BTreeMap::new();
        for b in bound.iter().filter(|b| b.what == BYTES && b.at < from + bytes && b.at.saturating_add(b.len.max(1)) > from) {
            let Some(d) = draws.get(&b.draw) else { continue };
            let sum = by.entry((d.program, b.letter)).or_insert((0, u64::MAX, 0));
            *sum = (sum.0 + 1, sum.1.min(b.at.max(from)), sum.2.max(b.at.saturating_add(b.len).min(from + bytes)));
        }
        let _ = writeln!(text, "\nBuffer {from:#x}, {:.1} MiB: {}", bytes as f64 / (1 << 20) as f64, if by.is_empty() { "nobody had it bound" } else { "" });
        let mut by: Vec<_> = by.into_iter().collect();
        by.sort_by_key(|(who, sum)| (std::cmp::Reverse(sum.0), *who));
        for ((program, letter), (times, first, end)) in by.iter().take(PROGRAMS) {
            let _ = writeln!(text, "  {:7.1} x {} {}  (+{:#x} to +{:#x})", *times as f64 / frames, char::from(*letter), name(&names, *program), first - from, end - from);
        }
        if by.len() > PROGRAMS {
            let _ = writeln!(text, "  and {} more", by.len() - PROGRAMS);
        }
    }
    Ok(text)
}

/// The seconds before a mark, frame by frame, and which programs did more or less in the last of them than before.
pub fn before(journal: &Journal, beside_journal: &Path, mark: u64) -> Result<String, String> {
    const TOLD: usize = 25;
    let mut draws = read::<Draw>(&beside(beside_journal, mark, "before"))?;
    draws.sort_unstable_by_key(|d| (d.frame, d.time, d.draw));
    let (Some(first), Some(last)) = (draws.first(), draws.last()) else { return Err("nothing was drawn before it".into()) };
    let names = summary::burst::names(journal, "drawn by");
    let seconds = f64::from(last.time.wrapping_sub(first.time)) / 1e6;
    let mut frames: BTreeMap<u32, (u32, u32, u32)> = BTreeMap::new();
    let mut by: HashMap<u32, BTreeMap<u32, u32>> = HashMap::new();
    for d in &draws {
        let f = frames.entry(d.frame).or_insert((d.time, 0, 0));
        *f = if d.work == 6 { (f.0, f.1, f.2 + 1) } else { (f.0, f.1 + 1, f.2) };
        *by.entry(d.program).or_default().entry(d.frame).or_default() += 1;
    }
    let mut text = format!("The {seconds:.1} s before mark {mark}: {} frames, {} draws and dispatches.\n", frames.len(), draws.len());
    // (The first frame is cut off, and so is the last.)
    let whole: Vec<u32> = frames.keys().copied().skip(1).take(frames.len().saturating_sub(2)).collect();
    let late = whole.len() / 5;
    if late > 0 {
        let (early, late) = whole.split_at(whole.len() - late);
        let mean = |of: &BTreeMap<u32, u32>, frames: &[u32]| frames.iter().filter_map(|f| of.get(f)).map(|&n| f64::from(n)).sum::<f64>() / frames.len() as f64;
        let mut changed: Vec<_> = by.iter().map(|(program, of)| (*program, mean(of, early), mean(of, late))).collect();
        changed.sort_by(|a, b| (b.2 - b.1).abs().total_cmp(&(a.2 - a.1).abs()).then(a.0.cmp(&b.0)));
        let _ = writeln!(text, "\nWhat changed most in the last {} frames (times a frame before, then, which):", late.len());
        for (program, was, is) in changed.iter().filter(|c| c.1 != c.2).take(TOLD) {
            let _ = writeln!(text, "  {was:8.1} {is:8.1}  {}", name(&names, *program));
        }
    }
    text.push_str("\nFrame, ms since the one before, draws, dispatches:\n");
    let mut then = None;
    for (frame, (time, draws, dispatches)) in &frames {
        let took = then.map_or(0.0, |then: u32| f64::from(time.saturating_sub(then)) / 1000.0);
        let _ = writeln!(text, "  {frame} {took:7.1} {draws:6} {dispatches:6}");
        then = Some(*time);
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let to = std::env::temp_dir().join(format!("tequila-raw-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&to).unwrap();
        to
    }

    fn save<R: Row>(to: &Path, rows: &[R]) {
        let mut bytes = Vec::new();
        rows.iter().for_each(|r| r.put(&mut bytes));
        assert_eq!(write::<R>(to, [&*bytes].into_iter()).unwrap(), rows.len() as u64);
    }

    #[test]
    fn rows_come_back_as_they_were() {
        let folder = folder("rows");
        let to = folder.join("x.raw");
        let rows = [Bound { draw: 7, letter: b'u', slot: 3, entry: 70_000, what: BYTES, at: 0x2_e922_0000, len: 1 << 33 }, Bound::default()];
        save(&to, &rows);
        assert_eq!(read::<Bound>(&to).unwrap(), rows);
        assert!(read::<Draw>(&to).is_err(), "other columns");
        let mut csv = Vec::new();
        assert_eq!(table(&to, &mut csv).unwrap(), 2);
        assert_eq!(String::from_utf8(csv).unwrap(), "draw,letter,slot,entry,what,at,len\n7,117,3,70000,1,12501254144,8589934592\n0,0,0,0,0,0,0\n");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_buffer_says_who_had_it() {
        use crate::kinds::LargeBuffer;
        let folder = folder("who");
        let path = folder.join("j.tqj");
        let large = |at, bytes| crate::file::tests::raw(5, 1, &LargeBuffer { buffer: at, bytes, there: 1, lived: 0 });
        let mut journal = crate::summary::tests::session(&[large(0x1000, 0x1000), large(0x9000, 0x800)], true);
        journal.later.push((1, "drawn by 4".into(), "cs=0000000000000001 CS_Zero".into()));
        let draw = |draw, frame| Draw { draw, frame, program: 4, work: 6, ..Draw::default() };
        save(&beside(&path, 2, "burst"), &[draw(0, 1), draw(1, 2)]);
        let bound = |draw, at| Bound { draw, letter: b'n', what: BYTES, at, len: 0x10, ..Bound::default() };
        save(&beside(&path, 2, "bound"), &[bound(0, 0x1100), bound(1, 0x1200), bound(1, 0x1ff8), bound(1, 0x2000)]);
        let all = who(&journal, &path, 2, None).unwrap();
        assert!(all.contains("Buffer 0x1000") && all.contains("1.5 x n") && all.contains("(+0x100 to +0x1000)"), "{all}");
        assert!(all.contains("Buffer 0x9000, 0.0 MiB: nobody had it bound"), "{all}");
        let one = who(&journal, &path, 2, Some(0x1fff)).unwrap();
        assert!(one.contains("Buffer 0x1000") && !one.contains("0x9000"), "{one}");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_seconds_before_say_what_changed() {
        let folder = folder("before");
        let path = folder.join("j.tqj");
        let journal = crate::summary::tests::session(&[], true);
        let mut rows = Vec::new();
        for frame in 0..12u32 {
            for draw in 0..if frame >= 9 { 5 } else { 2 } {
                rows.push(Draw { draw, time: frame * 16_000 + draw, frame, program: 1 + u32::from(draw > 1), ..Draw::default() });
            }
        }
        save(&beside(&path, 1, "before"), &rows);
        let text = before(&journal, &path, 1).unwrap();
        assert!(text.contains("12 frames, 33 draws") && text.contains("0.0      3.0  program 2"), "{text}");
        assert!(text.contains("16.0      5      0"), "{text}");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
