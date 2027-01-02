//! Pass 1b: the part of a pixel program that runs in the order of the
//! triangles. The source says it of the views alone (`RasterizerOrdered…`);
//! the console's compiler makes three things of it: a line that tells the
//! hardware which pixels it is about, a loop that sleeps until the waves in
//! front are through, and a message behind the last access. They go, and what
//! is read and written between them is marked: its views are the ordered ones.
//!
//! The loop asks the hardware for the last wave that is through. Without the
//! loop nobody uses the answer, so any number does; elsewhere it is refused.

use crate::hash::Set as HashSet;

use super::Refused;
use super::gfx10::{Encoding, Flow, Instruction};

/// The hardware register that says whom a wave waits for.
const PACKER: u32 = 25;
/// `s_sendmsg`: the ordered part is over.
const DONE: u32 = 7;
/// The operand that holds the last wave that is through, and that of a 0.
const THROUGH: u32 = 239;
const ZERO: u32 = 128;

fn opens(i: &Instruction) -> bool {
    i.name() == Some("s_setreg_b32") && i.words[0] & 0x3F == PACKER
}

fn closes(i: &Instruction) -> bool {
    i.name() == Some("s_sendmsg") && i.words[0] & 0xF == DONE
}

/// Which of the two operands of a sum is the last wave that is through.
fn asks(i: &Instruction) -> Option<u32> {
    let sum = i.name() == Some("s_add_i32");
    [0, 8].into_iter().find(|at| sum && i.words[0] >> at & 0xFF == THROUGH)
}

fn nothing(offset: usize) -> Instruction {
    Instruction::new(offset, Encoding::Sopp, 0, vec![0xBF80_0000])
}

/// Takes the wait and the message off. Where the lines of the ordered parts are.
pub fn unwait(list: &mut [Instruction], flows: &mut [Flow]) -> Result<HashSet<usize>, Refused> {
    let Some(first) = list.iter().position(opens) else { return Ok(HashSet::default()) };
    let inside = inside(list, flows);
    let mut waits = 0;
    for end in 0..list.len() {
        let Flow::Branch(to) = flows[end] else { continue };
        let Some(start) = list[..end].iter().position(|i| i.offset == to) else { continue };
        if list[start].name() != Some("s_sleep") || !list[start..end].iter().any(|i| asks(i).is_some()) {
            continue;
        }
        waits += 1;
        flows[end] = Flow::Next;
        // Nobody in front: the loop is passed by.
        let behind = list.get(end + 1).map(|i| i.offset);
        if start > 0 && matches!(flows[start - 1], Flow::Branch(t) if Some(t) == behind) {
            flows[start - 1] = Flow::Next;
            list[start - 1] = nothing(list[start - 1].offset);
        }
        list[end] = nothing(list[end].offset);
    }
    if waits != list.iter().filter(|i| opens(i)).count() {
        return Err(Refused::not_yet(list[first].offset, "an ordered part that waits in an unknown way"));
    }
    for at in 0..list.len() {
        if closes(&list[at]) {
            // What it wrote is to be there for the next one.
            let own = |i: &Instruction| i.name().is_some_and(|n| n.starts_with("s_waitcnt") || n == "s_mov_b32");
            for i in list[..at].iter_mut().rev().take_while(|i| own(i)) {
                if i.name() == Some("s_waitcnt_vscnt") {
                    *i = nothing(i.offset);
                }
            }
        }
        if opens(&list[at]) || closes(&list[at]) {
            list[at] = nothing(list[at].offset);
        } else if let Some(k) = asks(&list[at]) {
            let i = &list[at];
            let mut words = i.words.clone();
            words[0] = words[0] & !(0xFF << k) | ZERO << k;
            list[at] = Instruction::new(i.offset, i.encoding, i.opcode, words);
        }
    }
    Ok(inside)
}

/// Every line on a way from an opening before a message.
fn inside(list: &[Instruction], flows: &[Flow]) -> HashSet<usize> {
    let mut open: Vec<usize> = (0..list.len()).filter(|&i| opens(&list[i])).collect();
    let mut seen = HashSet::default();
    while let Some(i) = open.pop() {
        if i >= list.len() || closes(&list[i]) || !seen.insert(list[i].offset) {
            continue;
        }
        let there = |t: usize| list.partition_point(|x| x.offset < t);
        match flows[i] {
            Flow::Next => open.push(i + 1),
            Flow::Jump(t) => open.push(there(t)),
            Flow::Branch(t) => open.extend([i + 1, there(t)]),
            Flow::Stop => {}
        }
    }
    seen
}
