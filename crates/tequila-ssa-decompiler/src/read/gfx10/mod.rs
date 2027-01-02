mod fields;
pub(crate) mod opcodes;
mod sp3;

pub use fields::{Cache, Dpp, Fields, NULL, Operand, Sdwa, Valu};

use std::collections::BTreeMap;

use crate::read::Refused;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Encoding {
    Sop2,
    Sopk,
    Sop1,
    Sopc,
    Sopp,
    Smem,
    Vop2,
    Vop1,
    Vopc,
    Vop3,
    Vop3p,
    Vintrp,
    Ds,
    Mubuf,
    Mtbuf,
    Mimg,
    Exp,
    Flat,
    Global,
    Scratch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    pub offset: usize,
    pub encoding: Encoding,
    pub opcode: u16,
    pub words: Vec<u32>,
    pub vgpr_base: (u16, u16),
    name: Option<&'static str>,
}

impl Instruction {
    pub fn new(offset: usize, encoding: Encoding, opcode: u16, words: Vec<u32>) -> Self {
        Self { offset, encoding, opcode, words, vgpr_base: (0, 0), name: name(encoding, opcode) }
    }

    pub fn name(&self) -> Option<&'static str> {
        self.name
    }
}

pub fn decode(code: &[u8]) -> Result<Vec<Instruction>, Refused> {
    if !code.len().is_multiple_of(4) {
        return Err(isa(code.len(), "code size is not a multiple of 4"));
    }
    let mut found = BTreeMap::new();
    let mut pending = vec![0usize];
    while let Some(mut offset) = pending.pop() {
        while !found.contains_key(&offset) {
            let inst = instruction(code, offset)?;
            let next = offset + 4 * inst.words.len();
            let flow = control(&inst, code, |at| {
                found.range(..at).next_back().map(|(_, i)| i)
            })?;
            found.insert(offset, inst);
            match flow {
                Flow::Next => offset = next,
                Flow::Stop => break,
                Flow::Jump(target) => offset = target,
                Flow::Branch(target) => {
                    pending.push(target);
                    offset = next;
                }
            }
        }
    }
    let list: Vec<Instruction> = found.into_values().collect();
    if let Some(w) = list
        .windows(2)
        .find(|w| w[0].offset + 4 * w[0].words.len() > w[1].offset)
    {
        return Err(isa(w[1].offset, "a branch lands inside an instruction"));
    }
    Ok(list)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Next,
    Stop,
    Jump(usize),
    Branch(usize),
}

pub fn control<'a>(
    inst: &Instruction,
    code: &[u8],
    before: impl Fn(usize) -> Option<&'a Instruction>,
) -> Result<Flow, Refused> {
    Ok(match flow(inst, inst.offset + 4 * inst.words.len(), code.len())? {
        Flow::Stop if inst.name() == Some("s_setpc_b64") => {
            far_jump(before, inst, code.len())?.map_or(Flow::Stop, |to| Flow::Jump(landing(code, inst.offset, to)))
        }
        flow => flow,
    })
}

fn flow(inst: &Instruction, next: usize, len: usize) -> Result<Flow, Refused> {
    let target = || {
        let delta = 4 * i64::from(inst.words[0] as u16 as i16);
        usize::try_from(next as i64 + delta)
            .ok()
            .filter(|&t| t < len)
            .ok_or(isa(inst.offset, "branch target outside the code"))
    };
    Ok(match (inst.encoding, inst.name().unwrap_or("")) {
        (
            Encoding::Sopp,
            "s_endpgm" | "s_endpgm_saved" | "s_endpgm_ordered_ps_done" | "s_code_end",
        ) => Flow::Stop,
        (Encoding::Sopp, "s_branch") => Flow::Jump(target()?),
        (Encoding::Sopp, name) if name.starts_with("s_cbranch_") => Flow::Branch(target()?),
        (Encoding::Sopk, "s_call_b64") => Flow::Branch(target()?),
        (Encoding::Sop1, "s_setpc_b64") => Flow::Stop,
        _ => Flow::Next,
    })
}

fn far_jump<'a>(
    before: impl Fn(usize) -> Option<&'a Instruction>,
    setpc: &Instruction,
    len: usize,
) -> Result<Option<usize>, Refused> {
    let n = setpc.words[0] & 0xFF;
    let mut delta = None;
    let mut at = setpc.offset;
    for _ in 0..4 {
        let Some(prev) = before(at) else {
            break;
        };
        if prev.offset + 4 * prev.words.len() != at {
            break;
        }
        let w = prev.words[0];
        let (sdst, ssrc0, ssrc1) = ((w >> 16) & 0x7F, w & 0xFF, (w >> 8) & 0xFF);
        match (prev.encoding, prev.name()) {
            (Encoding::Sop2, Some(op @ ("s_add_u32" | "s_sub_u32")))
                if sdst == n && ssrc0 == n && ssrc1 == 0xFF && delta.is_none() =>
            {
                let literal = i64::from(prev.words[1] as i32);
                delta = Some(if op == "s_add_u32" { literal } else { -literal });
            }
            (Encoding::Sop1, Some("s_getpc_b64")) if sdst == n => {
                let Some(delta) = delta else { break };
                return usize::try_from(prev.offset as i64 + 4 + delta)
                    .ok()
                    .filter(|&t| t < len)
                    .map(Some)
                    .ok_or(isa(setpc.offset, "far jump target outside the code"));
            }
            _ => {}
        }
        at = prev.offset;
    }
    Ok(None)
}

/// Where a far jump at `from` leads that says it leads to `to`.
///
/// ```text
///       s_cbranch_execz ELSE          TO:   s_cbranch_execz ELSE
/// TO:   s_branch THEN                       s_branch THEN
///       s_nop
/// ELSE: s_andn2 exec, saved, exec     ELSE: s_andn2 exec, saved, exec
/// ```
///
/// Where the end of THEN is too far from ELSE for a branch, the console's
/// assembler goes back by a computed distance, and that is 8 bytes too long in
/// four of the title's programs: the lanes land on the way into THEN, or on the
/// test that leads there, and never leave it. Nothing in THEN could have changed
/// for them: the way back is meant to end at ELSE. That ELSE turns to the lanes
/// THEN left out is what tells it from a loop, which may well come back to such a
/// test.
fn landing(code: &[u8], from: usize, to: usize) -> usize {
    const SKIP: u32 = 0xBF88_0000;
    const BRANCH: u32 = 0xBF82;
    const NOP: u32 = 0xBF80_0000;
    let word = |at: usize| Some(u32::from_le_bytes(*code.get(at..)?.first_chunk()?));
    let skips = |at: Option<usize>, words: u32| at.and_then(word) == Some(SKIP + words);
    let into_then = |at: usize| word(at).is_some_and(|w| w >> 16 == BRANCH);
    // `s_andn2_b32` or `_b64`, of a mask saved in s0 to vcc.
    let else_side = |at: usize| word(at).is_some_and(|w| w & 0xFF7F_FF00 == 0x8A7E_7E00 && w & 0xFF < 108);
    let behind_the_test = skips(to.checked_sub(4), 2) && into_then(to) && word(to + 4) == Some(NOP);
    let on_the_test = skips(Some(to), 1) && into_then(to + 4);
    if to < from && (behind_the_test || on_the_test) && else_side(to + 8) { to + 8 } else { to }
}

fn instruction(code: &[u8], offset: usize) -> Result<Instruction, Refused> {
    let word = |i: usize| {
        code.get(offset + 4 * i..offset + 4 * i + 4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")))
            .ok_or(isa(offset, "instruction runs past the end of the code"))
    };
    let w = word(0)?;
    let (encoding, opcode, len) = if w >> 31 == 0 {
        let src0 = w & 0x1FF;
        let extra = usize::from(matches!(src0, 0xFF | 0xF9 | 0xFA | 0xE9 | 0xEA));
        match w >> 25 {
            0x3F => (Encoding::Vop1, (w >> 9) & 0xFF, 1 + extra),
            0x3E => (Encoding::Vopc, (w >> 17) & 0xFF, 1 + extra),
            op => {
                let mk_ak = name(Encoding::Vop2, op as u16).is_some_and(|n| {
                    matches!(
                        n,
                        "v_madmk_f32"
                            | "v_madak_f32"
                            | "v_fmamk_f32"
                            | "v_fmaak_f32"
                            | "v_madmk_f16"
                            | "v_madak_f16"
                            | "v_fmamk_f16"
                            | "v_fmaak_f16"
                    )
                });
                (Encoding::Vop2, op, 1 + extra.max(usize::from(mk_ak)))
            }
        }
    } else if w >> 30 == 0b10 {
        let literal = |srcs: &[u32]| 1 + usize::from(srcs.contains(&0xFF));
        match w >> 23 {
            0x17D => (Encoding::Sop1, (w >> 8) & 0xFF, literal(&[w & 0xFF])),
            0x17E => (
                Encoding::Sopc,
                (w >> 16) & 0x7F,
                literal(&[w & 0xFF, (w >> 8) & 0xFF]),
            ),
            0x17F => (Encoding::Sopp, (w >> 16) & 0x7F, 1),
            _ if w >> 28 == 0b1011 => {
                let op = (w >> 23) & 0x1F;
                let imm32 = name(Encoding::Sopk, op as u16) == Some("s_setreg_imm32_b32");
                (Encoding::Sopk, op, 1 + usize::from(imm32))
            }
            _ => (
                Encoding::Sop2,
                (w >> 23) & 0x7F,
                literal(&[w & 0xFF, (w >> 8) & 0xFF]),
            ),
        }
    } else {
        let vop3 =
            |w1: u32| 2 + usize::from([w1, w1 >> 9, w1 >> 18].iter().any(|s| s & 0x1FF == 0xFF));
        match w >> 26 {
            0x32 => (Encoding::Vintrp, (w >> 16) & 0x3, 1),
            0x33 => (Encoding::Vop3p, (w >> 16) & 0x7F, vop3(word(1)?)),
            0x35 => (Encoding::Vop3, (w >> 16) & 0x3FF, vop3(word(1)?)),
            0x36 => (Encoding::Ds, (w >> 18) & 0xFF, 2),
            0x37 => {
                let encoding = match (w >> 14) & 3 {
                    0 => Encoding::Flat,
                    1 => Encoding::Scratch,
                    2 => Encoding::Global,
                    _ => return Err(isa(offset, "reserved FLAT segment")),
                };
                (encoding, (w >> 18) & 0x7F, 2)
            }
            0x38 => (Encoding::Mubuf, (w >> 18) & 0x7F | (w >> 25 & 1) << 7, 2),
            0x3A => (
                Encoding::Mtbuf,
                (w >> 16) & 0x7 | (word(1)? >> 21 & 1) << 3,
                2,
            ),
            0x3C => (
                Encoding::Mimg,
                (w >> 18) & 0x7F | (w & 1) << 7,
                2 + (w as usize >> 1 & 3),
            ),
            0x3D => (Encoding::Smem, (w >> 18) & 0xFF, 2),
            0x3E => (Encoding::Exp, 0, 2),
            _ => return Err(isa(offset, "unknown encoding")),
        }
    };
    let opcode = opcode as u16;
    Ok(Instruction {
        offset,
        encoding,
        opcode,
        words: (0..len).map(word).collect::<Result<_, _>>()?,
        vgpr_base: (0, 0),
        name: name(encoding, opcode),
    })
}

fn name(encoding: Encoding, opcode: u16) -> Option<&'static str> {
    use opcodes as t;
    let (table, op) = match encoding {
        Encoding::Sop2 => (t::SOP2, opcode),
        Encoding::Sopk => (t::SOPK, opcode),
        Encoding::Sop1 => (t::SOP1, opcode),
        Encoding::Sopc => (t::SOPC, opcode),
        Encoding::Sopp => (t::SOPP, opcode),
        Encoding::Smem => (t::SMEM, opcode),
        Encoding::Vop2 => (t::VOP2, opcode),
        Encoding::Vop1 => (t::VOP1, opcode),
        Encoding::Vopc => (t::VOPC, opcode),
        Encoding::Vop3 => match opcode {
            0x000..0x100 => (t::VOPC, opcode),
            0x100..0x140 => (t::VOP2, opcode - 0x100),
            0x180..0x200 => (t::VOP1, opcode - 0x180),
            _ => (t::VOP3, opcode),
        },
        Encoding::Vop3p => (t::VOP3P, opcode),
        Encoding::Vintrp => (t::VINTRP, opcode),
        Encoding::Ds => (t::DS, opcode),
        Encoding::Mubuf => (t::MUBUF, opcode),
        Encoding::Mtbuf => (t::MTBUF, opcode),
        Encoding::Mimg => (t::MIMG, opcode),
        Encoding::Exp => return Some("exp"),
        Encoding::Flat => (t::FLAT, opcode),
        Encoding::Global => (t::GLOBAL, opcode),
        Encoding::Scratch => (t::SCRATCH, opcode),
    };
    table
        .binary_search_by_key(&op, |&(o, _)| o)
        .ok()
        .map(|i| table[i].1)
}

fn isa(offset: usize, reason: &'static str) -> Refused {
    Refused::Code { offset, reason }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S_ENDPGM: u32 = 0xBF81_0000;
    const fn sopp(op: u32, simm16: i16) -> u32 {
        0xBF80_0000 | op << 16 | simm16 as u16 as u32
    }

    fn bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    fn summary(code: &[u32]) -> Vec<(usize, usize, &'static str)> {
        decode(&bytes(code))
            .unwrap()
            .iter()
            .map(|i| (i.offset, i.words.len(), i.name().unwrap_or("?")))
            .collect()
    }

    #[test]
    fn flat_offsets_ignore_bit_eleven() {
        let offset = |word0: u32| {
            let code = bytes(&[word0, 0x0000_0001, S_ENDPGM]);
            match decode(&code).unwrap()[0].fields(false) {
                Fields::Flat { offset, .. } => offset,
                fields => panic!("{fields:?}"),
            }
        };
        assert_eq!(offset(0xDC30_0800), 0);
        assert_eq!(offset(0xDC30_0FFF), 0x7FF);
    }

    #[test]
    fn tables_are_sorted() {
        for t in [
            opcodes::SOP2,
            opcodes::SOPK,
            opcodes::SOP1,
            opcodes::SOPC,
            opcodes::SOPP,
            opcodes::SMEM,
            opcodes::VOP2,
            opcodes::VOP1,
            opcodes::VOPC,
            opcodes::VOP3,
            opcodes::VOP3P,
            opcodes::VINTRP,
            opcodes::DS,
            opcodes::MUBUF,
            opcodes::MTBUF,
            opcodes::MIMG,
            opcodes::FLAT,
            opcodes::GLOBAL,
            opcodes::SCRATCH,
        ] {
            assert!(t.windows(2).all(|w| w[0].0 < w[1].0));
        }
    }

    #[test]
    fn lengths_and_names() {
        let code = [
            0xBE80_03FF,
            0x3F80_0000,
            0x0600_0000,
            0xD54B_0000,
            0x03FE_0000,
            0x4000_0000,
            0xF080_0F0A,
            0,
            0,
            0xF800_080F,
            0,
            S_ENDPGM,
        ];
        assert_eq!(
            summary(&code),
            [
                (0, 2, "s_mov_b32"),
                (8, 1, "v_add_f32"),
                (12, 3, "v_fma_f32"),
                (24, 3, "image_sample"),
                (36, 2, "exp"),
                (44, 1, "s_endpgm"),
            ]
        );
    }

    #[test]
    fn follows_branches_and_skips_data() {
        let code = [
            sopp(0x04, 1),
            sopp(0x02, 1),
            S_ENDPGM,
            S_ENDPGM,
            S_ENDPGM,
            0xFFFF_FFFF,
        ];
        let found: Vec<_> = summary(&code).iter().map(|i| i.0).collect();
        assert_eq!(found, [0, 4, 8, 12]);
    }

    #[test]
    fn follows_far_jumps() {
        let code = [
            0xBE88_1F00,
            0x8008_FF08,
            20,
            0x8209_8009,
            0xBE80_2008,
            0xFFFF_FFFF,
            S_ENDPGM,
        ];
        let found: Vec<_> = summary(&code).iter().map(|i| (i.0, i.2)).collect();
        assert_eq!(
            found,
            [
                (0, "s_getpc_b64"),
                (4, "s_add_u32"),
                (12, "s_addc_u32"),
                (16, "s_setpc_b64"),
                (24, "s_endpgm"),
            ]
        );
        assert_eq!(summary(&[0xBE80_2018, S_ENDPGM]).len(), 1);
    }

    #[test]
    fn follows_far_jumps_backward() {
        let code = [
            sopp(0x02, 1),
            S_ENDPGM,
            0xBE88_1F00,
            0x8008_FF08,
            0xFFFF_FFF8,
            0x8209_C109,
            0xBE80_2008,
        ];
        let found: Vec<_> = summary(&code).iter().map(|i| (i.0, i.2)).collect();
        assert_eq!(
            found,
            [
                (0, "s_branch"),
                (4, "s_endpgm"),
                (8, "s_getpc_b64"),
                (12, "s_add_u32"),
                (20, "s_addc_u32"),
                (24, "s_setpc_b64"),
            ]
        );
    }

    #[test]
    fn a_far_jump_back_that_is_short_of_the_else_side_goes_there() {
        // `s_getpc_b64 s[8:9]`, `s_sub_u32`, `s_subb_u32`, `s_setpc_b64`.
        let back = |distance: u32| [0xBE88_1F00, 0x8088_FF08, distance, 0x8289_8009, 0xBE80_2008];
        let of = |second: u32, distance: u32| {
            // The branch over the way into THEN, that way, ELSE, THEN.
            let mut code = vec![sopp(0x08, 2), sopp(0x02, 3), second, 0x8A7E_7E0D, S_ENDPGM];
            code.extend(back(distance));
            let code = bytes(&code);
            let list = decode(&code).unwrap();
            let (last, before) = list.split_last().unwrap();
            control(last, &code, |at| before.iter().rfind(|i| i.offset < at)).unwrap()
        };
        // The distance counts from byte 24.
        assert_eq!(of(sopp(0, 0), 20), Flow::Jump(12), "on the way into THEN");
        assert_eq!(of(sopp(0, 0), 12), Flow::Jump(12), "on ELSE");
        assert_eq!(of(sopp(0, 0), 24), Flow::Jump(0), "on the test itself");
        assert_eq!(of(sopp(0, 1), 20), Flow::Jump(4), "something else behind the branch");
    }

    #[test]
    fn a_far_jump_back_onto_the_test_of_an_else_side_goes_there() {
        // `s_getpc_b64 s[8:9]`, `s_sub_u32`, `s_subb_u32`, `s_setpc_b64`.
        let back = |distance: u32| [0xBE88_1F00, 0x8088_FF08, distance, 0x8289_8009, 0xBE80_2008];
        // The branch over the way into THEN, that way, ELSE, THEN.
        let of = |skip: i16, side: u32, distance: u32| {
            let mut code = vec![sopp(0x08, skip), sopp(0x02, 2), side, S_ENDPGM];
            code.extend(back(distance));
            let code = bytes(&code);
            let list = decode(&code).unwrap();
            let (last, before) = list.split_last().unwrap();
            control(last, &code, |at| before.iter().rfind(|i| i.offset < at)).unwrap()
        };
        // `s_andn2_b32 exec_lo, s15, exec_lo`; the distance counts from byte 20.
        let side = 0x8A7E_7E0F;
        assert_eq!(of(1, side, 20), Flow::Jump(8), "on the test");
        assert_eq!(of(1, side | 1 << 23, 20), Flow::Jump(8), "the same of 64 lanes");
        assert_eq!(of(1, side, 12), Flow::Jump(8), "on ELSE");
        // No else side stands there: a loop that comes back to its test.
        assert_eq!(of(1, 0x877E_7E0F, 20), Flow::Jump(0), "`s_and_b32` of the same");
        assert_eq!(of(1, 0x8A0E_7E0F, 20), Flow::Jump(0), "into another register");
        assert_eq!(of(1, 0x8A7E_0F7E, 20), Flow::Jump(0), "lanes that leave a loop");
        assert_eq!(of(1, 0xBF80_0000, 20), Flow::Jump(0), "`s_nop`");
        assert_eq!(of(2, side, 20), Flow::Jump(0), "a test that skips more");
    }

    #[test]
    fn s_ttracedata_imm_is_sopp_0x28() {
        let code = bytes(&[0xBFA8_1234, S_ENDPGM]);
        assert_eq!(decode(&code).unwrap()[0].name(), Some("s_ttracedata_imm"));
    }

    #[test]
    fn rejects_bad_code() {
        assert!(decode(&[0; 3]).is_err(), "size not a multiple of 4");
        assert!(
            decode(&bytes(&[sopp(0x02, 100)])).is_err(),
            "branch out of range"
        );
        assert!(
            decode(&bytes(&[0xBE80_03FF])).is_err(),
            "literal past the end"
        );
        assert!(
            decode(&bytes(&[0xE400_0000, 0])).is_err(),
            "unknown encoding"
        );
        assert!(decode(&bytes(&[sopp(0x04, 1), 0xBE80_03FF, S_ENDPGM, S_ENDPGM])).is_err());
    }
}
