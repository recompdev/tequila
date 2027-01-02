//! The file: `journal-<date>.tqj`.
//!
//! It begins with its own description, so that whoever has it needs nothing else: when it began, what ran, what was asked for, the areas, and every
//! kind of record with its fields and their units. Then come blocks, each with its length and a check, so that a file that was cut short, by a crash
//! or a full disk, opens up to its last whole block.
//!
//! `TQJ1`, then blocks: `B`, what it is (a byte), its length and its check (four bytes each, the lowest first), its bytes.
//!
//! * 1, the description: lines of text, their parts between tabs. `began <ms since 1970> <minutes local time is ahead>`; `asked <level> <how often>`;
//!   `fact <what> <text>`; `list <unit> <text of 0> <text of 1> ..`; `area <number> <name> <level>`;
//!   `kind <number> <name> <area> <level> <field:unit:form,..> <in plain words>`. (A line that begins with anything else is for a later reader.)
//! * 2, records: kind, time (ns) and frame as the difference to the one before in the block, the bytes of its fields, the fields.
//! * 3, a fact that came later: time, what, text.
//! * 4, the end: time, records written, records dropped.
//!
//! Numbers are varints: seven bits a byte, the lowest first.
use std::io::{self, Read, Write};

use crate::Area;
use crate::kinds::Entry;
use crate::store::Raw;
use crate::units::{Form, UNKNOWN};

const MAGIC: &[u8; 4] = b"TQJ1";
const BLOCK: u8 = b'B';
const HEAD: u8 = 1;
const RECORDS: u8 = 2;
const FACT: u8 = 3;
const END: u8 = 4;
/// Longer than this is no block of ours.
const LONGEST: u32 = 64 << 20;

/// What a file begins with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Head {
    /// Milliseconds since 1970, and how many minutes local time is ahead of that clock.
    pub began: u64,
    pub ahead: i64,
    pub level: u8,
    pub every: String,
    /// The areas that are written, by number, name and level.
    pub areas: Vec<(u8, String, u8)>,
    pub facts: Vec<(String, String)>,
    /// What the numbers of a unit stand for.
    pub lists: Vec<(String, Vec<String>)>,
}

impl Head {
    /// The areas for a level and some of them.
    pub fn areas_of(level: u8, some: &[Area]) -> Vec<(u8, String, u8)> {
        Area::ALL.iter().map(|&a| (a as u8, a.name().to_owned(), if some.contains(&a) { level } else { 0 })).collect()
    }
}

fn varint(to: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        to.push(n as u8 | 0x80);
        n >>= 7;
    }
    to.push(n as u8);
}

/// Small numbers of either sign as small ones without.
fn zigzag(n: i64) -> u64 {
    (n << 1 ^ n >> 63) as u64
}

fn unzigzag(n: u64) -> i64 {
    (n >> 1) as i64 ^ -((n & 1) as i64)
}

fn take(from: &mut &[u8]) -> Option<u64> {
    let mut n = 0u64;
    for i in 0..10 {
        let (&byte, rest) = from.split_first()?;
        *from = rest;
        n |= u64::from(byte & 0x7f) << (7 * i);
        if byte < 0x80 {
            return Some(n);
        }
    }
    None
}

/// FNV-1a.
fn check(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |sum, &byte| (sum ^ u32::from(byte)).wrapping_mul(0x0100_0193))
}

/// A field as it is written: whole numbers so that small ones are short, and one that nobody knew is the shortest; of the others the zeros at their
/// end go first.
fn packed(form: Form, bits: u64) -> u64 {
    match form {
        Form::Whole => bits.wrapping_add(1),
        Form::Fraction => bits.swap_bytes(),
    }
}

fn unpacked(form: Form, n: u64) -> u64 {
    match form {
        Form::Whole => n.wrapping_sub(1),
        Form::Fraction => n.swap_bytes(),
    }
}

/// Text for a line whose parts lie between tabs.
fn line(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// Writes a journal.
pub struct Writer<W: Write> {
    to: W,
    kinds: &'static [Entry],
    block: Vec<u8>,
    last: [u64; 2],
    pub records: u64,
    pub bytes: u64,
}

impl<W: Write> Writer<W> {
    pub fn new(to: W, head: &Head, kinds: &'static [Entry]) -> io::Result<Writer<W>> {
        let mut text = format!("began\t{}\t{}\nasked\t{}\t{}\n", head.began, head.ahead, head.level, line(&head.every));
        for (number, name, level) in &head.areas {
            text += &format!("area\t{number}\t{}\t{level}\n", line(name));
        }
        for (what, said) in &head.facts {
            text += &format!("fact\t{}\t{}\n", line(what), line(said));
        }
        for (unit, all) in &head.lists {
            let all: Vec<_> = all.iter().map(|one| line(one)).collect();
            text += &format!("list\t{}\t{}\n", line(unit), all.join("\t"));
        }
        for k in kinds {
            let fields: Vec<_> = k.fields.iter().map(|f| format!("{}:{}:{}", f.name, f.unit, f.form.letter())).collect();
            text += &format!("kind\t{}\t{}\t{}\t{}\t{}\t{}\n", k.number, k.name, k.area as u8, k.level, fields.join(","), k.says);
        }
        let mut writer = Writer { to, kinds, block: Vec::new(), last: [0; 2], records: 0, bytes: MAGIC.len() as u64 };
        writer.to.write_all(MAGIC)?;
        writer.block(HEAD, text.as_bytes())?;
        Ok(writer)
    }

    fn block(&mut self, what: u8, bytes: &[u8]) -> io::Result<()> {
        // (One write, so that a program that ends meanwhile leaves all of it or nothing.)
        let mut all = Vec::with_capacity(bytes.len() + 10);
        all.extend([BLOCK, what]);
        all.extend((bytes.len() as u32).to_le_bytes());
        all.extend(check(bytes).to_le_bytes());
        all.extend(bytes);
        self.to.write_all(&all)?;
        self.bytes += all.len() as u64;
        Ok(())
    }

    /// A record, for the next block.
    pub fn record(&mut self, raw: &Raw) {
        let Some(kind) = self.kinds.iter().find(|k| k.number == raw.kind) else { return };
        let to = &mut self.block;
        varint(to, raw.kind.into());
        varint(to, zigzag(raw.time.wrapping_sub(self.last[0]) as i64));
        varint(to, zigzag(raw.frame.wrapping_sub(self.last[1]) as i64));
        self.last = [raw.time, raw.frame];
        // (At most 120 bytes, whose number is one byte.)
        let at = to.len();
        to.push(0);
        for (field, &bits) in kind.fields.iter().zip(&raw.words) {
            varint(to, packed(field.form, bits));
        }
        to[at] = (to.len() - at - 1) as u8;
        self.records += 1;
    }

    /// What there is so far goes to the file.
    pub fn flush(&mut self) -> io::Result<()> {
        if self.block.is_empty() {
            return Ok(());
        }
        let mut block = std::mem::take(&mut self.block);
        self.last = [0; 2];
        let done = self.block(RECORDS, &block);
        block.clear();
        self.block = block;
        done
    }

    /// Something in words that was not known at the beginning, or changed.
    pub fn fact(&mut self, time: u64, what: &str, said: &str) -> io::Result<()> {
        self.flush()?;
        self.block(FACT, format!("{time}\t{}\t{}", line(what), line(said)).as_bytes())
    }

    pub fn end(&mut self, time: u64, dropped: u64) -> io::Result<()> {
        self.flush()?;
        self.block(END, format!("{time}\t{}\t{dropped}", self.records).as_bytes())?;
        self.to.flush()
    }
}

/// A kind of record as a file describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Described {
    pub number: u16,
    pub name: String,
    pub area: u8,
    pub level: u8,
    pub says: String,
    /// Name, unit, form.
    pub fields: Vec<(String, String, Form)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    /// Its place among [`Journal::kinds`].
    pub kind: usize,
    pub time: u64,
    pub frame: u64,
    pub words: Vec<u64>,
}

/// How a file ends that was not cut short.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct End {
    pub time: u64,
    pub written: u64,
    pub dropped: u64,
}

/// A file that was read.
#[derive(Clone, Debug, Default)]
pub struct Journal {
    pub head: Head,
    pub kinds: Vec<Described>,
    pub records: Vec<Record>,
    /// Facts that came later, with their time.
    pub later: Vec<(u64, String, String)>,
    /// None: the game or the PC stopped before it could be closed.
    pub end: Option<End>,
    /// Something at its end was not whole, and is left out.
    pub cut: bool,
    /// Records of kinds the file does not describe.
    pub skipped: u64,
}

impl Journal {
    pub fn read(mut from: impl Read) -> Result<Journal, String> {
        let mut magic = [0; 4];
        from.read_exact(&mut magic).map_err(|e| format!("it cannot be read: {e}"))?;
        if &magic != MAGIC {
            return Err("this is no journal".into());
        }
        let mut journal = Journal::default();
        let mut begun = false;
        loop {
            match block(&mut from) {
                Ok(None) => break,
                Ok(Some((HEAD, bytes))) => {
                    journal.describe(&String::from_utf8_lossy(&bytes));
                    begun = true;
                }
                Ok(Some((RECORDS, bytes))) => journal.cut |= journal.take(&bytes).is_none(),
                Ok(Some((FACT, bytes))) => {
                    let text = String::from_utf8_lossy(&bytes);
                    let mut parts = text.splitn(3, '\t');
                    if let (Some(Ok(time)), Some(what), Some(said)) = (parts.next().map(str::parse), parts.next(), parts.next()) {
                        journal.later.push((time, what.to_owned(), said.to_owned()));
                    }
                }
                Ok(Some((END, bytes))) => {
                    let text = String::from_utf8_lossy(&bytes);
                    let mut parts = text.split('\t').map_while(|n| n.parse().ok());
                    if let (Some(time), Some(written), Some(dropped)) = (parts.next(), parts.next(), parts.next()) {
                        journal.end = Some(End { time, written, dropped });
                    }
                }
                // (From a later version.)
                Ok(Some(_)) => {}
                Err(()) => {
                    journal.cut = true;
                    break;
                }
            }
        }
        if begun { Ok(journal) } else { Err("it was cut short before its description ended".into()) }
    }

    fn describe(&mut self, text: &str) {
        for line in text.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            match parts[..] {
                ["began", at, ahead, ..] => (self.head.began, self.head.ahead) = (at.parse().unwrap_or(0), ahead.parse().unwrap_or(0)),
                ["asked", level, every, ..] => (self.head.level, self.head.every) = (level.parse().unwrap_or(0), every.to_owned()),
                ["area", number, name, level, ..] => {
                    if let (Ok(number), Ok(level)) = (number.parse(), level.parse()) {
                        self.head.areas.push((number, name.to_owned(), level));
                    }
                }
                ["fact", what, said, ..] => self.head.facts.push((what.to_owned(), said.to_owned())),
                ["list", unit, ref all @ ..] => self.head.lists.push((unit.to_owned(), all.iter().map(|&one| one.to_owned()).collect())),
                ["kind", number, name, area, level, fields, says, ..] => {
                    let field = |text: &str| {
                        let mut parts = text.split(':');
                        Some((parts.next()?.to_owned(), parts.next()?.to_owned(), Form::of(parts.next()?)?))
                    };
                    let fields: Option<Vec<_>> = fields.split(',').map(field).collect();
                    if let (Ok(number), Ok(area), Ok(level), Some(fields)) = (number.parse(), area.parse(), level.parse(), fields) {
                        self.kinds.push(Described { number, name: name.to_owned(), area, level, says: says.to_owned(), fields });
                    }
                }
                _ => {}
            }
        }
    }

    /// The records of a block. None: it makes no sense from somewhere on.
    fn take(&mut self, mut bytes: &[u8]) -> Option<()> {
        let mut last = [0u64; 2];
        while !bytes.is_empty() {
            let number = take(&mut bytes)?;
            for n in &mut last {
                *n = n.wrapping_add(unzigzag(take(&mut bytes)?) as u64);
            }
            let long = take(&mut bytes)? as usize;
            let mut own = bytes.get(..long)?;
            bytes = &bytes[long..];
            let Some(kind) = self.kinds.iter().position(|k| u64::from(k.number) == number) else {
                self.skipped += 1;
                continue;
            };
            let words = self.kinds[kind].fields.iter().map(|f| Some(unpacked(f.2, take(&mut own)?))).collect::<Option<_>>()?;
            self.records.push(Record { kind, time: last[0], frame: last[1], words });
        }
        Some(())
    }

    /// The same journal with only what happened from `from` to `to`. What stays from before: what gives a number its name, what says that something is
    /// there, and the last sums of the parts of a frame, from which on they count.
    pub fn stretch(&self, from: u64, to: u64) -> Journal {
        const THERE: [&str; 8] = ["Target", "TargetGone", "LargeBuffer", "PassTime", "PassFrames", "BufferMade", "TextureMade", "TextureIs"];
        let there: Vec<bool> = self.kinds.iter().map(|k| THERE.contains(&&*k.name)).collect();
        let records = self.records.iter().filter(|r| r.time <= to && (r.time >= from || there[r.kind])).cloned().collect();
        let name = |what: &str| crate::summary::NAMES.iter().any(|of| what.starts_with(of));
        let later = self.later.iter().filter(|l| name(&l.1) || (from..=to).contains(&l.0)).map(|l| (l.0.min(to), l.1.clone(), l.2.clone())).collect();
        let end = self.end.map(|end| End { time: end.time.min(to), ..end });
        Journal { head: self.head.clone(), kinds: self.kinds.clone(), records, later, end, cut: self.cut, skipped: self.skipped }
    }

    /// Names for parts of a frame that have only their program's number, from lines that begin with it and end with its name.
    pub fn name_programs(&mut self, lines: &str) {
        let names: std::collections::HashMap<&str, &str> = lines.lines().filter_map(|line| Some((line.split_whitespace().next()?, line.split_whitespace().next_back()?))).collect();
        for (_, what, said) in &mut self.later {
            if what.starts_with("pass ")
                && let Some(name) = said.strip_prefix("cs=").and_then(|number| names.get(number))
            {
                *said = format!("{said} {name}");
            }
        }
    }

    /// The last value of a fact.
    pub fn fact(&self, what: &str) -> Option<&str> {
        let later = self.later.iter().rev().find(|f| f.1 == what).map(|f| &*f.2);
        later.or_else(|| self.head.facts.iter().rev().find(|f| f.0 == what).map(|f| &*f.1))
    }

    /// The records of a kind with some of its fields as numbers: when (ns), in which frame, the fields. What nobody knew, or the file has no field
    /// for, is none.
    pub fn rows<const N: usize>(&self, name: &str, fields: [&str; N]) -> Vec<Row<N>> {
        let Some(kind) = self.kinds.iter().position(|k| k.name == name) else { return Vec::new() };
        let at = fields.map(|field| self.kinds[kind].fields.iter().position(|f| f.0 == field));
        let row = |r: &Record| Row { time: r.time, frame: r.frame, is: at.map(|at| self.number(r, at?)) };
        self.records.iter().filter(|r| r.kind == kind).map(row).collect()
    }

    /// Field `at` of a record as a number.
    pub fn number(&self, record: &Record, at: usize) -> Option<f64> {
        let bits = *record.words.get(at)?;
        match self.kinds[record.kind].fields.get(at)?.2 {
            Form::Whole => (bits != UNKNOWN).then_some(bits as f64),
            Form::Fraction => Some(f64::from_bits(bits)).filter(|v| !v.is_nan()),
        }
    }

    /// When the last thing in it was (ns).
    pub fn lasted(&self) -> u64 {
        let last = self.records.iter().map(|r| r.time).chain(self.later.iter().map(|l| l.0)).max();
        self.end.map(|end| end.time).max(last).unwrap_or(0)
    }
}

/// A record's time, frame and some of its fields.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row<const N: usize> {
    pub time: u64,
    pub frame: u64,
    pub is: [Option<f64>; N],
}

/// The next block. None: there is no more; an error: what is there is not whole.
fn block(from: &mut impl Read) -> Result<Option<(u8, Vec<u8>)>, ()> {
    let mut head = Vec::with_capacity(10);
    from.by_ref().take(10).read_to_end(&mut head).map_err(drop)?;
    if head.is_empty() {
        return Ok(None);
    }
    let &[BLOCK, what, a, b, c, d, e, f, g, h] = &head[..] else { return Err(()) };
    let (long, sum) = (u32::from_le_bytes([a, b, c, d]), u32::from_le_bytes([e, f, g, h]));
    if long > LONGEST {
        return Err(());
    }
    let mut bytes = Vec::new();
    from.by_ref().take(long.into()).read_to_end(&mut bytes).map_err(drop)?;
    if bytes.len() == long as usize && check(&bytes) == sum { Ok(Some((what, bytes))) } else { Err(()) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::kinds::{CardMemory, KINDS, Kind, MOST, Place, kinds};

    pub(crate) fn raw<K: Kind>(time: u64, frame: u64, record: &K) -> Raw {
        let mut raw = Raw { kind: K::NUMBER, fields: K::FIELDS as u16, time, frame, words: [0; MOST] };
        record.words(&mut raw.words);
        raw
    }

    pub(crate) fn head() -> Head {
        Head {
            began: 1_767_100_000_000,
            ahead: 60,
            level: 1,
            every: "1 s".into(),
            areas: Head::areas_of(1, &[Area::Always, Area::Vram]),
            facts: vec![("card".into(), "a card\twith a tab".into())],
            lists: vec![("held".into(), vec!["programs".into(), "textures".into()])],
        }
    }

    fn memory(used: u64) -> CardMemory {
        CardMemory { used, budget: 7616 << 20, beside: 0, beside_budget: 5, moved_out: UNKNOWN }
    }

    pub(crate) fn written(some: impl FnOnce(&mut Writer<&mut Vec<u8>>)) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut writer = Writer::new(&mut bytes, &head(), KINDS).unwrap();
        some(&mut writer);
        assert_eq!(writer.bytes, bytes.len() as u64);
        bytes
    }

    #[test]
    fn what_was_written_is_read() {
        let bytes = written(|w| {
            w.record(&raw(5_000_000_000, 100, &memory(6400 << 20)));
            // (Of two threads the later one may have been first.)
            w.record(&raw(4_999_999_999, 99, &Place { x: -1234.5, y: 0.1, z: f64::NAN, speed: 28.0 }));
            w.flush().unwrap();
            w.fact(6_000_000_000, "settings", "grass_lod = high").unwrap();
            w.record(&raw(7_000_000_000, 140, &memory(0)));
            w.end(8_000_000_000, 3).unwrap();
        });
        let j = Journal::read(&bytes[..]).unwrap();
        assert_eq!(j.head, Head { facts: vec![("card".into(), "a card with a tab".into())], ..head() });
        assert_eq!((j.end, j.cut, j.skipped), (Some(End { time: 8_000_000_000, written: 3, dropped: 3 }), false, 0));
        let mib = |n: u64| Some((n << 20) as f64);
        let rows = j.rows("CardMemory", ["used", "beside", "moved_out", "no such field"]);
        assert_eq!(rows[0], Row { time: 5_000_000_000, frame: 100, is: [mib(6400), Some(0.0), None, None] });
        assert_eq!((rows.len(), rows[1].time, rows[1].is[0]), (2, 7_000_000_000, Some(0.0)));
        let place = j.rows("Place", ["x", "y", "z", "speed"]);
        assert_eq!((place[0].time, place[0].frame, place[0].is), (4_999_999_999, 99, [Some(-1234.5), Some(0.1), None, Some(28.0)]));
        assert_eq!(j.fact("settings"), Some("grass_lod = high"));
        assert_eq!((j.kinds.len(), &*j.kinds[0].name, j.lasted()), (KINDS.len(), KINDS[0].name, 8_000_000_000));
    }

    #[test]
    fn a_file_that_was_cut_short_opens_up_to_its_last_whole_block() {
        let bytes = written(|w| {
            for i in 0..4 {
                w.record(&raw(i, i, &memory(i)));
                w.flush().unwrap();
            }
            w.end(9, 0).unwrap();
        });
        let mut last = usize::MAX;
        for long in (0..bytes.len()).rev() {
            match Journal::read(&bytes[..long]) {
                Ok(j) => {
                    assert!(j.end.is_none() && j.records.len() <= last);
                    last = j.records.len();
                }
                Err(why) => assert!(last == 0 && !why.is_empty(), "{long}: {why}"),
            }
        }
        assert_eq!(last, 0);
        // A byte that is not as it was: what comes before it stays.
        let mut damaged = bytes.clone();
        let at = damaged.len() - 40;
        damaged[at] ^= 0x10;
        let j = Journal::read(&damaged[..]).unwrap();
        assert!(j.cut && (1..4).contains(&j.records.len()));
        assert!(Journal::read(&b"a log"[..]).is_err() && Journal::read(&b""[..]).is_err());
    }

    #[test]
    fn what_a_reader_does_not_know_is_skipped() {
        let bytes = written(|w| {
            // A kind the file's description does not have, a block and a line of a later version.
            w.record(&raw(1, 1, &memory(1)));
            // (Its number is 16,383.)
            let own = [&[0xFFu8, 0x7F, 2, 2, 3][..], &[1, 2, 3]].concat();
            w.block.extend(own);
            w.record(&raw(2, 2, &memory(2)));
            w.flush().unwrap();
            w.block(77, b"something new").unwrap();
            w.block(HEAD, b"weather\train\nfact\tlate\tyes\n").unwrap();
            w.end(9, 0).unwrap();
        });
        let j = Journal::read(&bytes[..]).unwrap();
        assert_eq!((j.records.len(), j.skipped, j.cut, j.fact("late")), (2, 1, false, Some("yes")));
    }

    /// The promise of [`crate::kinds`]: an entry, and one line where it happens.
    #[test]
    fn a_new_kind_needs_its_entry_and_one_line() {
        mod other {
            use super::*;
            use crate::kinds::{Entry, Field};
            use crate::units::{self, Unit};
            kinds! {
                4711 MadeUp World 2 "Birds that were counted" { birds: Count, height: Metres }
            }
        }
        let mut bytes = Vec::new();
        let mut w = Writer::new(&mut bytes, &head(), other::KINDS).unwrap();
        w.record(&raw(1_000_000_000, 7, &other::MadeUp { birds: 12, height: 3.5 }));
        w.end(2_000_000_000, 0).unwrap();
        let j = Journal::read(&bytes[..]).unwrap();
        assert_eq!(j.rows("MadeUp", ["birds", "height"])[0].is, [Some(12.0), Some(3.5)]);
        let csv = crate::csv::of(&j, "MadeUp").unwrap();
        assert!(csv.starts_with("seconds,frame,birds (count),height (m)\n1.000000,7,12,3.5\n"), "{csv}");
        let summary = crate::summary::of(&j);
        assert!(summary.contains("Birds that were counted") && summary.contains("birds"), "{summary}");
    }

    #[test]
    fn numbers_keep_every_bit() {
        for n in [0, 1, 127, 128, 1 << 35, u64::MAX - 1, u64::MAX] {
            let mut bytes = Vec::new();
            varint(&mut bytes, n);
            assert_eq!(take(&mut &bytes[..]), Some(n));
            assert_eq!(unpacked(Form::Whole, packed(Form::Whole, n)), n);
            assert_eq!(unpacked(Form::Fraction, packed(Form::Fraction, n)), n);
            assert_eq!(unzigzag(zigzag(n as i64)), n as i64);
        }
        assert_eq!(take(&mut &[0x80u8; 12][..]), None);
        assert_eq!(packed(Form::Whole, UNKNOWN), 0);
    }
}
