//! Pass 1a: a group no larger than a wave never waits for another wave, so the
//! compiler drops `s_barrier` and leaves only the wait for group memory in
//! front of it. On another machine the group may run otherwise and needs the
//! barrier, so that wait is read as one.
//!
//! The compiler also waits for a value it is about to use, and for what an arm
//! has read before the arm ends. A wait after a write to group memory that
//! neither explains is a barrier's. In a larger group, without `s_barrier`
//! behind it, it is a barrier at which nobody waits for the others.

use crate::hash::{Map as HashMap, Set as HashSet};

use super::gfx10::{Encoding, Flow, Instruction};
use super::registers::{self, Reg};

/// What a wait for group memory would wait for.
#[derive(Clone, Default, PartialEq)]
struct Pending {
    /// Group memory was written.
    written: bool,
    /// Registers that a read of group memory or of constants still fills.
    filled: HashSet<Reg>,
}

/// Turns the waits that stand for a barrier into one.
pub fn show(list: &mut [Instruction], flows: &[Flow], wave64: bool, one_wave: bool) {
    let hidden: Vec<usize> = {
        let at = pending(list, flows, wave64);
        (0..list.len()).filter(|&i| waits(&list[i]) && at[&i].written && !explained(list, flows, i, &at[&i], wave64)).collect()
    };
    for i in hidden {
        let imm = if one_wave { 0 } else { SEEN_ONLY };
        let word = 0xBF80_0000 | u32::from(BARRIER) << 16 | u32::from(imm);
        list[i] = Instruction::new(list[i].offset, Encoding::Sopp, BARRIER, vec![word]);
    }
}

/// `s_barrier` waits for stores that are still under way by itself. A barrier
/// for the device's memory waits for reads and writes at once, so a wait for
/// stores without one for reads in front of it is nobody's in the source.
pub fn drop_own_waits(list: &mut [Instruction]) {
    for i in 0..list.len() {
        if list[i].name() != Some("s_waitcnt_vscnt") {
            continue;
        }
        let wait = |x: &&Instruction| x.name().is_some_and(|n| n.starts_with("s_waitcnt"));
        let next = list[i + 1..].iter().find(|x| !wait(x));
        let reads = list[..i].iter().rev().take_while(wait).any(|x| x.name() == Some("s_waitcnt") && loads(x) == 0);
        if next.and_then(|x| x.name()) == Some("s_barrier") && !reads {
            list[i] = Instruction::new(list[i].offset, Encoding::Sopp, 0, vec![0xBF80_0000]);
        }
    }
}

/// How many reads of the device's memory a wait leaves open.
fn loads(i: &Instruction) -> u32 {
    i.words[0] & 0xF | (i.words[0] >> 14 & 3) << 4
}

const BARRIER: u16 = 0x0A;

/// What `show` writes into a barrier at which the group does not meet. The
/// console's own holds 0.
pub const SEEN_ONLY: u16 = 1;

fn touched(i: &Instruction, wave64: bool) -> registers::Touched {
    registers::touched(i, &i.fields(wave64), 1 + u8::from(wave64)).ok().flatten().unwrap_or_default()
}

/// Whether it waits for every read and write of group memory.
fn waits(i: &Instruction) -> bool {
    let imm = i.words[0] as u16;
    match i.name() {
        Some("s_waitcnt") => imm >> 8 & 0x3F == 0,
        Some("s_waitcnt_lgkmcnt") => imm == 0,
        _ => false,
    }
}

/// What each wait may find pending, on any way to it.
fn pending(list: &[Instruction], flows: &[Flow], wave64: bool) -> HashMap<usize, Pending> {
    let mut entry: HashMap<usize, Pending> = HashMap::default();
    let targets: HashSet<usize> = flows.iter().filter_map(target).collect();
    let mut at = HashMap::default();
    loop {
        let mut changed = false;
        let mut now = Pending::default();
        for (i, (inst, flow)) in list.iter().zip(flows).enumerate() {
            if targets.contains(&inst.offset) {
                let known = entry.entry(inst.offset).or_default();
                changed |= join(known, &now);
                now = known.clone();
            }
            if waits(inst) {
                at.insert(i, std::mem::take(&mut now));
            }
            step(&mut now, inst, wave64);
            if let Some(to) = target(flow) {
                changed |= join(entry.entry(to).or_default(), &now);
            }
            if matches!(flow, Flow::Jump(_) | Flow::Stop) {
                now = Pending::default();
            }
        }
        if !changed {
            return at;
        }
    }
}

fn target(f: &Flow) -> Option<usize> {
    match *f {
        Flow::Jump(t) | Flow::Branch(t) => Some(t),
        _ => None,
    }
}

fn join(known: &mut Pending, more: &Pending) -> bool {
    let before = (known.written, known.filled.len());
    known.written |= more.written;
    known.filled.extend(&more.filled);
    before != (known.written, known.filled.len())
}

fn step(now: &mut Pending, i: &Instruction, wave64: bool) {
    if !matches!(i.encoding, Encoding::Ds | Encoding::Smem) {
        return;
    }
    now.filled.extend(touched(i, wave64).writes);
    let name = i.name().unwrap_or("");
    let lanes = name.contains("swizzle") || name.contains("permute");
    now.written |= i.encoding == Encoding::Ds && !lanes && !name.starts_with("ds_read");
}

/// Whether the compiler waits here for another reason than a barrier.
fn explained(list: &[Instruction], flows: &[Flow], i: usize, pending: &Pending, wave64: bool) -> bool {
    let ends = |k: usize| {
        let next = list.get(k + 1).map(|n| n.offset);
        flows[k] != Flow::Next || flows.iter().any(|f| target(f).is_some() && target(f) == next)
    };
    let (mut k, mut stores) = (i, false);
    loop {
        if ends(k) {
            return !stores && !pending.filled.is_empty();
        }
        k += 1;
        let Some(next) = list.get(k) else { return true };
        match next.name() {
            // The console's own barrier says it all.
            Some("s_barrier") => return true,
            // A barrier for the device's memory as well.
            Some("s_waitcnt_vscnt") => stores = true,
            Some(n) if n.starts_with("s_waitcnt") || n == "s_nop" || n == "v_nop" => {}
            Some(n) if n.starts_with("s_setreg") => return true,
            _ if stores => return false,
            _ => {
                let t = touched(next, wave64);
                return flows[k] == Flow::Stop || t.reads.iter().chain(&t.writes).any(|r| pending.filled.contains(r));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::blocks::{Inst, blocks_of};
    use super::super::gfx10::Fields;
    use super::SEEN_ONLY;

    /// `ds_write_b32 v1, v2`
    const WRITE: [u32; 2] = [0xD834_0000, 0x0000_0201];
    /// `ds_read_b32 v3, v1`
    const READ: [u32; 2] = [0xD8D8_0000, 0x0300_0001];
    /// `s_waitcnt lgkmcnt(0)`
    const WAIT: u32 = 0xBF8C_C07F;
    /// `v_mov_b32 v4, v3`
    const USE: u32 = 0x7E08_0303;
    const END: u32 = 0xBF81_0000;
    /// `s_waitcnt_vscnt null, 0`
    const STORES: u32 = 0xBBFD_0000;

    /// Barriers at which the group meets, and the others.
    fn barriers(words: &[u32], one_wave: bool) -> (usize, usize) {
        let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let b = blocks_of(&code, false, one_wave).unwrap();
        let count = |own: u16| {
            let own = |i: &&Inst| i.name() == "s_barrier" && matches!(i.fields, Fields::Sopp { imm } if imm == own);
            b.iter().flat_map(|b| &b.insts).filter(own).count()
        };
        (count(0), count(SEEN_ONLY))
    }

    #[test]
    fn a_wait_between_a_write_and_a_read_is_a_barrier() {
        let code = [&WRITE[..], &[WAIT], &READ, &[WAIT, USE, END]].concat();
        assert_eq!(barriers(&code, true), (1, 0));
        assert_eq!(barriers(&code, false), (0, 1));
        // The console's own needs no second one.
        let code = [&WRITE[..], &[WAIT, 0xBF8A_0000], &READ, &[WAIT, USE, END]].concat();
        assert_eq!(barriers(&code, false), (1, 0));
    }

    #[test]
    fn a_wait_for_a_value_is_none() {
        let code = [&WRITE[..], &READ, &[WAIT, USE, END]].concat();
        assert_eq!(barriers(&code, true), (0, 0));
    }

    #[test]
    fn a_wait_for_stores_is_the_authors_only_with_one_for_reads() {
        let device = |wait: u32| {
            let code: Vec<u8> = [&WRITE[..], &[wait, STORES, 0xBF8A_0000, END]].concat().iter().flat_map(|w| w.to_le_bytes()).collect();
            let b = blocks_of(&code, false, false).unwrap();
            b.iter().flat_map(|b| &b.insts).any(|i| i.name() == "s_waitcnt_vscnt")
        };
        assert!(!device(WAIT));
        // `s_waitcnt vmcnt(0) & lgkmcnt(0)`
        assert!(device(0xBF8C_0070));
    }

    /// `s_cbranch_scc1` over an arm that reads: its wait comes at its end.
    #[test]
    fn a_wait_at_the_end_of_an_arm_that_read_is_none() {
        let code = [&WRITE[..], &[0xBF85_0003], &READ, &[WAIT, USE, END]].concat();
        assert_eq!(barriers(&code, true), (0, 0));
        // And after a write alone it is one.
        let code = [&[0xBF85_0003], &WRITE[..], &[WAIT, USE, END]].concat();
        assert_eq!(barriers(&code, true), (1, 0));
    }
}
