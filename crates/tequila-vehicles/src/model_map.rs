//! A vehicle family describes the car. The stream index separately describes
//! how to find its model, bounds, lights and fragments. Rebase the two PSIN
//! roots into the loose PRD0 master alongside the family's own records.
//!
//! Model schema definitions in model-schema.json and the mapping of the PSIN
//! types to PRD0 follow joe85/vehicle-workshop, rageconv package/registry.json
//! (double layout) and package/document.rs, (c) 2026 Joe Jungmann, 0BSD.
use super::{Block, MAX, address, point, pointer, short, wide, word};
use crate::{
    keys,
    package::{Prepared, file},
};
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const MODEL: u32 = 0x35113883;
// Block numbers in an S21PSIN1 model part refer to the 1.0.2.1 vehicle map.
// 0x100 and 0x101 are already assigned in the master. The two local schemas
// used by the drawable table are therefore 0x102 and 0x103 in this document.
const TYPES: [u32; 13] = [
    0x06b510a2, 1, 0xa73568b2, MODEL, 92, 0, 0, 17, 19, 79, 0xfa7cf588, 52, 0x103,
];
const REFS: [(usize, usize, usize, usize); 11] = [
    (2, 16, 9, 8),
    (3, 24, 2, 0),
    (3, 40, 7, 1),
    (3, 56, 4, 16),
    (4, 8, 1, 1),
    (4, 24, 1, 1),
    (4, 40, 1, 1),
    (3, 120, 11, 16),
    (3, 168, 12, 272),
    (0, 24, 10, 28),
    (0, 40, 8, 2),
];

pub(super) struct Map {
    blocks: BTreeMap<usize, Vec<u8>>,
    links: BTreeMap<(usize, usize), (usize, usize)>,
}
impl Map {
    pub(super) fn root_count(&self) -> usize {
        1 + usize::from(self.blocks.contains_key(&0))
    }
    pub(super) fn append(mut self, dst: &mut Vec<Block>, roots: &mut Vec<u64>) -> Result<()> {
        ensure!(
            dst.len() + self.blocks.len() <= u16::MAX as usize,
            "model block limit"
        );
        let ids: BTreeMap<_, _> = self
            .blocks
            .keys()
            .enumerate()
            .map(|(i, &k)| (k, dst.len() + i))
            .collect();
        for ((src, at), (target, offset)) in self.links {
            let b = self.blocks.get_mut(&src).context("model link source")?;
            b[at..at + 8].copy_from_slice(&pointer(ids[&target], offset).to_le_bytes());
        }
        roots.push(pointer(ids[&3], 0));
        if let Some(&lights) = ids.get(&0) {
            roots.push(pointer(lights, 0));
        }
        for (block, data) in self.blocks {
            dst.push(Block {
                ty: TYPES[block],
                data,
            });
        }
        Ok(())
    }
}

pub(super) fn parse(car: &Prepared) -> Result<Map> {
    let path = &car
        .package
        .parts
        .iter()
        .find(|p| p.kind == "models")
        .context("missing model index")?
        .path;
    let bytes = file(&car.directory.join(path), 4 * 1024 * 1024)?;
    ensure!(
        car.files.get(path) == Some(&blake3::hash(&bytes).to_hex().to_string()),
        "model index changed"
    );
    decode(&bytes, &car.vehicle.id).with_context(|| format!("reading {path}"))
}

struct Cursor<'a>(&'a [u8]);
impl<'a> Cursor<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let (b, rest) = self
            .0
            .split_at_checked(n)
            .context("truncated model index")?;
        self.0 = rest;
        Ok(b)
    }
    fn int(&mut self) -> Result<usize> {
        Ok(word(self.bytes(4)?, 0) as usize)
    }
}

fn decode(data: &[u8], id: &str) -> Result<Map> {
    let mut f = Cursor(data);
    ensure!(f.bytes(8)? == b"S21PSIN1", "expected a vehicle model map");
    let (count, fix) = (f.int()?, f.int()?);
    ensure!(
        matches!((count, fix), (8, 9) | (11, 11)) && f.int()? == 1 && f.int()? == 0,
        "unsupported model index shape"
    );
    let lights = count == 11;
    let mut blocks = BTreeMap::new();
    for _ in 0..count {
        let (k, size) = (f.int()?, f.int()?);
        ensure!(
            k < TYPES.len()
                && TYPES[k] != 0
                && (lights || !matches!(k, 0 | 8 | 10))
                && size != 0
                && size < MAX,
            "invalid model block"
        );
        ensure!(
            blocks.insert(k, f.bytes(size)?.to_vec()).is_none(),
            "duplicate model block"
        );
    }
    // Each pointer field below is read only after its containing row is checked.
    for (i, n) in [(2, 24), (3, 176), (4, 48), (7, 3), (9, 24), (0, 56)] {
        if i != 0 || lights {
            ensure!(blocks[&i].len() == n, "incorrect model row size");
        }
    }
    let model = keys::fragment(id);
    ensure!(
        wide(&blocks[&3], 8) == model && (!lights || wide(&blocks[&0], 8) == model),
        "foreign model index"
    );
    ensure!(
        blocks[&3][128..160].iter().all(|&v| v == 0),
        "unsupported extra model arrays"
    );
    for (index, suffix) in ["_hi", "_mid", ""].iter().enumerate() {
        ensure!(
            wide(&blocks[&9], 8 * index) == keys::fragment(&format!("{id}{suffix}")),
            "foreign model level {suffix}"
        );
    }
    let mut links = BTreeMap::new();
    for _ in 0..fix {
        let (src, at, dst, off) = (f.int()?, f.int()?, f.int()?, f.int()?);
        ensure!(
            links.insert((src, at), (dst, off)).is_none(),
            "duplicate model fixup"
        );
    }
    for &(src, at, target, stride) in &REFS[..fix] {
        let &(dst, off) = links
            .get(&(src, at))
            .context("missing required model fixup")?;
        let n = if stride == 0 {
            24
        } else {
            word(&blocks[&src], at - 8) as usize * stride
        };
        ensure!(
            target == dst && n > 0 && off + n <= blocks[&target].len(),
            "invalid model array {src}:{at}"
        );
    }
    let n = f.int()?;
    ensure!(
        n == 5 && f.int()? == 40 && f.int()? == 8,
        "invalid model roots"
    );
    let roots = f.int()?;
    ensure!(
        roots == if lights { 2 } else { 1 },
        "unexpected model root count"
    );
    ensure!(
        f.bytes(roots * 8)?.iter().all(|&x| x == 0),
        "invalid model placeholder"
    );
    let mut found = BTreeSet::new();
    for _ in 0..roots {
        ensure!(f.int()? == 1 && f.int()? == 0, "invalid model root link");
        let k = f.int()?;
        ensure!(
            (k == 3 || (lights && k == 0)) && f.int()? == 0 && found.insert(k),
            "foreign model root"
        );
    }
    ensure!(f.0.is_empty(), "trailing model data");
    Ok(Map { blocks, links })
}

type Schema = (u32, u32, u64, u32, u16, Vec<[u32; 4]>);
pub(super) fn extend_schema(doc: &mut Vec<u8>) -> Result<()> {
    let schemas: Vec<Schema> = serde_json::from_str(include_str!("model-schema.json"))?;
    let old = address(doc, 40);
    let n = short(doc, 72);
    let count = n + schemas.len();
    let table = doc.len().next_multiple_of(16);
    doc.resize(table + 32 * count, 0);
    doc.copy_within(old..old + 32 * n, table);
    for (i, (kind, sig, flags, size, meta, fields)) in schemas.into_iter().enumerate() {
        let pos = table + 32 * (n + i);
        let start = doc.len();
        doc[pos..pos + 4].copy_from_slice(&kind.to_le_bytes());
        doc[pos + 4..pos + 8].copy_from_slice(&sig.to_le_bytes());
        doc[pos + 8..pos + 16].copy_from_slice(&flags.to_le_bytes());
        point(doc, pos + 16, start);
        doc[pos + 24..pos + 28].copy_from_slice(&size.to_le_bytes());
        doc[pos + 28..pos + 30].copy_from_slice(&meta.to_le_bytes());
        doc[pos + 30..pos + 32].copy_from_slice(&(fields.len() as u16).to_le_bytes());
        for v in fields.into_iter().flatten() {
            doc.extend(v.to_le_bytes());
        }
    }
    point(doc, 40, table);
    doc[72..74].copy_from_slice(&(count as u16).to_le_bytes());
    Ok(())
}
