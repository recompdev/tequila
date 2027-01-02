//! The LLVM 3.7 bitstream: blocks and unabbreviated records.

#[derive(Default)]
pub(super) struct Bitstream {
    words: Vec<u32>,
    cur: u64,
    bits: u32,
    /// The abbreviation width of each open block, and where its words begin.
    open: Vec<(u32, usize)>,
}

impl Bitstream {
    fn width(&self) -> u32 {
        self.open.last().map_or(2, |b| b.0)
    }

    fn emit(&mut self, v: u64, width: u32) {
        debug_assert!(width <= 32 && v >> width == 0);
        self.cur |= v << self.bits;
        self.bits += width;
        if self.bits >= 32 {
            self.words.push(self.cur as u32);
            self.cur >>= 32;
            self.bits -= 32;
        }
    }

    fn vbr(&mut self, mut v: u64, width: u32) {
        let hi = 1u64 << (width - 1);
        while v >= hi {
            self.emit(v & (hi - 1) | hi, width);
            v >>= width - 1;
        }
        self.emit(v, width);
    }

    fn align(&mut self) {
        if self.bits > 0 {
            self.words.push(self.cur as u32);
            self.cur = 0;
            self.bits = 0;
        }
    }

    pub fn magic(&mut self) {
        self.emit(0xDEC0_4342, 32);
    }

    pub fn enter(&mut self, id: u64, width: u32) {
        self.emit(1, self.width());
        self.vbr(id, 8);
        self.vbr(u64::from(width), 4);
        self.align();
        self.words.push(0);
        self.open.push((width, self.words.len()));
    }

    pub fn exit(&mut self) {
        self.emit(0, self.width());
        self.align();
        let (_, start) = self.open.pop().expect("an open block");
        self.words[start - 1] = (self.words.len() - start) as u32;
    }

    pub fn record(&mut self, code: u64, fields: &[u64]) {
        self.emit(3, self.width());
        self.vbr(code, 6);
        self.vbr(fields.len() as u64, 6);
        for &f in fields {
            self.vbr(f, 6);
        }
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.align();
        self.words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }
}

/// A signed number as the format keeps it: the sign in the low bit.
pub(super) fn signed(v: i64) -> u64 {
    if v >= 0 { (v as u64) << 1 } else { (v.unsigned_abs() << 1) | 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_blocks() {
        let mut w = Bitstream::default();
        w.vbr(5, 6);
        w.vbr(100, 6);
        assert_eq!(w.cur, 5 | (0b10_0100 << 6) | (3 << 12));
        let mut w = Bitstream::default();
        w.enter(8, 3);
        w.record(1, &[1]);
        w.exit();
        let bytes = w.finish();
        assert_eq!(bytes.len() % 4, 0);
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 1);
        assert_eq!(signed(-3), 7);
        assert_eq!(signed(2), 4);
    }
}
