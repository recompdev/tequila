//! What the record says beside the facts the reader takes. Each word has its
//! name and the values it has in the programs read so far; with another value
//! the program is refused by that name, because the word may then ask for
//! something the reader does not do. Places and lengths inside the container
//! change with every program and are not listed.

use super::super::Refused;
use super::super::container::{bad, bytes, u32_at};

/// The bits of one word, the values they may have, and why another is refused.
struct Word(usize, u32, &'static [u32], &'static str);

const ALL: u32 = u32::MAX;
/// Where an address in the container is absent.
const ABSENT: u32 = 0xDEAD_BEEF;

/// The part every stage has.
const COMMON: &[Word] = &[
    Word(0x10, ALL, &[0], "word 0x10 of the record, which is always 0"),
    // Bit 5, the size of a wave, is read; the user words are above.
    Word(0x14, 0xFFD8, &[0], "a flag of the record that no program has"),
    Word(0x1C, ALL, &[0], "word 0x1c of the record, which is always 0"),
    Word(0x20, ALL, &[0], "word 0x20 of the record, which is always 0"),
    Word(0x24, ALL, &[0], "word 0x24 of the record, which is always 0"),
    Word(0x44, ALL, &[0xC0], "another float mode than small 32-bit numbers taken as 0"),
    Word(0x48, ALL, &[0], "memory of its own for each lane"),
    Word(0x50, 0xF_FC00, &[0], "vector registers shared between waves"),
];

const HEAD: &[Word] = &[
    Word(0, ALL, &[1], "code with several entry points"),
    Word(4, ALL, &[0], "word 4 of the stage, which is always 0"),
    Word(8, ALL, &[0], "word 8 of the stage, which is always 0"),
    Word(0x10, ALL, &[0], "word 0x10 of the stage, which is always 0"),
    Word(0x14, ALL, &[1], "word 0x14 of the stage, which is always 1"),
];

const COMPUTE: &[Word] = &[
    // Read: user words, the parts of the group and thread id, group memory.
    Word(0x24, 0xFF00_6441, &[0], "a value the console gives at the start that no compute program has"),
    Word(0x24, 3 << 11, &[0, 1 << 11, 2 << 11], "a thread id of four parts"),
];

const PIXEL: &[Word] = &[
    // The user words, and the number of the wave that an ordered program asks for.
    Word(0x128, !(0x3E | 1 << 25), &[0], "a value the console gives at the start that no pixel program has"),
    Word(0x12C, ALL, &[0, 1], "a depth export of another format"),
    // How many attributes are interpolated; the list says it.
    Word(0x130, !0x3F, &[0], "a control of the interpolation that no program has"),
    // Bit 0: depth is written. 4 and 5: when the depth test runs. 9 and 10: the
    // program runs for what it stores, even where nothing is seen. 13 and 14:
    // which way the depth written may differ. 16: a part of it runs in the order
    // of the triangles, which its lines say too (`read::ordered`).
    Word(0x138, !0x1_7671, &[0], "a depth control that no program has"),
    Word(0x138, 3 << 13, &[0, 1 << 13, 2 << 13], "a depth control that no program has"),
    // Where in the pixel its position is taken: all places are one without
    // several samples.
    Word(0x140, ALL, &[0, 1], "the position of a pixel at a sample"),
    Word(0x144, ALL, &[0], "the vertex a flat value comes from, asked for"),
];

/// Of a vertex program, with or without a geometry program behind it.
const VERTEX: &[Word] = &[
    Word(0x1A4, ALL, &[0], "values of the vertices written to a buffer"),
    // How many vector registers start filled, in front of the fetched ones.
    Word(0x1A8, ALL, &[0, 3], "start values of a vertex that no program has"),
];

const MESH: &[Word] = &[
    Word(0x198, ALL, &[0], "word 0x198 of a mesh program, which is always 0"),
    Word(0x19C, ALL, &[0], "a mesh program with the output of a geometry program"),
    Word(0x1A0, ALL, &[0], "a mesh program with instances"),
    Word(0x1A4, ALL, &[0], "word 0x1a4 of a mesh program, which is always 0"),
    Word(0x1A8, ALL, &[1], "a mesh program with another form of its triangles"),
    Word(0x1AC, ALL, &[ABSENT], "a mesh program with a second program behind it"),
];

const GEOMETRY: &[Word] = &[
    Word(0x24, !0x3E, &[0], "a value the console gives at the start that no geometry program has"),
    Word(0x28, ALL, &[0xC3_0302], "a geometry program that makes something else than triangles"),
];

/// The hardware's stage, the author's, and the machine.
const STAGES: [(Slot, u32); 6] = [
    (Slot::Compute, 0x2_0306),
    (Slot::Pixel, 0x2_0105),
    (Slot::Vertex, 0x2_0004),
    (Slot::Mesh, 0x2_0607),
    (Slot::BeforeGeometry, 0x2_0002),
    (Slot::Geometry, 0x2_0203),
];

/// The program of a container by where its record stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Compute,
    Pixel,
    Vertex,
    Mesh,
    BeforeGeometry,
    Geometry,
}

/// Refuses a record with something in it that no program read so far has.
/// `record` is the part every stage has, `stage` what follows it.
pub fn known(slot: Slot, record: &[u8], stage: &[u8]) -> Result<(), Refused> {
    all(record, COMMON)?;
    all(stage, HEAD)?;
    if STAGES.iter().any(|&(s, id)| s == slot && u32_at(record, 0x40) != Ok(id)) {
        return Err(bad("a record of another stage or machine than its place says"));
    }
    // The console's own program that fetches the rows, and the registers that
    // have its address: of a vertex program only.
    let own = u32_at(record, 0x14)?;
    let fetch = matches!(slot, Slot::Vertex | Slot::BeforeGeometry) && own & 4 != 0;
    let flag = if slot == Slot::Geometry { 1 } else { 4 * u32::from(fetch) };
    if fetch != (matches!(slot, Slot::Vertex | Slot::BeforeGeometry) && u32_at(stage, 0xC4)? != 0) {
        return Err(bad("vertex rows that nobody fetches"));
    }
    if own & 7 != flag || own >> 24 != u32_at(record, 0x18)? || !fetch && own >> 24 != 0 {
        return Err(bad("a program of the console's own in front of the code"));
    }
    match slot {
        Slot::Compute => all(stage, COMPUTE),
        Slot::Pixel => all(stage, PIXEL).and_then(|()| pixel(stage)),
        Slot::Vertex | Slot::BeforeGeometry => all(stage, VERTEX).and_then(|()| fetched(stage)).and_then(|()| exported(slot, stage)),
        Slot::Mesh => all(stage, MESH).and_then(|()| mesh(stage, own >> 16 & 0xFF)).and_then(|()| exported(slot, stage)),
        Slot::Geometry => all(stage, GEOMETRY),
    }
}

fn all(data: &[u8], words: &[Word]) -> Result<(), Refused> {
    for &Word(at, bits, values, what) in words {
        if !values.contains(&(u32_at(data, at)? & bits)) {
            return Err(bad(what));
        }
    }
    Ok(())
}

fn list(data: &[u8], at: usize, count: usize, size: usize) -> Result<std::slice::ChunksExact<'_, u8>, Refused> {
    let count = u32_at(data, count)?;
    Ok(bytes(data, at as u64, size as u64 * u64::from(count))?.chunks_exact(size))
}

/// Usages of a row: any value, or the distances the rasteriser takes too.
const GENERIC: u8 = 6;
const CLIP: u8 = 7;
const CULL: u8 = 8;

/// The rows of a pixel program and the targets it writes.
fn pixel(stage: &[u8]) -> Result<(), Refused> {
    for e in list(stage, 0x24, 0x124, 8)? {
        // 2 is the mask of components, 6 the export of the stage before it.
        if !matches!(e[0], GENERIC | CLIP) || e[2] > 15 || e[4] != 0 {
            return Err(bad("an attribute of a usage or with a default that no program has"));
        }
        // Bit 0: flat, bit 1: smooth. The reader takes the three behind them.
        if !matches!(e[7] & 0b1110_0011, 1 | 2) {
            return Err(bad("an attribute with flags that no program has"));
        }
    }
    // The targets by the author's numbers here, one behind the other there.
    let written = u32_at(stage, 0x13C)?;
    let targets = (0..8).filter(|t| written >> (4 * t) & 15 == 15).count();
    let patched = |k: usize| u32_at(stage, 0x14C + k * 0x194).map(|at| at != ALL);
    for k in 0..8 {
        if !matches!(written >> (4 * k) & 15, 0 | 15) || patched(k)? != (k < targets) {
            return Err(bad("targets whose masks and exports do not agree"));
        }
    }
    Ok(())
}

fn fetched(stage: &[u8]) -> Result<(), Refused> {
    for e in list(stage, 0x24, 0xC4, 5)? {
        // The last byte is the number of the last component the program reads.
        if e[0] != GENERIC || !(1..=15).contains(&e[2]) || u32::from(e[4]) != e[2].ilog2() {
            return Err(bad("a vertex row of a usage or a size that no program has"));
        }
    }
    Ok(())
}

fn exported(slot: Slot, stage: &[u8]) -> Result<(), Refused> {
    for e in list(stage, 0xC8, 0x188, 6)? {
        // Only a geometry program is given the position like the others.
        let known = matches!(e[0], GENERIC | CLIP | CULL) || slot == Slot::BeforeGeometry && e[..] == [0; 6];
        if !known || e[4] != 0 || !matches!(e[5], 0 | 1 | 3) {
            return Err(bad("an export of a usage or with flags that no program has"));
        }
    }
    Ok(())
}

/// `words`: the user words the common part has.
fn mesh(stage: &[u8], words: u32) -> Result<(), Refused> {
    let info = bytes(stage, 0x448, 8)?;
    if info[7] != 2 {
        return Err(bad("a mesh program that makes something else than triangles"));
    }
    if u32::from(info[6]) != words {
        return Err(bad("a mesh program that counts its user words twice and not alike"));
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Writes into empty places what every program of a stage has.
    pub fn usual(slot: Slot, record: &mut [u8], stage: &mut Vec<u8>) {
        stage.resize(stage.len().max(0x450), 0);
        let fetches = matches!(slot, Slot::Vertex | Slot::BeforeGeometry) && stage[0xC4] != 0;
        let put = |data: &mut [u8], at: usize, word: u32| {
            let old = u32_at(data, at).unwrap();
            data[at..at + 4].copy_from_slice(&(old | word).to_le_bytes());
        };
        put(record, 0x40, STAGES.iter().find(|s| s.0 == slot).unwrap().1);
        let own = if fetches { 4 << 24 | 4 } else { u32::from(slot == Slot::Geometry) };
        put(record, 0x14, own);
        put(record, 0x18, own >> 24);
        let words = COMMON.iter().map(|w| (true, w)).chain(HEAD.iter().map(|w| (false, w)));
        let of = match slot {
            Slot::Mesh => MESH,
            Slot::Geometry => GEOMETRY,
            _ => &[],
        };
        for (common, &Word(at, _, values, _)) in words.chain(of.iter().map(|w| (false, w))) {
            put(if common { &mut *record } else { &mut *stage }, at, values[0]);
        }
        if slot == Slot::Mesh {
            stage[0x44F] = 2;
        }
    }

    const NAMES: [Slot; 6] = [Slot::Compute, Slot::Pixel, Slot::Vertex, Slot::Mesh, Slot::BeforeGeometry, Slot::Geometry];

    fn usual_record(slot: Slot) -> (Vec<u8>, Vec<u8>) {
        let (mut record, mut stage) = (vec![0; 0x54], vec![0; 0x14C + 8 * 0x194]);
        if slot == Slot::Pixel {
            (0..8).for_each(|k| stage[0x14C + k * 0x194..][..4].fill(0xFF));
        }
        usual(slot, &mut record, &mut stage);
        (record, stage)
    }

    #[test]
    fn a_word_with_another_value_is_refused_by_its_name() {
        for slot in NAMES {
            let (record, stage) = usual_record(slot);
            assert_eq!(known(slot, &record, &stage), Ok(()), "{slot:?}");
            let of = match slot {
                Slot::Compute => COMPUTE,
                Slot::Pixel => PIXEL,
                Slot::Vertex | Slot::BeforeGeometry => VERTEX,
                Slot::Mesh => MESH,
                Slot::Geometry => GEOMETRY,
            };
            for (common, &Word(at, bits, values, what)) in COMMON.iter().map(|w| (true, w)).chain(HEAD.iter().chain(of).map(|w| (false, w))) {
                let (mut record, mut stage) = (record.clone(), stage.clone());
                let data = if common { &mut record } else { &mut stage };
                let old = u32_at(data, at).unwrap() & !bits;
                let other = (0..32).map(|b| 1 << b).chain([bits]).find(|v| v & !bits == 0 && !values.contains(v)).unwrap();
                data[at..at + 4].copy_from_slice(&(old | other).to_le_bytes());
                assert_eq!(known(slot, &record, &stage), Err(bad(what)), "{slot:?} {at:#x}");
            }
        }
    }

    #[test]
    fn the_lists_and_the_words_agree() {
        // A target that is written and has no export.
        let (record, mut stage) = usual_record(Slot::Pixel);
        stage[0x13C] = 0xF;
        assert!(known(Slot::Pixel, &record, &stage).is_err());
        stage[0x14C..0x150].fill(0);
        assert_eq!(known(Slot::Pixel, &record, &stage), Ok(()));
        // An attribute that is neither flat nor smooth.
        stage[0x124] = 1;
        stage[0x24..0x2C].copy_from_slice(&[6, 0, 3, 0, 0, 0, 0, 0]);
        assert!(known(Slot::Pixel, &record, &stage).is_err());
        stage[0x2B] = 2;
        assert_eq!(known(Slot::Pixel, &record, &stage), Ok(()));
        // Rows without the program that fetches them, and a size that is not the mask's.
        let (record, mut stage) = usual_record(Slot::Vertex);
        stage[0xC4] = 1;
        stage[0x24..0x29].copy_from_slice(&[6, 0, 0b111, 4, 2]);
        assert!(known(Slot::Vertex, &record, &stage).is_err());
        let mut record = vec![0; 0x54];
        usual(Slot::Vertex, &mut record, &mut stage);
        assert_eq!(known(Slot::Vertex, &record, &stage), Ok(()));
        stage[0x28] = 3;
        assert!(known(Slot::Vertex, &record, &stage).is_err());
        // The user words of a mesh program, said twice.
        let (record, mut stage) = usual_record(Slot::Mesh);
        stage[0x44E] = 9;
        assert!(known(Slot::Mesh, &record, &stage).is_err());
    }
}
