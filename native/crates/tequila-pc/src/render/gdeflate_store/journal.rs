//! The journal: which payloads the store holds and where they lie.
//!
//! Records of one size in pages of 4 KiB. An append writes whole new pages, so a write that is cut short can spoil no record that was there
//! before it. Every record carries the BLAKE3 of itself: what is torn, zero or foreign is stepped over, and the rest stays valid.
//!
//! ```text
//!  0 magic u32 |  4 op u32  |  8 archive u64 | 16 entry u64 | 24 mips u32 | 28 layout u32 | 32 segment u64 | 40 offset u64
//! 48 stored u32 | 52 raw u32 | 56 used u64 | 64 BLAKE3 of the payload [32] | 96 BLAKE3 of these 96 bytes [32]
//! ```

use super::manifest::Key;

/// What journals and segments are written in: no append touches a sector an earlier one wrote.
pub(super) const PAGE: u64 = 4096;
pub(super) const RECORD: usize = 128;
const MAGIC: u32 = u32::from_le_bytes(*b"TGJ1");

/// `bytes` in whole pages.
pub(super) const fn pages(bytes: u64) -> u64 {
    bytes.saturating_add(PAGE - 1) / PAGE * PAGE
}

/// The bytes of `count` records written at once.
pub(super) const fn room_of(count: usize) -> u64 {
    pages((count as u64).saturating_mul(RECORD as u64))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Op {
    /// The payload of a key is here from now on (also when it was moved).
    Put,
    /// A key is gone.
    Remove,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Record {
    pub op: Op,
    pub key: Key,
    pub segment: u64,
    pub offset: u64,
    pub stored: u32,
    pub raw: u32,
    pub used: u64,
    pub sum: [u8; 32],
}

impl Record {
    pub fn bytes(&self) -> [u8; RECORD] {
        let mut out = [0; RECORD];
        let op: u32 = match self.op {
            Op::Put => 1,
            Op::Remove => 2,
        };
        out[..4].copy_from_slice(&MAGIC.to_le_bytes());
        out[4..8].copy_from_slice(&op.to_le_bytes());
        out[8..16].copy_from_slice(&self.key.archive_hash.to_le_bytes());
        out[16..24].copy_from_slice(&self.key.entry_id.to_le_bytes());
        out[24..28].copy_from_slice(&self.key.mip_mask.to_le_bytes());
        out[28..32].copy_from_slice(&self.key.layout_version.to_le_bytes());
        out[32..40].copy_from_slice(&self.segment.to_le_bytes());
        out[40..48].copy_from_slice(&self.offset.to_le_bytes());
        out[48..52].copy_from_slice(&self.stored.to_le_bytes());
        out[52..56].copy_from_slice(&self.raw.to_le_bytes());
        out[56..64].copy_from_slice(&self.used.to_le_bytes());
        out[64..96].copy_from_slice(&self.sum);
        let own = blake3::hash(&out[..96]);
        out[96..].copy_from_slice(own.as_bytes());
        out
    }

    /// The record in `bytes`, if it is one and whole.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; RECORD] = bytes.try_into().ok()?;
        if four(bytes, 0) != MAGIC || blake3::hash(&bytes[..96]).as_bytes()[..] != bytes[96..] {
            return None;
        }
        let op = match four(bytes, 4) {
            1 => Op::Put,
            2 => Op::Remove,
            _ => return None,
        };
        let mut sum = [0; 32];
        sum.copy_from_slice(&bytes[64..96]);
        Some(Self {
            op,
            key: Key { archive_hash: eight(bytes, 8), entry_id: eight(bytes, 16), mip_mask: four(bytes, 24), layout_version: four(bytes, 28) },
            segment: eight(bytes, 32),
            offset: eight(bytes, 40),
            stored: four(bytes, 48),
            raw: four(bytes, 52),
            used: eight(bytes, 56),
            sum,
        })
    }
}

fn four(bytes: &[u8; RECORD], at: usize) -> u32 {
    let mut out = [0; 4];
    out.copy_from_slice(&bytes[at..at + 4]);
    u32::from_le_bytes(out)
}

fn eight(bytes: &[u8; RECORD], at: usize) -> u64 {
    let mut out = [0; 8];
    out.copy_from_slice(&bytes[at..at + 8]);
    u64::from_le_bytes(out)
}

/// `records` as one append: whole pages, zeros behind the last.
pub(super) fn image(records: &[Record]) -> Vec<u8> {
    let mut out = Vec::with_capacity(room_of(records.len()) as usize);
    records.iter().for_each(|record| out.extend_from_slice(&record.bytes()));
    out.resize(room_of(records.len()) as usize, 0);
    out
}

/// What a journal says.
#[derive(Debug, Default)]
pub(super) struct Scan {
    /// The whole records, in the order they were written.
    pub records: Vec<Record>,
    /// Places with something in them that is no whole record.
    pub damaged: usize,
    /// Where the next append goes: behind the last page with a whole record.
    pub end: u64,
}

pub(super) fn scan(bytes: &[u8]) -> Scan {
    let mut out = Scan::default();
    for (i, slot) in bytes.chunks(RECORD).enumerate() {
        if let Some(record) = Record::read(slot) {
            out.records.push(record);
            out.end = room_of(i + 1);
        } else if slot.iter().any(|b| *b != 0) {
            out.damaged += 1;
        }
    }
    out
}
