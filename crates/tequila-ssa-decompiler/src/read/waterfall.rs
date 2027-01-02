//! Pass 2c: an index of a descriptor that differs between lanes is one index
//! again. The console compiler makes a loop of `NonUniformResourceIndex`: it
//! takes the first lane's index, runs the access for the lanes that have the
//! same, switches them off and goes round until no lane is left. The line that
//! switches them off and keeps the rest is in no other code it makes. Of a
//! descriptor that registers keep per lane it takes all words, and compares them
//! two by two.
//!
//! Every lane goes through once and sees its own index, so the lines are run
//! by all lanes together, with a register that holds a word per lane.

use super::blocks::{Block, Exit, Inst};
use super::gfx10::{Encoding, Fields, Instruction, NULL, Operand};
use super::registers::{EXEC, Reg, touched};

pub fn flatten(blocks: &mut [Block]) {
    // The loop of a sampler's index stands inside that of the texture's.
    while (0..blocks.len()).any(|last| one(blocks, last)) {}
}

fn is_exec(op: &Operand) -> bool {
    matches!(op, Operand::Scalar { code: EXEC, .. })
}

/// The one-way blocks from the head of the loop that ends in `last`, and
/// where it goes from there. The lines that switch the lanes off are its last
/// but one.
fn chain(blocks: &[Block], last: usize) -> Option<(Vec<usize>, usize)> {
    let Exit::Branch { taken, next } = blocks[last].exit else { return None };
    let [.., keeps, branch] = &blocks[last].insts[..] else { return None };
    let Fields::Sop { dst, src, .. } = &keeps.fields else { return None };
    let name = keeps.name();
    let ends = name.starts_with("s_andn2_wrexec_b") && src.first() == dst.as_ref()
        || name.starts_with("s_xor_b") && [dst.as_ref(), src.first()].iter().all(|o| o.is_some_and(is_exec));
    if !ends || branch.name() != "s_cbranch_execnz" {
        return None;
    }
    let mut all = vec![taken];
    while all[all.len() - 1] != last {
        let Exit::Jump(to) = blocks[all[all.len() - 1]].exit else { return None };
        if all.contains(&to) || blocks.iter().filter(|b| b.exit.targets().contains(&to)).count() != 1 {
            return None;
        }
        all.push(to);
    }
    Some((all, next))
}

/// The first lane's words that a turn of the loop is for, and the line that
/// switches off the lanes with others.
fn asked(head: &[Inst], keeps: &Inst) -> Option<(Vec<usize>, usize)> {
    let picks = head.iter().enumerate().filter_map(|(k, i)| match &i.fields {
        Fields::Valu(v) if i.name() == "v_readfirstlane_b32" => Some((k, v.dst?, v.src[0])),
        _ => None,
    });
    let picks: Vec<(usize, Operand, Operand)> = picks.collect();
    if keeps.name().starts_with("s_andn2") {
        let &(k, first, own) = picks.first()?;
        let asks = head.iter().skip(k).position(|i| {
            let Fields::Valu(v) = &i.fields else { return false };
            i.name().starts_with("v_cmpx_eq_u32") && v.src[..] == [first, own]
        })?;
        return Some((vec![k], asks + k));
    }
    // A descriptor of several words, two to a compare.
    let picked = |a: &Operand, b: &Operand, n: u8| -> Option<usize> {
        let (Operand::Scalar { code, .. }, Operand::Vector { reg, .. }) = (a, b) else { return None };
        picks.iter().position(|(_, first, own)| {
            matches!(first, Operand::Scalar { code: c, .. } if *c == code + n)
                && matches!(own, Operand::Vector { reg: r, .. } if *r == reg + u16::from(n))
        })
    };
    // The words each mask says are the same.
    let mut masks: Vec<(u8, Vec<usize>)> = Vec::new();
    let said = |masks: &[(u8, Vec<usize>)], o: &Operand| match o {
        Operand::Scalar { code, .. } => masks.iter().find(|m| m.0 == *code).map(|m| m.1.clone()),
        _ => None,
    };
    for (k, i) in head.iter().enumerate() {
        let made = match &i.fields {
            Fields::Valu(v) if matches!(i.name(), "v_cmp_eq_u32" | "v_cmp_eq_u64") => {
                let words = if i.name() == "v_cmp_eq_u64" { 2 } else { 1 };
                (0..words).map(|n| picked(&v.src[0], &v.src[1], n)).collect::<Option<Vec<usize>>>().zip(v.dst)
            }
            Fields::Sop { dst: Some(dst), src, .. } if i.name().starts_with("s_and_b") => {
                let both = src.iter().map(|o| said(&masks, o)).collect::<Option<Vec<_>>>();
                both.map(|b| b.concat()).zip(Some(*dst))
            }
            Fields::Sop { dst, src, .. } if i.name().starts_with("s_and_saveexec_b") => {
                let Fields::Sop { src: ends, .. } = &keeps.fields else { return None };
                let met = said(&masks, &src[0])?;
                let all = !picks.is_empty() && (0..picks.len()).all(|n| met.contains(&n));
                return (all && ends.get(1) == dst.as_ref()).then(|| (picks.iter().map(|p| p.0).collect(), k));
            }
            _ => None,
        };
        masks.retain(|m| !i.touched.writes.contains(&Reg::scalar(m.0)));
        if let Some((words, Operand::Scalar { code, .. })) = made {
            masks.push((code, words));
        }
    }
    None
}

/// Turns the loop that ends in `last` into plain lines, if it is one.
fn one(blocks: &mut [Block], last: usize) -> bool {
    let Some((all, next)) = chain(blocks, last) else { return false };
    let keeps = &blocks[last].insts[blocks[last].insts.len() - 2];
    let Some((picks, asks)) = asked(&blocks[all[0]].insts, keeps) else { return false };
    // No other line of it touches the lanes that run.
    let sets = |i: &Inst| i.touched.writes.contains(&Reg::scalar(EXEC));
    let others = all.iter().flat_map(|&b| blocks[b].insts.iter().enumerate().map(move |(k, i)| (b, k, i)));
    let back = |i: &Inst| matches!(&i.fields, Fields::Sop { dst: Some(d), .. } if i.name().starts_with("s_mov_b") && is_exec(d));
    let ours = |b: usize, k: usize| b == all[0] && k == asks || b == last && k + 2 == blocks[last].insts.len();
    if others.into_iter().any(|(b, k, i)| sets(i) && !back(i) && !ours(b, k)) {
        return false;
    }
    let head = &mut blocks[all[0]].insts;
    for k in picks {
        let line = &mut head[k];
        line.machine = Instruction::new(line.offset(), Encoding::Vop1, MOVE, line.machine.words.clone());
    }
    head.remove(asks);
    let end = &mut blocks[last];
    end.insts.truncate(end.insts.len() - 1);
    // Behind the loop no lane was left, which the condition bit still says:
    // the compiler selects by it.
    let left = end.insts.last_mut().expect("the line that switches the lanes off");
    let wide = left.name().ends_with("_b64");
    let opcode = WITHOUT + u16::from(wide);
    let word = 2 << 30 | u32::from(opcode) << 23 | u32::from(NULL) << 16 | u32::from(EXEC) << 8 | u32::from(EXEC);
    left.machine = Instruction::new(left.offset(), Encoding::Sop2, opcode, vec![word]);
    left.fields = left.machine.fields(wide);
    left.touched = touched(&left.machine, &left.fields, 1 + u8::from(wide)).ok().flatten().expect("a line on masks");
    end.exit = Exit::Jump(next);
    true
}

/// `v_mov_b32`: with a scalar register as its result it is no line of the
/// console, but one of ours: a word that each lane has for itself.
const MOVE: u16 = 1;

/// `s_andn2_b32`, and behind it that of 64 lanes: here the lanes that run
/// without the lanes that run.
const WITHOUT: u16 = 20;

/// Whether a line gives a scalar register a word per lane.
pub fn per_lane(inst: &Inst) -> bool {
    matches!(&inst.fields, Fields::Valu(v) if inst.name() == "v_mov_b32" && matches!(v.dst, Some(Operand::Scalar { .. })))
}
