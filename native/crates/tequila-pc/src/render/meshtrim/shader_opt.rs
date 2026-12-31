//! Dead values left by removing mesh exports. Adapted from EngineHook's
//! dead::dead and bits_read::bits_read (GPL-3.0-or-later). Work on the
//! translator's scalar LLVM records, after the interface edits. No changes
//! to instruction order, the arithmetic itself, control flow or memory.

use super::{Edits, FUNCTION, Module, OnceLock, Out, Program, Range};

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| asked(&std::env::var("LARP_PC_SHADER_IR_OPT").unwrap_or_default()))
}

fn asked(value: &str) -> bool {
    !matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "0" | "off" | "false"
    )
}

// Both the preparation stamp (pack::ours) and the individual trimmed PSO
// names (Recipe::variant_of) include this. Rollback reuses the original keys.
pub(super) fn version(enabled: bool) -> &'static [u8] {
    if enabled {
        b"without what nothing reads 2"
    } else {
        b"without what nothing reads 1"
    }
}

pub(super) fn arithmetic(name: &str) -> bool {
    matches!(name, "dx.op.legacyF32ToF16" | "dx.op.legacyF16ToF32")
        || matches!(
            name.strip_prefix("dx.op.").and_then(|s| s.split_once('.')),
            Some((
                "unary"
                    | "unaryBits"
                    | "binary"
                    | "binaryWithTwoOuts"
                    | "tertiary"
                    | "dot2"
                    | "dot3"
                    | "dot4"
                    | "isSpecialFloat",
                "f32" | "i32" | "f16" | "i16"
            ))
        )
}

/// Operand slots containing relative value IDs in the translator's LLVM 3.7
/// subset. Types, flags, field indices and branch destinations are literals.
/// PHI pairs alternate signed value distances and absolute block numbers.
fn operands(r: &[u64]) -> Option<std::iter::StepBy<Range<usize>>> {
    let slots = match r {
        [2, _, _, _] | [2, _, _, _, _] | [28, _, _, _] => 1..3, // binop, compare
        [3, _, _, _] | [26, _, _] => 1..2,                      // cast, extractvalue
        [29, _, _, _] => 1..4,                                  // select
        [10] | [11, _] => 0..0,                                 // return, branch
        [11, _, _, _] => 3..4,
        [16, _, _, _, ..] if r.len() % 2 == 0 => return Some((2..r.len()).step_by(2)),
        [34, _, 32768, _, _, _, ..] => 4..r.len(), // explicit function type
        _ => return None,
    };
    Some(slots.step_by(1))
}

fn target(next: usize, operand: u64, phi: bool) -> Option<usize> {
    let distance = usize::try_from(operand >> u32::from(phi)).ok()?;
    if phi && operand & 1 != 0 {
        (distance != 0).then_some(next.checked_add(distance)?)
    } else {
        next.checked_sub(distance)
    }
}

/// A removed store has no record. The other store edits change argument IDs,
/// so the liveness walk and writer must both see those same edits.
fn instruction<'a>(module: &'a Module, edits: &'a Edits, item: usize) -> &'a [u64] {
    let r = module.record(item);
    if r.first() == Some(&34)
        && let Some(call) = edits.get(&item)
    {
        return call.first().map_or(&[], Vec::as_slice);
    }
    r
}

struct Inst {
    item: usize,
    next: usize,
    live: bool,
}

pub(super) struct Body {
    pub(super) range: Range<usize>,
    instructions: Vec<Inst>,
    /// Old value number (including the number just past the end) to new.
    numbers: Vec<usize>,
}

pub(super) fn eliminate(p: &Program, edits: &Edits) -> Option<Vec<u8>> {
    let body = Body::build(p, edits)?;
    p.module.write(edits, Some(&body))
}

impl Body {
    fn build(p: &Program, edits: &Edits) -> Option<Self> {
        // Only a flat, single function. In particular, a local symbol table,
        // instruction attachments or local constants need their own remap.
        let module = &p.module;
        let first = usize::try_from(p.first).ok()?;
        let [1, _] = module.record(p.body.start) else {
            return None;
        };
        let range = p.body.start + 1..p.body.end;
        let mut instructions = Vec::with_capacity(range.len());
        let mut definitions = Vec::with_capacity(range.len());
        let mut open = Vec::new();
        let mut calls = p.calls.iter();
        let mut seen = vec![false; first];
        for item in range.clone() {
            if module.items[item].block != FUNCTION {
                return None;
            }
            let r = module.record(item);
            let _ = operands(r)?;
            let next = first + definitions.len();
            let (makes, root) = match r[0] {
                10 | 11 => (false, true),
                34 => {
                    let call = calls.next()?;
                    if call.item != item || call.next != next as u64 {
                        return None;
                    }
                    if edits.get(&item).is_some_and(Vec::is_empty) {
                        if call.makes {
                            return None;
                        }
                        continue;
                    }
                    // DXIL forbids an unused declaration. Keep at least the
                    // first call of each overload even if all results die.
                    let function = target(next, r[4], false)?;
                    let earlier = std::mem::replace(seen.get_mut(function)?, true);
                    (call.makes, !call.makes || !call.arithmetic || !earlier)
                }
                _ => (true, false),
            };
            if makes {
                definitions.push(instructions.len());
            }
            if root {
                open.push(instructions.len());
            }
            instructions.push(Inst {
                item,
                next,
                live: root,
            });
        }

        // Chase definitions from effects, including both ways round a loop.
        // Marking on insertion bounds the work even for cyclic PHIs.
        while let Some(i) = open.pop() {
            let Inst { item, next, .. } = instructions[i];
            let r = instruction(module, edits, item);
            for slot in operands(r)? {
                let value = target(next, r[slot], r[0] == 16)?;
                if let Some(local) = value.checked_sub(first) {
                    let &def = definitions.get(local)?;
                    if !std::mem::replace(&mut instructions[def].live, true) {
                        open.push(def);
                    }
                }
            }
        }
        let mut numbers: Vec<_> = (0..first).collect();
        numbers.reserve(definitions.len() + 1);
        let mut next = first;
        for &def in &definitions {
            numbers.push(next);
            next += usize::from(instructions[def].live);
        }
        if next == numbers.len() {
            return None;
        }
        numbers.push(next);
        Some(Self {
            range,
            instructions,
            numbers,
        })
    }

    pub(super) fn write(&self, module: &Module, edits: &Edits, out: &mut Out) -> Option<()> {
        let mut record = Vec::new();
        for inst in self.instructions.iter().filter(|inst| inst.live) {
            let r = instruction(module, edits, inst.item);
            let phi = r[0] == 16;
            let next = *self.numbers.get(inst.next)?;
            record.clear();
            record.extend_from_slice(r);
            for slot in operands(r)? {
                let old = target(inst.next, r[slot], phi)?;
                let new = *self.numbers.get(old)?;
                record[slot] = if phi {
                    (next.abs_diff(new) as u64) * 2 + u64::from(next < new)
                } else {
                    next.checked_sub(new)? as u64
                };
            }
            out.record(&record, module.items[inst.item].width);
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rollback_restores_the_original_trim_key() {
        for setting in ["0", " off ", "OFF", "false"] {
            assert_eq!(version(asked(setting)), b"without what nothing reads 1");
        }
        for setting in ["", "1", "on"] {
            assert_ne!(version(asked(setting)), version(false));
        }
    }

    #[test]
    fn only_scalar_math_intrinsics_can_disappear() {
        for name in [
            "dx.op.tertiary.f32",
            "dx.op.unary.i32",
            "dx.op.legacyF32ToF16",
            "dx.op.dot4.f32",
        ] {
            assert!(arithmetic(name));
        }
        for name in [
            "dx.op.waveReadLaneFirst.i32",
            "dx.op.barrier",
            "dx.op.atomicBinOp.i32",
            "dx.op.rawBufferLoad.i32",
            "dx.op.bufferStore.f32",
            "dx.op.storeVertexOutput.f32",
            "dx.op.tertiary.f32.other",
            "unknown",
        ] {
            assert!(!arithmetic(name));
        }
    }
}
