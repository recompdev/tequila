//! No colour is taken of a ray that was not traced.
//!
//! The passes behind the traced reflections read a texel's ray and then, at the same texel, its colour. A ray of all ones is none. Bit 29 marks
//! one that the title sorted out before tracing (`03e3e26783a5799b`, `88def822f75bd744`): nobody writes its colour in this frame, so what
//! stands there is an earlier one's. Nearly everywhere the title asks for the bit before it takes a colour. In one place each, eleven programs
//! ask for all ones alone, and the old colour goes into the picture and into what the next frames keep of it. Here such a ray counts as none
//! there, too: the program does what the title has for a texel without a ray, whose nought is no sample to whoever reads it, and the colour is
//! not read.
//!
//! All ones has bit 29 as well, so one question answers both: `ray << 2`, as a signed number, is above -1 for a ray that was traced and for no
//! other. That is one instruction more, of numbers the program has already. All else stays as it is, to the bit, and where every ray was traced
//! so does the picture. What is changed is the player's own pack, as it is read. A program that has not exactly one such place, or anything
//! that is not known here, runs as it is, and so does the pack's own where the driver refuses ours ([`super::super::pack::Pack::alternate`]).
//!
//! The fault, the eleven programs and the rule for the place are EngineHook's (`dfd0ad8`,
//! `crates/enginehook-shader-tuning/src/corrections/untraced_rays.rs`, GPL-3.0-or-later), which names VK, TibixDev and iceboerg00 (larp-amd) as
//! those who found it. A twelfth program, `9a33a94e28209a2f`, has the same from the translator, after larp-amd #720.
//!
//! `LARP_PC_UNTRACED_RAYS=0`: the pack's own run, to compare.
use std::borrow::Cow;
use std::ops::Range;
use std::sync::{Mutex, OnceLock, PoisonError};

use super::super::compiled;
use super::super::desc::Stage;
use super::super::fast::Map;
use super::{
    ATTACHMENTS, CONSTANTS, Container, DXIL, Edits, FUNCTION, HASH, METADATA, MODULE, Module, SYMBOLS, TYPES, What, integer, part, put, whole, word,
};

/// Six that make the reflections larger, four that lay them over those of the frames before, and the blur of the water's.
const PROGRAMS: [u64; 11] = [
    0x1069_ceb5_74bc_92ca, 0x3499_2f2b_65a7_89a5, 0x441c_0b39_40dd_fa2d, 0x5bd8_c98d_531f_1ffb, 0x70b2_05a9_bd63_b9f0, 0xa1e3_9804_6e06_4c21,
    0xb1ef_93ea_4cf2_4e66, 0xc2e7_9432_ea3a_a5fe, 0xc6e2_5bcb_f786_246b, 0xcdaa_46da_629c_a631, 0xefa0_8e9c_39dd_660b,
];
/// Another one when something here changes what comes out.
const VERSION: &[u8] = b"no colour of rays that were not traced 1";
const NOT_TRACED: i64 = 29;

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::super::dlss_inputs::says("LARP_PC_UNTRACED_RAYS"))
}

/// Another name while these run ([`super::super::pack::ours`]).
pub(in super::super) fn named(base: compiled::Name) -> compiled::Name {
    named_with(base, enabled())
}

fn named_with(base: compiled::Name, enabled: bool) -> compiled::Name {
    if enabled { compiled::name(base, VERSION) } else { base }
}

/// What runs in the place of `code`, which a pack has for program `hash`.
pub(in super::super) fn of(hash: u64, stage: Stage, code: &[u8]) -> Option<&'static [u8]> {
    of_with(hash, stage, code, enabled())
}

fn of_with(hash: u64, stage: Stage, code: &[u8], enabled: bool) -> Option<&'static [u8]> {
    /// By the sum of what the pack has. (A handful of programs, made once and kept: whoever has the code keeps it as long as it likes.)
    static MADE: Mutex<Option<Map<[u8; 32], Option<&'static [u8]>>>> = Mutex::new(None);
    if !enabled || stage != Stage::Compute || PROGRAMS.binary_search(&hash).is_err() {
        return None;
    }
    let key = *blake3::hash(code).as_bytes();
    let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    *made.get_or_insert_default().entry(key).or_insert_with(|| {
        let new = guarded(code);
        match &new {
            Some(_) => tracing::info!("PC renderer: {hash:016x} takes no colour of rays that were not traced"),
            None => tracing::warn!("PC renderer: {hash:016x} is another program than the one known: it runs as the pack has it"),
        }
        new.map(|new| &*new.leak())
    })
}

/// The container with the question for bit 29.
fn guarded(code: &[u8]) -> Option<Vec<u8>> {
    let container = Container::parse(code)?;
    let old = part(&container, DXIL)?;
    if word(old, 16)? != 16 || (word(old, 20)? as usize).checked_add(24)? != old.len() {
        return None;
    }
    let module = Module::parse(&old[24..])?;
    let body = Body::read(&module)?;
    let bits = module.with(&body.asking(&body.place()?)?)?;
    let mut dxil = old[..24].to_vec();
    put(&mut dxil, 4, ((24 + bits.len()) / 4) as u32);
    put(&mut dxil, 20, bits.len() as u32);
    dxil.extend(bits);
    let parts = container.parts.iter().map(|p| {
        let data = match p.fourcc {
            DXIL => Cow::Borrowed(&dxil[..]),
            // None, as in every translation.
            HASH => Cow::Owned(vec![0; p.data.len()]),
            _ => Cow::Borrowed(p.data),
        };
        (p.fourcc, data)
    });
    Some(whole(&parts.collect::<Vec<_>>()))
}

// The instructions that are looked into.
const BINARY: u64 = 2;
const CAST: u64 = 3;
const BRANCH: u64 = 11;
const PHI: u64 = 16;
const EXTRACT: u64 = 26;
const COMPARE: u64 = 28;
const CALL: u64 = 34;
const SHIFT_LEFT: u64 = 7;
const BITCAST: u64 = 11;
const EQUAL: u64 = 32;
const NOT_EQUAL: u64 = 33;
const ABOVE: u64 = 38;
const NOT_BELOW: u64 = 39;
const BELOW: u64 = 40;
const NOT_ABOVE: u64 = 41;

/// An instruction.
struct Line {
    item: usize,
    /// The number of the value made next: operands count back from it.
    next: u64,
    /// The basic block it stands in.
    block: u64,
}

/// The question that is short of a bit.
struct Place {
    /// The comparison among the lines.
    line: usize,
    ray: u64,
    /// Whether the ray is the first of the two compared.
    first: bool,
}

/// The one function of a program, and what it names.
struct Body<'a> {
    module: &'a Module<'a>,
    functions: Map<u64, String>,
    /// The constants of 32 bits.
    numbers: Map<u64, i64>,
    lines: Vec<Line>,
    /// The line that makes a value.
    makes: Map<u64, usize>,
}

/// The operands of an instruction that count back from the value made next, but for those of [`PHI`]. `None`: it is not known here.
fn counted(record: &[u64]) -> Option<Range<usize>> {
    let end = match record {
        [CAST | 20 | EXTRACT, _, ..] | [10, _] => 2,
        [BINARY | COMPARE | 38 | 44, _, _, ..] => 3,
        [29 | 46, _, _, _, ..] => 4,
        // Its type and how the places are meant stand in front.
        [43, _, _, _, ..] => return Some(3..record.len()),
        // The type of the function is said, and nothing of fast arithmetic, which would stand in front of it.
        [CALL, _, flags, _, _, ..] if flags >> 15 & 1 != 0 && flags >> 17 & 1 == 0 => return Some(4..record.len()),
        [BRANCH, _] | [10 | 15] | [19, ..] => return Some(0..0),
        [BRANCH, _, _, _] => return Some(3..4),
        // The cases are named by their own numbers.
        [12, _, _, _, ..] => return Some(2..3),
        _ => return None,
    };
    Some(1..end)
}

/// How far back an operand of [`PHI`] lies.
fn signed(back: u64) -> i64 {
    let far = (back >> 1) as i64;
    if back & 1 == 0 { far } else { -far }
}

fn unsigned(back: i64) -> u64 {
    back.unsigned_abs() << 1 | u64::from(back < 0)
}

impl<'a> Body<'a> {
    /// Counts the values as a reader of the module does.
    fn read(module: &'a Module<'a>) -> Option<Self> {
        let mut body = Self { module, functions: Map::default(), numbers: Map::default(), lines: Vec::new(), makes: Map::default() };
        let mut types: Vec<usize> = Vec::new();
        let (mut inside, mut bodies) = (false, 0);
        let (mut next, mut kind, mut block) = (0u64, 0, 0);
        for (i, item) in module.items.iter().enumerate() {
            if let (What::Enter | What::Leave, FUNCTION) = (&item.what, item.block) {
                inside = matches!(item.what, What::Enter);
                bodies += usize::from(inside);
            }
            let of = |kind: u64| Some(module.record(*types.get(kind as usize)?));
            match (item.block, module.record(i)) {
                (_, []) => {}
                // Their number, and the name of the structure that follows.
                (TYPES, [1 | 19, ..]) => {}
                (TYPES, _) => types.push(i),
                (MODULE, [1, version @ ..]) if version != [1] => return None,
                (MODULE, [7 | 9 | 14, ..]) => next += 1,
                (MODULE, [8, kind, _, declared, ..]) => {
                    // A function with a body takes nothing: its values start with its constants.
                    if *declared == 0 && of(*kind)?.len() != 3 {
                        return None;
                    }
                    next += 1;
                }
                (CONSTANTS, [1, of]) => kind = *of,
                (CONSTANTS, r) => {
                    if let (Some([7, 32]), Some(value)) = (of(kind), integer(r)) {
                        body.numbers.insert(next, value);
                    }
                    next += 1;
                }
                (METADATA, _) if inside => return None,
                (SYMBOLS, [1, value, text @ ..]) if !inside => {
                    body.functions.insert(*value, text.iter().map(|&c| char::from(c as u8)).collect());
                }
                // The number of blocks, and places in a source.
                (FUNCTION, [1 | 33 | 35, ..]) => {}
                (FUNCTION, r) => {
                    let makes = match r {
                        [CALL, _, _, kind, _, ..] => {
                            let &[21, _, returns, ..] = of(*kind)? else { return None };
                            of(returns)? != [2]
                        }
                        [code, ..] => ![10, BRANCH, 12, 15, 44].contains(code),
                        [] => return None,
                    };
                    // (What counts forward would have a type beside it.)
                    if r[0] != PHI && !r[counted(r)?].iter().all(|&back| (1..=next).contains(&back)) {
                        return None;
                    }
                    if makes {
                        body.makes.insert(next, body.lines.len());
                    }
                    body.lines.push(Line { item: i, next, block });
                    next += u64::from(makes);
                    block += u64::from(matches!(r[0], 10 | BRANCH | 12 | 15));
                }
                _ => {}
            }
        }
        (bodies == 1).then_some(body)
    }

    fn record(&self, line: &Line) -> &'a [u64] {
        self.module.record(line.item)
    }

    /// The values an instruction takes.
    fn takes(&self, line: &Line) -> Vec<u64> {
        let r = self.record(line);
        match r[0] {
            PHI => r.iter().skip(2).step_by(2).map(|&back| line.next.wrapping_add_signed(-signed(back))).collect(),
            _ => counted(r).map_or_else(Vec::new, |places| r[places].iter().map(|back| line.next - back).collect()),
        }
    }

    /// The level and the place of a texture that a line loads from, and the function's name.
    fn loads(&self, line: &Line) -> Option<([u64; 4], &str)> {
        let [CALL, ..] = self.record(line) else { return None };
        let takes = self.takes(line);
        let name = self.functions.get(takes.first()?)?.strip_prefix("dx.op.textureLoad.")?;
        // (The function, the operation and the texture stand in front.)
        Some((takes.get(3..7)?.try_into().ok()?, name))
    }

    /// The texel whose first word `value` is.
    fn texel(&self, value: u64) -> Option<[u64; 4]> {
        let line = |value: u64| Some(&self.lines[*self.makes.get(&value)?]);
        let mut from = line(value)?;
        if let &[CAST, back, _, BITCAST] = self.record(from) {
            from = line(from.next - back)?;
        }
        let &[EXTRACT, back, 0] = self.record(from) else { return None };
        Some(self.loads(line(from.next - back)?)?.0)
    }

    /// Whether the program looks at the bit of `ray` anywhere.
    fn asks(&self, ray: u64) -> bool {
        self.lines.iter().map(|line| self.takes(line)).any(|takes| {
            let bit = |value| self.numbers.get(value).is_some_and(|&n| n == NOT_TRACED || n == 1 << NOT_TRACED);
            takes.contains(&ray) && takes.iter().any(bit)
        })
    }

    /// The question whether a line compares a ray with none, and reads its colour where it is one, without a look at the bit.
    fn short(&self, at: usize) -> Option<Place> {
        let line = &self.lines[at];
        let &[COMPARE, _, _, how @ (EQUAL | NOT_EQUAL)] = self.record(line) else { return None };
        let takes = self.takes(line);
        let none = |value| self.numbers.get(value) == Some(&-1);
        let (ray, first) = match [none(&takes[0]), none(&takes[1])] {
            [false, true] => (takes[0], true),
            [true, false] => (takes[1], false),
            _ => return None,
        };
        let texel = self.texel(ray)?;
        // The answer goes to one branch and nowhere else.
        let mut users = self.lines.iter().filter(|l| self.takes(l).contains(&line.next));
        let (Some(branch), None) = (users.next(), users.next()) else { return None };
        let &[BRANCH, yes, no, _] = self.record(branch) else { return None };
        let arm = if how == NOT_EQUAL { yes } else { no };
        let colour = |l: &Line| l.block == arm && self.loads(l) == Some((texel, "f32"));
        (self.lines.iter().any(colour) && !self.asks(ray)).then_some(Place { line: at, ray, first })
    }

    /// The one place of the program.
    fn place(&self) -> Option<Place> {
        let mut all = (0..self.lines.len()).filter_map(|at| self.short(at));
        all.next().filter(|_| all.next().is_none())
    }

    /// The changes to the bitcode: a value is made in front of the comparison, so every one from there on has the number behind its own.
    fn asking(&self, place: &Place) -> Option<Edits> {
        let two = *self.numbers.iter().filter(|n| *n.1 == 2).map(|n| n.0).min()?;
        let new = self.lines[place.line].next;
        let mut edits = Edits::default();
        for (n, line) in self.lines.iter().enumerate() {
            let (old, behind) = (self.record(line), n >= place.line);
            let mut r = old.to_vec();
            if r[0] == PHI {
                for back in r.iter_mut().skip(2).step_by(2) {
                    let far = signed(*back);
                    let moves = line.next.wrapping_add_signed(-far) >= new;
                    *back = unsigned(far.wrapping_add(i64::from(behind) - i64::from(moves)));
                }
            } else if behind {
                r[counted(old)?].iter_mut().filter(|back| line.next - **back < new).for_each(|back| *back += 1);
            } else if self.takes(line).iter().any(|&value| value >= new) {
                return None;
            }
            let mut all = Vec::with_capacity(1);
            if n == place.line {
                all.push(vec![BINARY, new.checked_sub(place.ray)?, new.checked_sub(two)?, SHIFT_LEFT]);
                r[if place.first { 1 } else { 2 }] = 1;
                r[3] = match (r[3], place.first) {
                    (NOT_EQUAL, true) => ABOVE,
                    (NOT_EQUAL, false) => BELOW,
                    (_, true) => NOT_ABOVE,
                    (_, false) => NOT_BELOW,
                };
            }
            if r != old {
                all.push(r);
                edits.insert(line.item, all);
            }
        }
        // What names a value, or an instruction, by its own number.
        let mut inside = false;
        for (i, item) in self.module.items.iter().enumerate() {
            if let (What::Enter | What::Leave, FUNCTION) = (&item.what, item.block) {
                inside = matches!(item.what, What::Enter);
            }
            let mut r = self.module.record(i).to_vec();
            let moves = match (item.block, &r[..]) {
                (SYMBOLS, [1, value, ..]) => inside && *value >= new,
                (ATTACHMENTS, [_, line, ..]) => r.len() % 2 == 0 && *line >= place.line as u64,
                _ => false,
            };
            if moves {
                r[1] = r[1].wrapping_add(1);
                edits.insert(i, vec![r]);
            }
        }
        Some(edits)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Out, text};
    use super::*;

    const RAY: u64 = PROGRAMS[0];

    fn write(out: &mut Out, block: u32, records: &[Vec<u64>], inner: &[(u32, Vec<Vec<u64>>)], outer: u32) {
        out.fixed(1, outer);
        out.vbr(block.into(), 8);
        out.vbr(4, 4);
        out.align();
        let at = out.bytes.len();
        out.fixed(0, 32);
        let (front, behind) = inner.split_at(inner.len().min(1));
        front.iter().for_each(|(block, records)| write(out, *block, records, &[], 4));
        records.iter().for_each(|r| out.record(r, 4));
        behind.iter().for_each(|(block, records)| write(out, *block, records, &[], 4));
        out.fixed(0, 4);
        out.align();
        let words = (out.bytes.len() - at) / 4 - 1;
        put(&mut out.bytes, at, words as u32);
    }

    /// How the program of [`program`] is written.
    #[derive(Clone, Copy)]
    struct Written {
        how: u64,
        /// The ray is the first of the two compared.
        first: bool,
        /// It is loaded as a real number and taken for what it is.
        cast: bool,
        /// It asks for the bit itself.
        asks: bool,
        /// How many times it does all this.
        times: u64,
    }

    const USUAL: Written = Written { how: NOT_EQUAL, first: false, cast: false, asks: false, times: 1 };

    /// Loads a ray and, where it is one, its colour, twice around a loop that keeps what it had; returns 7 more than the last colour, or than nought.
    fn program(w: Written) -> Vec<u8> {
        // 0 void, 1 i32, 2 float, 3 the program, 4 a load's result, 5 and 6 the loads, 7 and 8 i1 and what an end calls.
        let load = vec![21, 0, 4, 1, 1, 1, 1, 1, 1];
        let types = [vec![2], vec![7, 32], vec![3], vec![21, 0, 0], vec![18, 0, 1, 1], load, vec![7, 1], vec![21, 0, 0, 1]];
        // Values 0 to 3 are the functions; 4 on are the constants.
        let constants = [66u64, 0, 2, 7, 29, 1 << 29, 1].map(|n| if n == 0 { vec![2] } else { vec![4, n * 2] });
        let constants: Vec<_> = [vec![1, 1]].into_iter().chain(constants).chain([vec![4, 3]]).collect();
        let [load, nought, two, seven, mark, bit, one, none] = [4u64, 5, 6, 7, 8, 9, 10, 11];
        let mut body = vec![vec![1, 2 + 3 * w.times + 1]];
        let mut next = 12;
        body.push(vec![BRANCH, 1]);
        // Block 1: how often it went round, and what it had the last time, which is made far behind.
        let (round, had) = (next, next + 1);
        let (rounds_at, had_at) = (body.len(), body.len() + 1);
        body.extend([vec![], vec![]]);
        next += 2;
        let mut colour = had;
        for n in 0..w.times {
            let at = |next: u64| [next - load, next - load, next - two, next - round, next - seven, next - nought];
            let call = |next: u64, function: u64| [&[CALL, 0, 1 << 15, 5, next - function][..], &at(next)].concat();
            body.push(call(next, if w.cast { 2 } else { 1 }));
            body.push(vec![EXTRACT, 1, 0]);
            next += 2;
            if w.cast {
                body.push(vec![CAST, 1, 1, BITCAST]);
                next += 1;
            }
            let ray = next - 1;
            if w.asks {
                body.push(vec![BINARY, next - ray, next - bit, 10]);
                next += 1;
            }
            // (A line that makes nothing right in front of the comparison.)
            body.push(vec![CALL, 0, 1 << 15, 7, next - 3, next - mark]);
            let operands = if w.first { [next - ray, next - none] } else { [next - none, next - ray] };
            body.push(vec![COMPARE, operands[0], operands[1], w.how]);
            next += 1;
            let blocks = [2 + 3 * n, 3 + 3 * n];
            let [read, skip] = if w.how == NOT_EQUAL { blocks } else { [blocks[1], blocks[0]] };
            body.push(vec![BRANCH, blocks[0], blocks[1], 1]);
            let arm = |body: &mut Vec<Vec<u64>>, next: &mut u64| {
                body.push(call(*next, 2));
                body.push(vec![EXTRACT, 1, 0]);
                *next += 2;
                body.push(vec![BRANCH, 4 + 3 * n]);
                *next - 1
            };
            let read_value;
            if read < skip {
                read_value = arm(&mut body, &mut next);
                body.push(vec![BRANCH, 4 + 3 * n]);
            } else {
                body.push(vec![BRANCH, 4 + 3 * n]);
                read_value = arm(&mut body, &mut next);
            }
            body.push(vec![PHI, 1, unsigned((next - read_value) as i64), read, unsigned((next - nought) as i64), skip]);
            colour = next;
            next += 1;
        }
        let out = 1 + 3 * w.times + 1;
        body.push(vec![BINARY, next - round, next - one, 0]);
        next += 1;
        body.push(vec![COMPARE, 1, next - two, 36]);
        next += 1;
        body.push(vec![BRANCH, 1, out, 1]);
        body.push(vec![BINARY, next - colour, next - seven, 0]);
        next += 1;
        body.push(vec![10, 1]);
        let from = out - 1;
        body[rounds_at] = vec![PHI, 1, unsigned((round - nought) as i64), 0, unsigned(round as i64 - (next as i64 - 3)), from];
        body[had_at] = vec![PHI, 1, unsigned((had - nought) as i64), 0, unsigned(had as i64 - colour as i64), from];
        let last = body.len() as u64 - 2;
        let symbols = vec![vec![1, next - 1, 65], vec![2, 1, 66]];
        let attached = vec![vec![11, 0, 0, 0], vec![11, last, 0, 0], vec![11, 0, 0]];

        let mut code = Out::default();
        code.fixed(0xdec0_4342, 32);
        let functions = [vec![1, 1], vec![8, 3, 0, 0, 0], vec![8, 5, 0, 1, 0], vec![8, 5, 0, 1, 0], vec![8, 7, 0, 1, 0]];
        let names = ["main", "dx.op.textureLoad.i32", "dx.op.textureLoad.f32", "dx.op.barrier"];
        let names: Vec<_> = names.iter().enumerate().map(|(n, name)| [vec![1, n as u64], text(name)].concat()).collect();
        // The module by hand: its function has blocks of its own.
        code.fixed(1, 2);
        code.vbr(MODULE.into(), 8);
        code.vbr(4, 4);
        code.align();
        let at = code.bytes.len();
        code.fixed(0, 32);
        write(&mut code, TYPES, &types, &[], 4);
        functions.iter().for_each(|r| code.record(r, 4));
        write(&mut code, SYMBOLS, &names, &[], 4);
        write(&mut code, FUNCTION, &body, &[(CONSTANTS, constants), (SYMBOLS, symbols), (ATTACHMENTS, attached)], 4);
        code.fixed(0, 4);
        code.align();
        let words = (code.bytes.len() - at) / 4 - 1;
        put(&mut code.bytes, at, words as u32);
        let size = code.bytes.len() as u32;
        let head: Vec<u8> = [0x5_0066, 6 + size / 4, 0x4c49_5844, 0x106, 16, size].iter().flat_map(|w: &u32| w.to_le_bytes()).collect();
        whole(&[(HASH, vec![1; 20].into()), (DXIL, [head, code.bytes].concat().into())])
    }

    fn parsed(code: &[u8]) -> Module<'_> {
        Module::parse(&part(&Container::parse(code).unwrap(), DXIL).unwrap()[24..]).unwrap()
    }

    /// Runs it over the rays of the two rounds; a texel's colour is its ray and 1000 more. What it returns, and how many colours it read.
    fn run(code: &[u8], rays: [u32; 2]) -> (u32, usize) {
        let module = parsed(code);
        let body = Body::read(&module).unwrap();
        let mut values: Map<u64, u32> = body.numbers.iter().map(|(&v, &n)| (v, n as u32)).collect();
        let (mut line, mut before, mut read) = (0, 0, 0);
        loop {
            let l = &body.lines[line];
            let (r, takes) = (body.record(l), body.takes(l));
            let value = |n: usize| values[&takes[n]];
            let go = |block: u64| body.lines.iter().position(|l| l.block == block).unwrap();
            let mut made = None;
            line += 1;
            match r[0] {
                CALL => {
                    let ray = || rays[value(4) as usize];
                    match body.functions[&takes[0]].rsplit('.').next().unwrap() {
                        // (A ray that is loaded as a real number is so by the same function as the colour, and before it.)
                        "f32" if body.lines[line..].iter().take(2).any(|l| body.record(l)[0] == CAST) => made = Some(ray()),
                        "f32" => (made, read) = (Some(ray().wrapping_add(1000)), read + 1),
                        "i32" => made = Some(ray()),
                        _ => assert_eq!(value(1), 29),
                    }
                }
                EXTRACT | CAST => made = Some(value(0)),
                BINARY => made = Some(match r[3] {
                    0 => value(0).wrapping_add(value(1)),
                    SHIFT_LEFT => value(0) << value(1),
                    10 => value(0) & value(1),
                    other => panic!("{other}"),
                }),
                COMPARE => {
                    let (a, b) = (value(0), value(1));
                    let (x, y) = (a as i32, b as i32);
                    made = Some(match r[3] {
                        EQUAL => a == b,
                        NOT_EQUAL => a != b,
                        36 => a < b,
                        ABOVE => x > y,
                        NOT_BELOW => x >= y,
                        BELOW => x < y,
                        NOT_ABOVE => x <= y,
                        other => panic!("{other}"),
                    }.into());
                }
                PHI => {
                    let from = r.iter().skip(3).step_by(2).position(|&b| b == before).unwrap();
                    made = Some(value(from));
                }
                BRANCH => {
                    before = l.block;
                    line = go(if r.len() == 2 || value(0) != 0 { r[1] } else { r[2] });
                }
                10 => return (value(0), read),
                other => panic!("{other}"),
            }
            if let Some(made) = made {
                values.insert(l.next, made);
            }
        }
    }

    fn all_ways() -> impl Iterator<Item = Written> {
        [EQUAL, NOT_EQUAL].into_iter().flat_map(|how| {
            [false, true].into_iter().flat_map(move |first| [false, true].map(|cast| Written { how, first, cast, ..USUAL }))
        })
    }

    #[test]
    fn a_ray_that_was_not_traced_counts_as_none() {
        const UNTRACED: u32 = 1 << NOT_TRACED;
        for w in all_ways() {
            let title = program(w);
            let ours = of_with(RAY, Stage::Compute, &title, true).unwrap();
            for (ray, is_one, traced) in [
                (5, true, true),
                (0, true, true),
                (1 << 31, true, true),
                (3 << 30 | 9, true, true),
                (!UNTRACED, true, true),
                (UNTRACED, true, false),
                (5 | UNTRACED, true, false),
                (u32::MAX - 1, true, false),
                (u32::MAX, false, false),
            ] {
                for other in [6, u32::MAX] {
                    let had = |ray: u32, read: bool| if read { ray.wrapping_add(1000).wrapping_add(7) } else { 7 };
                    let more = usize::from(other == 6);
                    assert_eq!(run(&title, [other, ray]), (had(ray, is_one), more + usize::from(is_one)), "{ray:#x}");
                    assert_eq!(run(ours, [other, ray]), (had(ray, traced), more + usize::from(traced)), "{ray:#x}");
                    // (The first round's colour is made in front of the place, as the second sees it.)
                    assert_eq!(run(ours, [ray, other]), (had(other, other == 6), more + usize::from(traced)), "{ray:#x}");
                }
            }
        }
    }

    /// Every instruction, with its values by where they are made and not by how far back; the comparison aside.
    fn told(code: &[u8]) -> (Vec<Vec<u64>>, Vec<Vec<u64>>) {
        assert_eq!(code[4..20], super::super::digest(code));
        let module = parsed(code);
        let body = Body::read(&module).unwrap();
        // Ours has one line more, which is left out here.
        let place = body.place().map(|p| p.line);
        let more = (0..body.lines.len()).filter(|_| place.is_none()).find(|&n| asks_shifted(&body, n));
        let compared = place.or(more.map(|m| m + 1)).unwrap();
        // (Lines and what else has a number are told apart.)
        let line_of = |value: u64| body.makes.get(&value).map_or(value, |&n| 1 << 32 | (n - usize::from(more.is_some_and(|m| n > m))) as u64);
        let lines = body.lines.iter().enumerate().filter(|(n, _)| Some(*n) != more).map(|(n, l)| {
            let r = body.record(l);
            if n == compared {
                return vec![COMPARE];
            }
            let mut plain = r.to_vec();
            let takes: Vec<u64> = body.takes(l).into_iter().map(line_of).collect();
            match r[0] {
                PHI => plain.iter_mut().skip(2).step_by(2).zip(&takes).for_each(|(p, &t)| *p = t),
                _ => plain[counted(r).unwrap()].iter_mut().zip(&takes).for_each(|(p, &t)| *p = t),
            }
            plain
        });
        let lines = lines.collect();
        let rest = (0..module.items.len()).filter(|&i| !matches!(module.items[i].block, FUNCTION | SYMBOLS | ATTACHMENTS));
        (lines, rest.map(|i| module.record(i).to_vec()).collect())
    }

    /// Whether line `n` moves a value two bits up for a comparison with -1 right behind it.
    fn asks_shifted(body: &Body, n: usize) -> bool {
        let line = &body.lines[n];
        let &[BINARY, _, two, SHIFT_LEFT] = body.record(line) else { return false };
        let next = &body.lines[n + 1];
        body.numbers.get(&(line.next - two)) == Some(&2)
            && matches!(body.record(next), [COMPARE, _, _, ABOVE..=NOT_ABOVE])
            && body.takes(next).contains(&line.next)
            && body.takes(next).iter().any(|v| body.numbers.get(v) == Some(&-1))
    }

    #[test]
    fn nothing_else_changes() {
        for w in all_ways() {
            let title = program(w);
            let ours = guarded(&title).unwrap();
            assert_eq!(told(&title), told(&ours));
            // It has no such place any more, and its own sum of the program is gone.
            assert!(guarded(&ours).is_none());
            assert_eq!(part(&Container::parse(&ours).unwrap(), HASH).unwrap(), [0; 20]);

            // What is named by its number is still the same.
            let named = |code: &[u8]| {
                let module = &parsed(code);
                let body = Body::read(module).unwrap();
                let records = |block: u32| {
                    let of = (0..module.items.len()).filter(move |&i| module.items[i].block == block);
                    of.map(|i| module.record(i).to_vec())
                };
                let symbols: Vec<_> = records(SYMBOLS).filter(|r| r.len() == 3).collect();
                let attached: Vec<_> = records(ATTACHMENTS).filter(|r| !r.is_empty()).collect();
                assert_eq!(symbols, [vec![1, body.lines[body.lines.len() - 2].next, 65], vec![2, 1, 66]]);
                assert_eq!(attached, [vec![11, 0, 0, 0], vec![11, body.lines.len() as u64 - 1, 0, 0], vec![11, 0, 0]]);
            };
            named(&title);
            named(&ours);
        }
    }

    #[test]
    fn a_program_that_is_not_as_known_stays_as_it_is() {
        assert!(guarded(&program(Written { asks: true, ..USUAL })).is_none(), "it asks itself");
        assert!(guarded(&program(Written { times: 2, ..USUAL })).is_none(), "two places");
        let title = program(USUAL);
        assert!(guarded(&title[..title.len() - 4]).is_none(), "cut short");
        for at in (36..title.len()).step_by(4) {
            let mut broken = title.clone();
            broken[at] ^= 0x15;
            // (Whatever it is, nothing panics.)
            _ = guarded(&broken);
        }
        assert!(guarded(&[]).is_none());
        assert!(guarded(b"DXBC").is_none());
    }

    #[test]
    fn the_switch_and_the_list_say_which_programs_take_part() {
        let title = program(USUAL);
        assert!(PROGRAMS.is_sorted());
        for hash in PROGRAMS {
            assert!(of_with(hash, Stage::Compute, &title, true).is_some(), "{hash:016x}");
            assert!(of_with(hash, Stage::Compute, &title, false).is_none(), "{hash:016x}");
            assert!(of_with(hash, Stage::Pixel, &title, true).is_none(), "{hash:016x}");
        }
        assert!(of_with(7, Stage::Compute, &title, true).is_none());
        // Made once: whoever asks again gets the same.
        let [a, b] = [0, 1].map(|n| of_with(PROGRAMS[n], Stage::Compute, &title, true).unwrap().as_ptr());
        assert_eq!(a, b);
        let base = compiled::NAMELESS;
        assert_eq!(named_with(base, false), base);
        assert_ne!(named_with(base, true), base);
    }

    #[test]
    fn the_pack_hands_it_out_and_keeps_its_own() {
        use super::super::super::bindings::tests::{COMPUTE, Data};
        let (title, binds) = (program(USUAL), Data::of(COMPUTE).written());
        let other = PROGRAMS[0] + 1;
        let programs = [RAY, other].map(|hash| (hash, 3, 0, binds.clone(), title.clone()));
        let pack = super::super::super::pack::tests::pack("untraced", &programs);
        let code = |hash| pack.program(hash, Stage::Compute).unwrap().code;
        let ours = of(RAY, Stage::Compute, &title);
        assert_eq!(&*code(RAY), ours.unwrap_or(&title));
        assert_eq!(pack.code_len(RAY, Stage::Compute), Some(code(RAY).len()));
        // Where the driver refuses it, there is the pack's own.
        assert_eq!(pack.alternate(RAY, Stage::Compute, &code(RAY)).as_deref(), ours.map(|_| &title[..]));
        assert_eq!(&*code(other), &title);
    }

    #[test]
    #[ignore = "needs the pack of the game's programs"]
    fn all_eleven_of_the_pack_have_their_place() {
        use super::super::super::pack::{Pack, tests::real};
        let pack = Pack::open(&real()).unwrap();
        for hash in PROGRAMS {
            // (What the pack has, whatever runs in its place.)
            let title = pack.second(hash, Stage::Compute, super::super::super::pack::PROVE_FIRST).unwrap().unwrap().code;
            let start = std::time::Instant::now();
            let ours = guarded(&title).unwrap_or_else(|| panic!("{hash:016x}"));
            let took = start.elapsed();
            assert_eq!(told(&title), told(&ours), "{hash:016x}");
            assert!(guarded(&ours).is_none(), "{hash:016x}");
            println!("{hash:016x}: {} bytes, {} with the question, in {took:?}", title.len(), ours.len());
        }
    }
}
