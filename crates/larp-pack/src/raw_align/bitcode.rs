//! LLVM 3.7 bitcode as a tree, abbreviations and all: what the HLSL compiler writes as well as what `larp-shader` writes. A record keeps the
//! number of the abbreviation it was written with and goes out with the same one, so a tree nobody changed gives the same bytes.
//!
//! Anything that is not understood is `None`, never a guess.

/// The block that holds abbreviations for other blocks.
const BLOCK_INFO: u64 = 0;
/// In it: the block the abbreviations behind this record are for.
const SET_BLOCK: u64 = 1;
/// Blocks a module nests at most.
const DEEPEST: u32 = 16;
const MAGIC: &[u8] = b"BC\xC0\xDE";
const CHARS: &[u8; 64] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._";

/// How a record without an abbreviation is numbered.
pub(super) const PLAIN: u32 = 3;

/// An operand of an abbreviation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    Literal(u64),
    Fixed(u32),
    Vbr(u32),
    Array,
    Char6,
    Blob,
}

type Abbreviation = Vec<Form>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Block { id: u64, width: u32, items: Vec<Item> },
    Define(Abbreviation),
    Record { by: u32, code: u64, ops: Vec<u64> },
}

impl Item {
    pub(super) fn plain(code: u64, ops: Vec<u64>) -> Self {
        Self::Record { by: PLAIN, code, ops }
    }
}

/// The abbreviations of block info, by block.
type Known = std::collections::BTreeMap<u64, Vec<Abbreviation>>;

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn left(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.at)
    }

    /// The next `n` bits, 32 at the most.
    fn take(&mut self, n: u32) -> Option<u64> {
        if n > 32 || n as usize > self.left() {
            return None;
        }
        let from = &self.data[self.at / 8..];
        let mut word = [0; 8];
        let len = from.len().min(8);
        word[..len].copy_from_slice(&from[..len]);
        let out = (u64::from_le_bytes(word) >> (self.at % 8)) & ((1 << n) - 1);
        self.at += n as usize;
        Some(out)
    }

    fn vbr(&mut self, width: u32) -> Option<u64> {
        let more = 1 << (width - 1);
        let (mut out, mut shift) = (0, 0);
        while shift < 64 {
            let chunk = self.take(width)?;
            let part = chunk & (more - 1);
            if part << shift >> shift != part {
                return None;
            }
            out |= part << shift;
            if chunk & more == 0 {
                return Some(out);
            }
            shift += width - 1;
        }
        None
    }

    /// To the next word; what is skipped has to be nought, for so it is written.
    fn align(&mut self) -> Option<()> {
        let rest = (self.at.next_multiple_of(32) - self.at) as u32;
        (self.take(rest)? == 0).then_some(())
    }

    fn one(&mut self, form: Form) -> Option<u64> {
        match form {
            Form::Literal(v) => Some(v),
            Form::Fixed(n) => self.take(n),
            Form::Vbr(n) => self.vbr(n),
            Form::Char6 => Some(u64::from(CHARS[self.take(6)? as usize])),
            Form::Array | Form::Blob => None,
        }
    }

    fn abbreviation(&mut self) -> Option<Abbreviation> {
        let count = self.vbr(5)?;
        let mut out = Vec::new();
        for _ in 0..count {
            out.push(if self.take(1)? == 1 {
                Form::Literal(self.vbr(8)?)
            } else {
                match self.take(3)? {
                    // (No bits at all where the compiler had one thing to choose from: that is always nought.)
                    1 => Form::Fixed(u32::try_from(self.vbr(5)?).ok().filter(|n| *n <= 32)?),
                    2 => Form::Vbr(u32::try_from(self.vbr(5)?).ok().filter(|n| (2..=32).contains(n))?),
                    3 => Form::Array,
                    4 => Form::Char6,
                    5 => Form::Blob,
                    _ => return None,
                }
            });
        }
        sound(&out).then_some(out)
    }

    fn record(&mut self, by: u32, abbreviation: &[Form]) -> Option<Item> {
        let mut all = Vec::new();
        let mut forms = abbreviation.iter().copied();
        while let Some(form) = forms.next() {
            match form {
                Form::Array => {
                    let (count, of) = (self.vbr(6)?, forms.next()?);
                    let count = usize::try_from(count).ok().filter(|&n| n <= self.left())?;
                    for _ in 0..count {
                        all.push(self.one(of)?);
                    }
                }
                Form::Blob => {
                    let count = usize::try_from(self.vbr(6)?).ok()?;
                    self.align()?;
                    for _ in 0..count {
                        all.push(self.take(8)?);
                    }
                    self.align()?;
                }
                _ => all.push(self.one(form)?),
            }
        }
        let code = *all.first()?;
        all.remove(0);
        Some(Item::Record { by, code, ops: all })
    }

    fn block(&mut self, known: &mut Known, depth: u32) -> Option<Item> {
        if depth >= DEEPEST {
            return None;
        }
        let id = self.vbr(8)?;
        let width = u32::try_from(self.vbr(4)?).ok().filter(|w| (2..=32).contains(w))?;
        self.align()?;
        let words = self.take(32)? as usize;
        let end = self.at.checked_add(words.checked_mul(32)?)?;
        let mut mine = known.get(&id).cloned().unwrap_or_default();
        let (mut items, mut about) = (Vec::new(), None);
        loop {
            match self.take(width)? as u32 {
                0 => {
                    self.align()?;
                    return (self.at == end).then_some(Item::Block { id, width, items });
                }
                1 => items.push(self.block(known, depth + 1)?),
                2 => {
                    let new = self.abbreviation()?;
                    if id == BLOCK_INFO { known.entry(about?).or_default() } else { &mut mine }.push(new.clone());
                    items.push(Item::Define(new));
                }
                PLAIN => {
                    let code = self.vbr(6)?;
                    // (Each takes six bits at least.)
                    let count = usize::try_from(self.vbr(6)?).ok().filter(|&n| n <= self.left() / 6)?;
                    let ops: Vec<u64> = (0..count).map(|_| self.vbr(6)).collect::<Option<_>>()?;
                    if id == BLOCK_INFO && code == SET_BLOCK {
                        about = Some(*ops.first()?);
                    }
                    items.push(Item::plain(code, ops));
                }
                by => items.push(self.record(by, mine.get(by as usize - 4)?)?),
            }
        }
    }
}

/// Whether an array has one plain element behind it and ends the abbreviation, as a blob does, and the code of the record is no list.
fn sound(forms: &[Form]) -> bool {
    let list = forms.iter().position(|f| matches!(f, Form::Array | Form::Blob));
    !forms.is_empty()
        && list.is_none_or(|at| {
            at > 0
                && match forms[at] {
                    Form::Array => at + 2 == forms.len() && !matches!(forms[at + 1], Form::Array | Form::Blob),
                    _ => at + 1 == forms.len(),
                }
        })
}

pub(super) fn read(bitcode: &[u8]) -> Option<Vec<Item>> {
    let mut bits = Bits { data: bitcode.strip_prefix(MAGIC)?, at: 0 };
    let (mut top, mut known) = (Vec::new(), Known::new());
    while bits.left() > 0 {
        if bits.take(2)? != 1 {
            return None;
        }
        top.push(bits.block(&mut known, 0)?);
    }
    Some(top)
}

#[derive(Default)]
struct Out {
    words: Vec<u32>,
    now: u64,
    bits: u32,
}

impl Out {
    /// `v` has to fit `n` bits, which are 32 at the most.
    fn put(&mut self, v: u64, n: u32) -> Option<()> {
        if v >> n != 0 {
            return None;
        }
        self.now |= v << self.bits;
        self.bits += n;
        if self.bits >= 32 {
            self.words.push(self.now as u32);
            self.now >>= 32;
            self.bits -= 32;
        }
        Some(())
    }

    fn vbr(&mut self, mut v: u64, width: u32) -> Option<()> {
        let more = 1 << (width - 1);
        while v >= more {
            self.put(v & (more - 1) | more, width)?;
            v >>= width - 1;
        }
        self.put(v, width)
    }

    fn align(&mut self) {
        if self.bits > 0 {
            self.words.push(self.now as u32);
            (self.now, self.bits) = (0, 0);
        }
    }

    fn one(&mut self, form: Form, v: u64) -> Option<()> {
        match form {
            Form::Literal(l) => (l == v).then_some(()),
            Form::Fixed(n) => self.put(v, n),
            Form::Vbr(n) => self.vbr(v, n),
            Form::Char6 => self.put(CHARS.iter().position(|&c| u64::from(c) == v)? as u64, 6),
            Form::Array | Form::Blob => None,
        }
    }

    fn record(&mut self, forms: &[Form], code: u64, ops: &[u64]) -> Option<()> {
        let mut all = std::iter::once(code).chain(ops.iter().copied());
        let mut forms = forms.iter().copied();
        while let Some(form) = forms.next() {
            match form {
                Form::Array => {
                    let of = forms.next()?;
                    let rest: Vec<u64> = all.by_ref().collect();
                    self.vbr(rest.len() as u64, 6)?;
                    rest.into_iter().try_for_each(|v| self.one(of, v))?;
                }
                Form::Blob => {
                    let rest: Vec<u64> = all.by_ref().collect();
                    self.vbr(rest.len() as u64, 6)?;
                    self.align();
                    rest.into_iter().try_for_each(|v| self.put(v, 8))?;
                    self.align();
                }
                _ => self.one(form, all.next()?)?,
            }
        }
        all.next().is_none().then_some(())
    }

    fn define(&mut self, forms: &[Form]) -> Option<()> {
        self.vbr(forms.len() as u64, 5)?;
        for form in forms {
            let (encoding, width) = match *form {
                Form::Literal(v) => {
                    self.put(1, 1)?;
                    self.vbr(v, 8)?;
                    continue;
                }
                Form::Fixed(n) => (1, Some(n)),
                Form::Vbr(n) => (2, Some(n)),
                Form::Array => (3, None),
                Form::Char6 => (4, None),
                Form::Blob => (5, None),
            };
            self.put(0, 1)?;
            self.put(encoding, 3)?;
            width.map_or(Some(()), |n| self.vbr(n.into(), 5))?;
        }
        Some(())
    }

    fn block(&mut self, known: &mut Known, around: u32, id: u64, width: u32, items: &[Item]) -> Option<()> {
        self.put(1, around)?;
        self.vbr(id, 8)?;
        self.vbr(width.into(), 4)?;
        self.align();
        let at = self.words.len();
        self.words.push(0);
        let mut mine = known.get(&id).cloned().unwrap_or_default();
        let mut about = None;
        for item in items {
            match item {
                Item::Block { id, width: inner, items } => self.block(known, width, *id, *inner, items)?,
                Item::Define(forms) => {
                    self.put(2, width)?;
                    self.define(forms)?;
                    if id == BLOCK_INFO { known.entry(about?).or_default() } else { &mut mine }.push(forms.clone());
                }
                Item::Record { by: PLAIN, code, ops } => {
                    self.put(PLAIN.into(), width)?;
                    self.vbr(*code, 6)?;
                    self.vbr(ops.len() as u64, 6)?;
                    ops.iter().try_for_each(|&op| self.vbr(op, 6))?;
                    if id == BLOCK_INFO && *code == SET_BLOCK {
                        about = Some(*ops.first()?);
                    }
                }
                Item::Record { by, code, ops } => {
                    self.put((*by).into(), width)?;
                    self.record(mine.get((*by as usize).checked_sub(4)?)?, *code, ops)?;
                }
            }
        }
        self.put(0, width)?;
        self.align();
        self.words[at] = u32::try_from(self.words.len() - at - 1).ok()?;
        Some(())
    }
}

pub(super) fn written(top: &[Item]) -> Option<Vec<u8>> {
    let (mut out, mut known) = (Out::default(), Known::new());
    for item in top {
        let Item::Block { id, width, items } = item else { return None };
        out.block(&mut known, 2, *id, *width, items)?;
    }
    out.align();
    Some(MAGIC.iter().copied().chain(out.words.iter().flat_map(|w| w.to_le_bytes())).collect())
}
