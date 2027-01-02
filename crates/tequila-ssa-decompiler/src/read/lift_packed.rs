//! A buffer read in a format of the instruction's own (`tbuffer_load_format`):
//! small numbers side by side in one word or two, taken apart by the unit that
//! reads them. A PC reads the words and takes them apart in the program.

use super::*;

/// What the bits of a component are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Coded {
    /// `x / max`, and with a sign no less than -1.
    Normal { signed: bool },
    /// The whole number as a float.
    Scaled { signed: bool },
    Whole { signed: bool },
    Half,
}

/// A format: the bits of each component, the first one lowest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Packed {
    bits: &'static [u32],
    coded: Coded,
}

impl Packed {
    /// The format by the hardware's number, where it is one of whole words.
    pub fn new(format: u8) -> Option<Self> {
        let (bits, first): (&[u32], u8) = match format {
            23..=29 => (&[16, 16], 23),
            50..=55 => (&[10, 10, 10, 2], 50),
            56..=61 => (&[8, 8, 8, 8], 56),
            65..=71 => (&[16, 16, 16, 16], 65),
            _ => return None,
        };
        let coded = match format - first {
            k @ 0..=1 => Coded::Normal { signed: k == 1 },
            k @ 2..=3 => Coded::Scaled { signed: k == 3 },
            k @ 4..=5 => Coded::Whole { signed: k == 5 },
            _ => Coded::Half,
        };
        Some(Packed { bits, coded })
    }

    /// The words that hold the first `n` components.
    pub fn words(self, n: u8) -> Option<u8> {
        let bits = self.bits.get(..usize::from(n))?.iter().sum::<u32>();
        Some(bits.div_ceil(32) as u8)
    }
}

impl Lift<'_, '_> {
    /// The first `n` components of the words that `a` loads, one register each.
    pub(super) fn unpacked(&mut self, a: Access, form: Packed, n: u8, data: &Operand, line: &Line) {
        let count = form.words(n).unwrap_or(1);
        let whole = self.access(a, Ty::of(Scalar::U32, count));
        self.now.push(Stmt::Let(whole));
        let word = |l: &mut Self, k: u32| match count {
            1 => whole,
            _ => l.push(Op::Part(k as u8), Ty::U32, &[whole], None),
        };
        let words: Vec<Value> = (0..count).map(|k| word(self, k.into())).collect();
        let mut at = 0;
        let mut parts = vec![];
        for &bits in &form.bits[..usize::from(n)] {
            parts.push(self.component(words[at as usize / 32], at % 32, bits, form.coded));
            at += bits;
        }
        self.result(data, &parts, line);
    }

    fn component(&mut self, word: Value, at: u32, bits: u32, coded: Coded) -> Value {
        let most = |bits: u32| ((1u64 << bits) - 1) as f32;
        match coded {
            Coded::Half => {
                let half = self.half(word, at == 16, Scalar::F16);
                self.push(Op::FromHalf, Ty::F32, &[half], None)
            }
            Coded::Whole { signed } => self.field(word, at, bits, signed),
            Coded::Scaled { signed } => self.scaled(word, at, bits, signed),
            Coded::Normal { signed: false } => {
                let x = self.scaled(word, at, bits, false);
                let by = self.constant((1.0 / most(bits)).to_bits(), Scalar::F32);
                self.float(Op::FloatMulZero, Scalar::F32, &[x, by])
            }
            Coded::Normal { signed: true } => {
                let x = self.scaled(word, at, bits, true);
                let by = self.constant((1.0 / most(bits - 1)).to_bits(), Scalar::F32);
                let x = self.float(Op::FloatMulZero, Scalar::F32, &[x, by]);
                let least = self.constant((-1.0f32).to_bits(), Scalar::F32);
                self.float(Op::FloatMax, Scalar::F32, &[x, least])
            }
        }
    }

    fn scaled(&mut self, word: Value, at: u32, bits: u32, signed: bool) -> Value {
        if (bits, signed) == (8, false) {
            return self.push(Op::ByteToFloat((at / 8) as u8), Ty::F32, &[word], Some(Scalar::U32));
        }
        let x = self.field(word, at, bits, signed);
        self.push(if signed { Op::SignedToFloat } else { Op::UnsignedToFloat }, Ty::F32, &[x], None)
    }

    fn field(&mut self, word: Value, at: u32, bits: u32, signed: bool) -> Value {
        let (first, count) = (self.word(at), self.word(bits));
        if signed {
            let (op, s) = if at + bits == 32 { (Op::ShiftRightSigned, None) } else { (Op::SignedField, Some(count)) };
            let args = [Some(word), Some(first), s];
            let args: Vec<Value> = args.into_iter().flatten().collect();
            return self.push(op, Ty::I32, &args, None);
        }
        if at == 0 {
            let mask = self.word(((1u64 << bits) - 1) as u32);
            return self.int(Op::And, &[word, mask]);
        }
        if at + bits == 32 {
            return self.int(Op::ShiftRight, &[word, first]);
        }
        self.int(Op::UnsignedField, &[word, first, count])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_is_known_by_its_number() {
        let bits = |f| Packed::new(f).map(|p| (p.bits.len(), p.coded));
        assert_eq!(bits(24), Some((2, Coded::Normal { signed: true })));
        assert_eq!(bits(29), Some((2, Coded::Half)));
        assert_eq!(bits(50), Some((4, Coded::Normal { signed: false })));
        assert_eq!(bits(60), Some((4, Coded::Whole { signed: false })));
        assert_eq!(bits(69), Some((4, Coded::Whole { signed: false })));
        assert_eq!(bits(14), None);
        let words = |f, n| Packed::new(f).unwrap().words(n);
        assert_eq!((words(56, 4), words(69, 2), words(69, 3), words(24, 3)), (Some(1), Some(1), Some(2), None));
    }
}
