//! A container by hand, for tests of what is done by a container's digest.

/// A compute program of one lane a group that ends at once, in a container with
/// this digest.
pub fn empty_compute(digest: [u8; 16]) -> Vec<u8> {
    const RECORD: usize = 0x100;
    // The stage's own words stand behind the 0x54 bytes that all stages have.
    const STAGE: usize = RECORD + 0x54;
    const CODE: usize = 0x200;
    // Where each stage's record is, and none of any.
    let mut all = 0xDEAD_BEEF_u32.to_le_bytes().repeat(CODE / 4);
    all[RECORD..].fill(0);
    let mut put = |at: usize, word: u32| all[at..at + 4].copy_from_slice(&word.to_le_bytes());
    put(0x60, RECORD as u32);
    put(0x64, 0);
    let common = [(0, CODE as u32), (8, 4), (0x40, 0x2_0306), (0x44, 0xC0)];
    common.into_iter().for_each(|(at, word)| put(RECORD + at, word));
    // One entry point, and the group's lanes.
    [0, 0x14, 0x28, 0x2C, 0x30].into_iter().for_each(|at| put(STAGE + at, 1));
    // s_endpgm
    all.extend(0xBF81_0000_u32.to_le_bytes());
    let native = [b"FSSM".as_slice(), &0x101_u32.to_le_bytes(), &[0; 8], &all].concat();
    // The part has one blob, of the kind that is not packed.
    let head = [1, 0, 0x0C, 0x30, native.len() as u32].map(u32::to_le_bytes).concat();
    let part = [&[0; 0x18], b"XDAT".as_slice(), &head, &native].concat();
    // A version, a size that nobody reads, the number of parts and their places.
    let words = [1, 0, 1, 0x24].map(u32::to_le_bytes).concat();
    let size = (part.len() as u32).to_le_bytes();
    [b"DXBC".as_slice(), &digest, &words, b"DXIL", &size, &part].concat()
}
