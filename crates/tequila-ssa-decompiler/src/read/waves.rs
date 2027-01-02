//! Pass 2b: the lines the compiler makes of one operation over the wave become
//! one line again. It switches every lane on, gives the lanes that were off a
//! number that changes nothing, folds in steps of 1, 2, 4, 8 and 16 lanes, and
//! switches the lanes back.
//!
//! What does not have exactly this form stays as it is, and is refused later:
//! it runs for lanes that are elsewhere.

use super::blocks::{Block, Inst};
use super::gfx10::{Dpp, Fields, Operand, Valu};
use super::registers::{self, EXEC, Reg, Touched};

#[path = "waves_forms.rs"]
mod forms;

/// Whole registers folded within eight neighbours, `[1,0,3,2..]` and so on.
const EIGHTS: [[u32; 8]; 3] = [[1, 0, 3, 2, 5, 4, 7, 6], [2, 2, 0, 0, 6, 6, 4, 4], [4, 4, 4, 4, 0, 0, 0, 0]];
const MIRROR: u16 = 0x140;
/// Moved up by one lane; by `n` for `n` more.
const SHIFT: u16 = 0x110;

pub fn fold(blocks: &mut [Block], wave64: bool) {
    let words = 1 + u8::from(wave64);
    forms::end_each_way(blocks, words);
    for b in blocks {
        let mut from = 0;
        while let Some((first, last)) = region(&b.insts[from..], words) {
            let (first, last) = (first + from, last + from);
            from = first + 1;
            let all = &b.insts[first..=last];
            if let Some(short) = one(all, words).or_else(|| long(all, words)).or_else(|| double(all, words)) {
                from = first + short.len();
                b.insts.splice(first..=last, short);
            }
        }
    }
}

fn is_exec(op: &Operand, words: u8) -> bool {
    *op == Operand::Scalar { code: EXEC, dwords: words }
}

/// From the line that switches every lane on to the one that switches back.
fn region(list: &[Inst], words: u8) -> Option<(usize, usize)> {
    for (i, inst) in list.iter().enumerate() {
        let Some(saved) = saves(inst) else { continue };
        let back = |x: &Inst| {
            matches!(&x.fields, Fields::Sop { dst: Some(d), src, .. }
                if x.name().starts_with("s_mov_b") && is_exec(d, words) && src[0] == saved)
        };
        if let Some(n) = list[i..].iter().position(back) {
            return Some((i, i + n));
        }
    }
    None
}

/// Where a line keeps the lanes that ran before it switches all on.
fn saves(inst: &Inst) -> Option<Operand> {
    match &inst.fields {
        Fields::Sop { dst: Some(d), src, .. } if inst.name().starts_with("s_or_saveexec_b") && src[0] == Operand::Const(193) => Some(*d),
        _ => None,
    }
}

fn valu(inst: &Inst) -> Option<&Valu> {
    if let Fields::Valu(v) = &inst.fields { Some(v) } else { None }
}

/// The bits of a constant operand.
fn bits(op: &Operand) -> Option<u32> {
    match *op {
        Operand::Literal(b) => Some(b),
        Operand::Const(c @ 128..=192) => Some(u32::from(c) - 128),
        Operand::Const(c @ 193..=208) => Some((192 - i32::from(c)) as u32),
        _ => None,
    }
}

/// The number that changes nothing.
fn neutral(name: &str) -> Option<&'static [u32]> {
    Some(match name {
        "v_add_f32" => &[0, 0x8000_0000],
        "v_add_f16" => &[0, 0x8000],
        "v_min_f16" => &[0x7C00],
        "v_max_f16" => &[0xFC00],
        "v_add_nc_u32" | "v_or_b32" | "v_xor_b32" | "v_max_u32" => &[0],
        "v_min_f32" => &[0x7F80_0000],
        "v_max_f32" => &[0xFF80_0000],
        "v_min_u32" | "v_and_b32" => &[u32::MAX],
        "v_min_i32" => &[i32::MAX as u32],
        "v_max_i32" => &[i32::MIN as u32],
        _ => return None,
    })
}

/// The lines of a region with the folding ones as one, `None` where they are
/// anything else.
fn one(all: &[Inst], words: u8) -> Option<Vec<Inst>> {
    let saved = saves(&all[0])?;
    let inside = &all[1..all.len() - 1];
    let core: Vec<&Inst> = inside.iter().filter(|x| ours(x)).collect();
    let mut k = 0;
    let name = |k: usize| core.get(k).map_or("", |x| x.name());
    // The lanes that were off get the neutral number.
    let mut start = None;
    if name(0) == "v_mov_b32" {
        start = bits(&valu(core[0])?.src[0]);
        k = 1;
    }
    if name(k) != "v_cndmask_b32" {
        return None;
    }
    let chosen = core[k];
    let c = valu(chosen)?;
    if c.neg != 0 || c.abs != 0 || c.dpp.is_some() || c.sdwa.is_some() || c.src.len() != 3 {
        return None;
    }
    let start = bits(&c.src[0]).or(start.filter(|_| Some(c.src[0]) == valu(core[0]).and_then(|v| v.dst)))?;
    k += 1;
    let below = name(k) == "v_mov_b32";
    k += usize::from(below);
    let first = *core.get(k)?;
    let op = first.name();
    if !neutral(op)?.contains(&start) {
        return None;
    }
    let moves: Vec<Option<Dpp>> = core[k..].iter().take(4).filter_map(|x| valu(x)).map(|v| v.dpp).collect();
    let steps: Vec<&str> = core[k..].iter().map(|x| x.name()).collect();
    let dst = if below {
        prefix(op, &steps, &moves, words).then(|| valu(core[core.len() - 1])).flatten()?.dst?
    } else {
        let last = valu(core[core.len() - 1])?;
        (whole(op, &steps, &moves, words) && bits(last.src.get(1)?) == Some(0)).then_some(last.dst).flatten()?
    };
    let line = folded(first, below, [c.src[1], c.src[2], saved, dst], &core, words);
    let at = inside.iter().position(|x| std::ptr::eq(x, chosen))?;
    put(all, at, line, &[])
}

/// The sum of a number of two words, for the sum of all: two lines for each
/// step, and a carry. The low word is the sum of the low words; the high one
/// is no number of ours, and refused where somebody reads it.
fn long(all: &[Inst], words: u8) -> Option<Vec<Inst>> {
    let saved = saves(&all[0])?;
    let inside = &all[1..all.len() - 1];
    let core: Vec<&Inst> = inside.iter().filter(|x| ours(x)).collect();
    let zeros = core.iter().take_while(|x| x.name() == "v_mov_b32" && valu(x).is_some_and(|v| v.dpp.is_none() && bits(&v.src[0]) == Some(0))).count();
    let zero = |o: &Operand| bits(o) == Some(0) || core[..zeros].iter().any(|x| valu(x).is_some_and(|v| v.dst == Some(*o)));
    let plain = |v: &Valu| v.neg == 0 && v.abs == 0 && v.sdwa.is_none() && !v.clamp;
    let chosen = |k: usize| {
        let x = core.get(zeros + k).filter(|x| x.name() == "v_cndmask_b32")?;
        valu(x).filter(|v| plain(v) && v.dpp.is_none() && v.src.len() == 3 && zero(&v.src[0]))
    };
    let (low, high) = (chosen(0)?, chosen(1)?);
    if low.src[2] != high.src[2] {
        return None;
    }
    let sum = [low.dst?, high.dst?];
    let steps = &core[zeros + 2..];
    let mut k = 0;
    let mut moves = Vec::new();
    // A pair of numbers from other lanes, and what is added.
    let pair = |k: usize, name: &str| -> Option<[&Valu; 2]> {
        let two = [valu(steps.get(k)?)?, valu(steps.get(k + 1)?)?];
        let same = (0..2).all(|w| steps[k + w].name() == name && plain(two[w]) && two[w].src[0] == sum[w]);
        same.then_some(two)
    };
    let added = |k: usize, from: [&Valu; 2]| {
        (0..2).all(|w| {
            let name = ["v_add_co_u32", "v_add_co_ci_u32"][w];
            steps.get(k + w).filter(|x| x.name() == name).and_then(|x| valu(x)).is_some_and(|v| {
                plain(v) && v.dpp.is_none() && v.dst == Some(sum[w]) && Some(v.src[0]) == from[w].dst && v.src[1] == sum[w]
            })
        })
    };
    let across = if words == 2 { &["v_permlanex16_b32", "v_readlane_b32"][..] } else { &["v_permlanex16_b32"][..] };
    for name in ["v_mov_b32"; 4].iter().chain(across) {
        let from = pair(k, name)?;
        if !added(k + 2, from) || from[0].dpp != from[1].dpp || from[0].src[1..] != from[1].src[1..] {
            return None;
        }
        // The upper half of 64 lanes is read by its first lane.
        if *name == "v_readlane_b32" && bits(&from[0].src[1]) != Some(32) {
            return None;
        }
        moves.push(from[0].dpp);
        k += 4;
    }
    let last = pair(k, "v_readlane_b32")?;
    if k + 2 != steps.len() || !moved(&moves) || last.iter().any(|v| bits(&v.src[1]) != Some(0)) {
        return None;
    }
    let line = folded(steps[2], false, [low.src[1], low.src[2], saved, last[0].dst?], &core, words);
    let at = inside.iter().position(|x| std::ptr::eq(x, core[zeros]))?;
    put(all, at, line, &[])
}

/// The sum of a number of 64 bits with a fraction: both words are moved, then
/// added as one.
fn double(all: &[Inst], words: u8) -> Option<Vec<Inst>> {
    let saved = saves(&all[0])?;
    let inside = &all[1..all.len() - 1];
    let core: Vec<&Inst> = inside.iter().filter(|x| ours(x)).collect();
    let plain = |v: &Valu| (v.neg, v.abs, v.omod, v.clamp) == (0, 0, 0, false) && v.sdwa.is_none();
    // Two lines of the name for the two words of one number.
    let pair = |k: usize, name: &str| -> Option<[&Valu; 2]> {
        let two = [core.get(k)?, core.get(k + 1)?];
        let both = [valu(two[0])?, valu(two[1])?];
        let same = both[0].dpp == both[1].dpp && both.iter().all(|v| plain(v));
        (same && two.iter().all(|x| x.name() == name)).then_some(both)
    };
    let of = |two: [&Valu; 2], k: usize| Some([*two[0].src.get(k)?, *two[1].src.get(k)?]);
    let to = |two: [&Valu; 2]| Some([two[0].dst?, two[1].dst?]);
    let place = |x: &Inst| inside.iter().position(|y| std::ptr::eq(x, y));
    let zeros = pair(0, "v_mov_b32")?;
    let chosen = pair(2, "v_cndmask_b32")?;
    let none = [Operand::Const(128); 2];
    if of(zeros, 0)? != none || of(chosen, 0)? != to(zeros)? || zeros[0].dpp.is_some() || chosen[0].dpp.is_some() {
        return None;
    }
    let (mask, sum) = (chosen[0].src[2], to(chosen)?);
    if chosen[1].src[2] != mask {
        return None;
    }
    let (mut k, mut moves, mut copies) = (4, Vec::new(), Vec::new());
    let across = if words == 2 { &["v_permlanex16_b32", "v_readlane_b32"][..] } else { &["v_permlanex16_b32"][..] };
    for name in ["v_mov_b32"; 4].iter().chain(across) {
        let from = pair(k, name)?;
        if of(from, 0)? != sum || from[0].src[1..] != from[1].src[1..] {
            return None;
        }
        // The upper half of 64 lanes is read by its first lane.
        if *name == "v_readlane_b32" && bits(&from[0].src[1]) != Some(32) {
            return None;
        }
        let add = *core.get(k + 2).filter(|x| x.name() == "v_add_f64")?;
        let between = &inside[place(core[k + 1])?..place(add)?];
        let add = valu(add)?;
        let brought = to(from)?;
        // The two words may be moved once more, to where they follow each other.
        let brought = if joined(brought).as_ref() == add.src.first() {
            brought
        } else {
            let moved = brought.map(|word| between.iter().find(|x| copies_of(x, &word)));
            let [Some(low), Some(high)] = moved else { return None };
            copies.extend([low, high]);
            [target(low)?, target(high)?]
        };
        let adds = [joined(brought)?, joined(sum)?];
        if !plain(add) || add.dpp.is_some() || add.src[..] != adds || add.dst != Some(adds[1]) {
            return None;
        }
        moves.push(from[0].dpp);
        k += 3;
    }
    let last = pair(k, "v_readlane_b32")?;
    if k + 2 != core.len() || !moved(&moves) || of(last, 0)? != sum || last.iter().any(|v| bits(&v.src[1]) != Some(0)) {
        return None;
    }
    let mut line = folded(core[6], false, [joined(of(chosen, 1)?)?, mask, saved, joined(to(last)?)?], &core, words);
    line.touched.writes.extend(copies.iter().flat_map(|x| &x.touched.writes));
    let at = place(core[2])?;
    put(all, at, line, &copies)
}

/// The register a line writes that only moves a word.
fn target(x: &Inst) -> Option<Operand> {
    match &x.fields {
        Fields::Sop { dst, .. } if x.name() == "s_mov_b32" => *dst,
        _ => None,
    }
}

fn copies_of(x: &Inst, word: &Operand) -> bool {
    matches!(&x.fields, Fields::Sop { src, .. } if src.first() == Some(word)) && target(x).is_some()
}

/// Two registers that follow each other as one of 64 bits.
fn joined(two: [Operand; 2]) -> Option<Operand> {
    match two {
        [Operand::Vector { reg, dwords: 1 }, Operand::Vector { reg: high, dwords: 1 }] if high == reg + 1 => {
            Some(Operand::Vector { reg, dwords: 2 })
        }
        [Operand::Scalar { code, dwords: 1 }, Operand::Scalar { code: high, dwords: 1 }] if high == code + 1 => {
            Some(Operand::Scalar { code, dwords: 2 })
        }
        _ => None,
    }
}

/// The line that says what all of `core` does.
fn folded(first: &Inst, below: bool, [src, mask, saved, dst]: [Operand; 4], core: &[&Inst], words: u8) -> Inst {
    let mut touched = Touched::default();
    for o in [&src, &mask, &saved] {
        touched.reads.extend(registers::of(o, words));
    }
    touched.writes = registers::of(&dst, words);
    for w in core.iter().filter(|x| x.is_vector()).flat_map(|x| &x.touched.writes) {
        if !touched.writes.contains(w) {
            touched.writes.push(*w);
        }
    }
    Inst { machine: first.machine.clone(), fields: Fields::Wave { below, src, mask, saved, dst }, touched, ordered: first.ordered }
}

/// A line that works on vectors, or on which lanes run.
fn ours(x: &Inst) -> bool {
    let sets_lanes = x.touched.writes.iter().any(|w| (EXEC..EXEC + 2).any(|e| *w == Reg::scalar(e)));
    x.is_vector() || sets_lanes
}

/// The region with `line` at the place `at`, for all of our lines and for the
/// `copies` between them.
fn put(all: &[Inst], at: usize, line: Inst, copies: &[&Inst]) -> Option<Vec<Inst>> {
    let inside = &all[1..all.len() - 1];
    let gone = |x: &Inst| ours(x) || copies.iter().any(|c| std::ptr::eq(*c, x));
    // The lines between that work on something else keep their places, those
    // behind the last step find what it left.
    let own = &line.touched.writes;
    let apart = |x: &Inst| !x.touched.reads.iter().chain(&x.touched.writes).any(|r| own.contains(r));
    let last = inside.iter().rposition(gone)?;
    if !inside[at..=last].iter().filter(|x| !gone(x)).all(apart) {
        return None;
    }
    let mut out = vec![all[0].clone()];
    for (i, x) in inside.iter().enumerate() {
        if i == at {
            out.push(line.clone());
        } else if !gone(x) {
            out.push(x.clone());
        }
    }
    out.push(all[all.len() - 1].clone());
    Some(out)
}

/// Every lane gets the fold of all; lane 0 is read.
fn whole(op: &str, steps: &[&str], moves: &[Option<Dpp>], words: u8) -> bool {
    let mut want = vec![op, op, op, op, "v_permlanex16_b32", op];
    if words == 2 {
        want.extend(["v_readlane_b32", op]);
    }
    want.push("v_readlane_b32");
    moved(moves) && steps == want
}

/// The first four steps bring the numbers of 1, 2, 4 and 8 lanes together.
fn moved(moves: &[Option<Dpp>]) -> bool {
    let eights = |k: usize| {
        let want = EIGHTS[k].iter().enumerate().fold(0, |s, (lane, from)| s | from << (3 * lane));
        matches!(moves.get(k), Some(Some(Dpp::Lanes { sel, .. })) if *sel == want)
    };
    let mirror = matches!(moves.get(3), Some(Some(Dpp::Row { ctrl: MIRROR, .. })));
    (0..3).all(eights) && mirror
}

/// Every lane gets the fold of those up to it, less its own number.
fn prefix(op: &str, steps: &[&str], moves: &[Option<Dpp>], words: u8) -> bool {
    let up = |k: usize| matches!(moves.get(k), Some(Some(Dpp::Row { ctrl, .. })) if *ctrl == SHIFT + (1 << k));
    let some = "s_mov_b32";
    let mut want = vec![op, op, op, op, some];
    if words == 2 {
        want.push(some);
    }
    want.extend(["v_permlanex16_b32", op]);
    if words == 2 {
        want.extend(["v_readlane_b32", some, some, op, some]);
    }
    want.extend([some, "v_sub_nc_u32"]);
    op == "v_add_nc_u32" && (0..4).all(up) && steps == want
}
