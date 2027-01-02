//! Who patches which part of the program. The registry records claims; it writes no memory.

use crate::abi::Status;

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prologue {
    Plain = 0,
    CallRel32 = 1,
    JmpRel32 = 2,
    JmpIndirect = 3,
}

/// What already stands at the start of a function, to decide whether a hook can chain onto it.
pub fn classify_prologue(code: &[u8]) -> Prologue {
    match code {
        [0xE8, _, _, _, _, ..] => Prologue::CallRel32,
        [0xE9, _, _, _, _, ..] => Prologue::JmpRel32,
        [0xFF, 0x25, _, _, _, _, ..] | [0x48, 0xFF, 0x25, _, _, _, _, ..] => Prologue::JmpIndirect,
        // Absolute jumps, reported as indirect to keep the ABI v1 values:
        // `mov rax, imm64; jmp rax` and `push imm32; ret`.
        [0x48, 0xB8, _, _, _, _, _, _, _, _, 0xFF, 0xE0, ..] | [0x68, _, _, _, _, 0xC3, ..] => {
            Prologue::JmpIndirect
        }
        _ => Prologue::Plain,
    }
}

struct Claim {
    id: u64,
    /// `None`: reserved by the engine.
    owner: Option<String>,
    start: u64,
    end: u64,
    chainable: bool,
}

#[derive(Default)]
pub struct Registry {
    last_id: u64,
    claims: Vec<Claim>,
}

fn range(rva: u32, len: u32) -> Result<(u64, u64), Status> {
    let (start, end) = (u64::from(rva), u64::from(rva) + u64::from(len));
    if len == 0 || end > 1 << 32 {
        return Err(Status::InvalidArg);
    }
    Ok((start, end))
}

impl Registry {
    fn add(
        &mut self,
        owner: Option<String>,
        rva: u32,
        len: u32,
        chainable: bool,
    ) -> Result<u64, Status> {
        let (start, end) = range(rva, len)?;
        let taken = self
            .claims
            .iter()
            .any(|c| start < c.end && c.start < end && !(chainable && c.chainable));
        if taken {
            return Err(Status::Overlap);
        }
        self.last_id += 1;
        self.claims.push(Claim {
            id: self.last_id,
            owner,
            start,
            end,
            chainable,
        });
        Ok(self.last_id)
    }

    pub fn claim(
        &mut self,
        owner: &str,
        rva: u32,
        len: u32,
        chainable: bool,
    ) -> Result<u64, Status> {
        if owner.is_empty() {
            return Err(Status::InvalidArg);
        }
        self.add(Some(owner.to_owned()), rva, len, chainable)
    }

    pub fn claim_engine(&mut self, rva: u32, len: u32, chainable: bool) -> Result<u64, Status> {
        self.add(None, rva, len, chainable)
    }

    pub fn release_owner(&mut self, owner: &str) -> Result<(), Status> {
        let before = self.claims.len();
        self.claims.retain(|c| c.owner.as_deref() != Some(owner));
        if self.claims.len() == before {
            Err(Status::NotFound)
        } else {
            Ok(())
        }
    }

    pub fn remove(&mut self, id: u64) {
        self.claims.retain(|c| c.id != id);
    }

    pub fn is_claimed(&self, rva: u32, len: u32) -> bool {
        range(rva, len)
            .is_ok_and(|(start, end)| self.claims.iter().any(|c| start < c.end && c.start < end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlaps_need_both_sides_chainable() {
        let mut r = Registry::default();
        r.claim("a", 0x100, 16, false).unwrap();
        assert_eq!(r.claim("b", 0x10F, 1, false), Err(Status::Overlap));
        assert_eq!(r.claim("b", 0xF0, 17, true), Err(Status::Overlap));
        // Ranges that touch do not overlap.
        r.claim("b", 0x110, 5, true).unwrap();
        r.claim("b", 0xFB, 5, false).unwrap();
        r.claim("c", 0x110, 5, true).unwrap();
        assert_eq!(r.claim("d", 0x112, 1, false), Err(Status::Overlap));
    }

    #[test]
    fn engine_ranges_survive_release() {
        let mut r = Registry::default();
        r.claim_engine(0x200, 8, false).unwrap();
        assert_eq!(r.claim("mod", 0x204, 2, true), Err(Status::Overlap));
        r.claim("mod", 0x300, 2, false).unwrap();
        r.release_owner("mod").unwrap();
        assert_eq!(r.release_owner("mod"), Err(Status::NotFound));
        assert!(!r.is_claimed(0x300, 2));
        assert!(r.is_claimed(0x207, 1));
        assert!(!r.is_claimed(0x208, 1));
    }

    #[test]
    fn bad_ranges() {
        let mut r = Registry::default();
        assert_eq!(r.claim("a", 1, 0, false), Err(Status::InvalidArg));
        assert_eq!(r.claim("a", u32::MAX, 2, false), Err(Status::InvalidArg));
        assert_eq!(r.claim("", 1, 1, false), Err(Status::InvalidArg));
        r.claim("a", u32::MAX, 1, false).unwrap();
        assert!(!r.is_claimed(0, 0));
    }

    #[test]
    fn prologues() {
        assert_eq!(classify_prologue(&[0xE8, 1, 2, 3, 4]), Prologue::CallRel32);
        assert_eq!(
            classify_prologue(&[0xE9, 1, 2, 3, 4, 0x90]),
            Prologue::JmpRel32
        );
        assert_eq!(
            classify_prologue(&[0xFF, 0x25, 0, 0, 0, 0]),
            Prologue::JmpIndirect
        );
        assert_eq!(
            classify_prologue(&[0x48, 0xFF, 0x25, 0, 0, 0, 0]),
            Prologue::JmpIndirect
        );
        assert_eq!(
            classify_prologue(&[0x48, 0x89, 0x5C, 0x24, 0x08]),
            Prologue::Plain
        );
        // Too short to hold the instruction.
        assert_eq!(classify_prologue(&[0xE9, 1, 2]), Prologue::Plain);
        assert_eq!(classify_prologue(&[]), Prologue::Plain);
    }

    #[test]
    fn absolute_jump_prologues() {
        let mov_jmp = [0x48, 0xB8, 1, 2, 3, 4, 5, 6, 7, 8, 0xFF, 0xE0];
        let push_ret = [0x68, 1, 2, 3, 4, 0xC3];
        for code in [&mov_jmp[..], &push_ret[..]] {
            assert_eq!(
                classify_prologue(code),
                Prologue::JmpIndirect,
                "{code:02X?}"
            );
            assert_eq!(
                classify_prologue(&code[..code.len() - 1]),
                Prologue::Plain,
                "{code:02X?}"
            );
        }
        // A load or a push that is not followed by the jump.
        assert_eq!(
            classify_prologue(&[0x48, 0xB8, 1, 2, 3, 4, 5, 6, 7, 8, 0xC3, 0x90]),
            Prologue::Plain
        );
        assert_eq!(
            classify_prologue(&[0x68, 1, 2, 3, 4, 0x90]),
            Prologue::Plain
        );
    }
}
