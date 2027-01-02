//! Rebuild the loose lights_and_vehicleinfo document. All offsets in the
//! stock layout are tied to the exact 1.0.2.1 document checked below.
//! Assets and archives are never part of the executable.
use crate::Fleet;
use crate::register::{self, SPEC, VEHICLE};
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, BTreeSet};

#[path = "model_map.rs"]
mod model_map;

const STOCK: &str = "18fc124f0ab476cd864b6f7beebaeffe2cb88f7666f660e229ef0381d04d7a03";
const BASE: u64 = 0x50000000;
const ROOT: u32 = 0xd25ffb01;
const MAX: usize = 1 << 20;
const ORIGINAL_RECORDS: usize = 85894;
const LIST: usize = 5;

pub struct Master {
    pub data: Vec<u8>,
    pub records: usize,
    pub models: usize,
    pub specifications: usize,
    pub indexed_models: usize,
}

struct Block {
    ty: u32,
    data: Vec<u8>,
}

fn number<const N: usize>(data: &[u8], at: usize) -> [u8; N] {
    data[at..at + N].try_into().unwrap()
}
fn short(data: &[u8], at: usize) -> usize {
    u16::from_le_bytes(number(data, at)) as usize
}
fn word(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(number(data, at))
}
fn wide(data: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(number(data, at))
}
fn address(data: &[u8], at: usize) -> usize {
    (wide(data, at) - BASE) as usize
}
fn point(data: &mut [u8], at: usize, pos: usize) {
    data[at..at + 8].copy_from_slice(&(pos as u64 + BASE).to_le_bytes());
}
fn pointer(block: usize, offset: usize) -> u64 {
    (block as u64 + 1) | ((offset as u64) << 20)
}

fn block(doc: &[u8], index: usize) -> (u32, usize, usize) {
    let row = address(doc, 0x38) + index * 16;
    (
        word(doc, row),
        address(doc, row + 8),
        word(doc, row + 4) as usize,
    )
}

/// Read the model names and specification keys from the supplied base.
/// The exact document fingerprint is checked before following its offsets.
/// No stock vehicle names or records are shipped with the loader.
pub(crate) fn catalog(doc: &[u8]) -> Result<crate::catalog::Catalog> {
    ensure!(
        blake3::hash(doc).to_hex().as_str() == STOCK,
        "expected the 1.0.2.1 loose vehicle register"
    );
    let mut catalog = crate::catalog::Catalog::default();
    let mut names = Vec::new();
    let mut specs = BTreeMap::new();
    let list = block(doc, LIST).1;
    for i in 0..ORIGINAL_RECORDS {
        let key = wide(doc, list + 8 * i);
        let (ty, start, _) = block(doc, (key as usize & (MAX - 1)) - 1);
        let at = start + (key >> 20) as usize;
        match ty {
            VEHICLE => {
                let p = wide(doc, at + 8);
                let (_, pos, len) = block(doc, (p as usize & (MAX - 1)) - 1);
                let s = &doc[pos + (p >> 20) as usize..pos + len];
                let n = s
                    .iter()
                    .position(|&b| b == 0)
                    .context("missing vehicle name terminator")?;
                let name = std::str::from_utf8(&s[..n])?.to_ascii_lowercase();
                names.push(name);
                catalog
                    .claimed
                    .extend([word(doc, at + 176), word(doc, at + 180)]);
            }
            SPEC => {
                let spec = word(doc, at + 8);
                let item = word(doc, at + 20);
                let asset = wide(doc, at + 24);
                catalog.claimed.extend([spec, item]);
                catalog.fragments.insert(asset);
                specs.insert(spec, (item, asset));
            }
            _ => {}
        }
    }
    for name in names {
        let spec = crate::keys::joaat(&format!("{name}_base_spec"));
        let &(item, asset) = specs
            .get(&spec)
            .context("stock vehicle missing its base specification")?;
        catalog.add(name, item, asset)?;
    }
    ensure!(catalog.stock.len() == 327, "incomplete stock vehicle list");
    Ok(catalog)
}

impl Fleet {
    /// Only the reviewed unwrapped CPU data is accepted. No offsets from
    /// an unrecognised stock revision are dereferenced.
    pub fn merge(&self, doc: &[u8]) -> Result<Master> {
        ensure!(
            blake3::hash(doc).to_hex().as_str() == STOCK,
            "expected the 1.0.2.1 loose vehicle register"
        );
        ensure!(self.cars.len() <= 1024, "vehicle register limit exceeded");
        let original = short(doc, 0x4c);
        let mut blocks = Vec::new();
        let mut root = None;
        for index in 0..original {
            let (ty, start, len) = block(doc, index);
            if ty == ROOT {
                root = Some(index);
            }
            blocks.push(Block {
                ty,
                data: doc[start..start + len].to_vec(),
            });
        }
        let root = root.context("missing document root")?;
        ensure!(
            blocks[LIST].ty == 7
                && wide(&blocks[root].data, 48) == pointer(LIST, 0)
                && blocks[LIST].data.len() == ORIGINAL_RECORDS * 8,
            "unexpected reference table"
        );
        let schema = address(doc, 0x28);
        let sizes: BTreeMap<_, _> = (0..short(doc, 0x48))
            .map(|i| {
                let pos = schema + i * 32;
                (word(doc, pos), word(doc, pos + 24) as usize)
            })
            .collect();
        let mut records = Vec::new();
        let maps = self
            .cars
            .values()
            .map(model_map::parse)
            .collect::<Result<Vec<_>>>()?;
        let additional = self.cars.values().map(|v| v.records).sum::<usize>()
            + maps.iter().map(model_map::Map::root_count).sum::<usize>();
        ensure!(
            (ORIGINAL_RECORDS + additional) * 8 < MAX,
            "document record table full"
        );
        blocks[LIST]
            .data
            .resize((ORIGINAL_RECORDS + additional) * 8, 0);
        for c in self.cars.values() {
            let reg = register::parse(&c.register, &c.vehicle.id, c.vehicle.identity.fragment)?;
            let mut placements = Vec::new();
            for (ty, range) in &reg.blocks {
                ensure!(
                    *ty != ROOT && range.len() <= MAX,
                    "invalid block in {}",
                    c.vehicle.id
                );
                let typed = sizes.get(ty);
                if let Some(&size) = typed {
                    ensure!(
                        size != 0 && range.len() % size == 0,
                        "incomplete type {ty:08x}"
                    );
                } else {
                    ensure!(*ty < 256, "unknown registration type {ty:08x}");
                }
                let align = if typed.is_some() { 1 } else { 16 };
                let b = blocks
                    .iter()
                    .rposition(|b| {
                        b.ty == *ty && b.data.len().next_multiple_of(align) + range.len() <= MAX
                    })
                    .unwrap_or_else(|| {
                        blocks.push(Block {
                            ty: *ty,
                            data: Vec::new(),
                        });
                        blocks.len() - 1
                    });
                ensure!(
                    blocks.len() <= u16::MAX as usize,
                    "document block table full"
                );
                let data = &mut blocks[b].data;
                let start = data.len().next_multiple_of(align);
                data.resize(start, 0);
                placements.push((b, start));
                data.extend_from_slice(&c.register[range.clone()]);
            }
            for (b, off) in reg.fixups {
                let (index, start) = placements[b];
                let pos = start + off;
                let input = wide(&c.register, reg.blocks[b].1.start + off);
                let (target, base) = placements[(input as usize & (MAX - 1)) - 1];
                let offset = base + (input >> 20) as usize;
                ensure!(offset < MAX, "relocated reference too large");
                blocks[index].data[pos..pos + 8]
                    .copy_from_slice(&pointer(target, offset).to_le_bytes());
            }
            for (b, off) in reg.records {
                let ty = reg.blocks[b].0;
                let size = *sizes.get(&ty).context("record without schema")?;
                ensure!(
                    off % size == 0 && off + size <= reg.blocks[b].1.len(),
                    "partial record"
                );
                let (index, start) = placements[b];
                records.push(pointer(index, start + off));
            }
        }
        for map in maps {
            map.append(&mut blocks, &mut records)?;
        }
        ensure!(records.len() == additional, "registration count drift");
        for (i, r) in records.iter().enumerate() {
            let at = (ORIGINAL_RECORDS + i) * 8;
            blocks[LIST].data[at..at + 8].copy_from_slice(&r.to_le_bytes());
        }
        let count = ORIGINAL_RECORDS + additional;
        for at in [40, 44] {
            blocks[root].data[at..at + 4].copy_from_slice(&(count as u32).to_le_bytes());
        }
        let mut data = layout(doc, &blocks, original)?;
        if !self.cars.is_empty() {
            model_map::extend_schema(&mut data)?;
        }
        data.resize(data.len().next_multiple_of(65536), 0);
        self.readback(doc, data, count)
    }

    fn readback(&self, doc: &[u8], data: Vec<u8>, count: usize) -> Result<Master> {
        // Check every original block, including the complete prefix of
        // the record list. Only the two root counts are expected to change.
        for i in 0..short(doc, 0x4c) {
            let (t, a, n) = block(doc, i);
            let (ty, b, len) = block(&data, i);
            ensure!(
                ty == t && len >= n && b + len <= data.len(),
                "missing stock block {i}"
            );
            let mut expected = doc[a..a + n].to_vec();
            if t == ROOT {
                for at in [40, 44] {
                    expected[at..at + 4].copy_from_slice(&(count as u32).to_le_bytes());
                }
            }
            ensure!(
                data[b..b + n] == expected,
                "changed original data in block {i}"
            );
        }
        let mut models = 0;
        let mut specifications = 0;
        let mut specs = BTreeSet::new();
        let mut items = BTreeSet::new();
        let mut assets = BTreeSet::new();
        let mut indexed = BTreeSet::new();
        let list = block(&data, LIST).1;
        for i in 0..count {
            let key = wide(&data, list + 8 * i);
            let index = key as usize & (MAX - 1);
            ensure!(index > 0 && index <= short(&data, 0x4c), "bad record block");
            let (ty, start, len) = block(&data, index - 1);
            let offset = (key >> 20) as usize;
            ensure!(offset < len, "bad record location");
            let at = start + offset;
            if ty == VEHICLE {
                models += 1;
            }
            if ty == model_map::MODEL {
                ensure!(
                    offset + 176 <= len && indexed.insert(wide(&data, at + 8)),
                    "invalid or duplicate model binding"
                );
            }
            if ty == SPEC {
                ensure!(offset + 32 <= len, "bad specification");
                specifications += 1;
                let spec = word(&data, at + 8);
                let item = word(&data, at + 20);
                let fragment = wide(&data, at + 24);
                if i >= ORIGINAL_RECORDS {
                    ensure!(
                        !specs.contains(&spec)
                            && !items.contains(&item)
                            && !assets.contains(&fragment),
                        "record collides with an existing specification {spec:08x}, item {item:08x} or fragment {fragment:016x}"
                    );
                }
                specs.insert(spec);
                items.insert(item);
                assets.insert(fragment);
            }
        }
        ensure!(
            models == 327 + self.cars.len() && specifications == 367 + self.cars.len(),
            "wrong vehicle or spec count"
        );
        ensure!(
            indexed.len() == self.cars.len()
                && self
                    .cars
                    .values()
                    .all(|car| indexed.contains(&car.vehicle.identity.fragment)),
            "missing streamed model binding"
        );
        Ok(Master {
            data,
            indexed_models: indexed.len(),
            records: count,
            models,
            specifications,
        })
    }
}

fn layout(doc: &[u8], blocks: &[Block], original: usize) -> Result<Vec<u8>> {
    // Retain all bytes between blocks, including the header immediately
    // preceding the end tables. Shift subsequent offsets in 16-byte units.
    let mut spans: Vec<_> = (0..original)
        .map(|i| {
            let (_, start, len) = block(doc, i);
            (start, len, i)
        })
        .collect();
    spans.push((address(doc, 0x38), 16 * original, usize::MAX));
    spans.sort_unstable();
    let mut data = Vec::with_capacity(doc.len());
    let mut positions = vec![0; blocks.len()];
    let mut last = 0;
    let mut table = 0;
    let mut header = None;
    let meta = address(doc, 8);
    for (start, len, i) in spans {
        ensure!(last <= start, "overlapping base blocks");
        if (last..start).contains(&meta) {
            header = Some(data.len() + meta - last);
        }
        data.extend_from_slice(&doc[last..start]);
        let pos = data.len();
        if i == usize::MAX {
            table = pos;
            data.resize(pos + blocks.len() * 16, 0);
        } else {
            positions[i] = pos;
            data.extend_from_slice(&blocks[i].data);
            let growth = (blocks[i].data.len() - len).next_multiple_of(16);
            data.resize(pos + len + growth, 0);
        }
        last = start + len;
    }
    let cut = address(doc, 0x40);
    data.extend_from_slice(&doc[last..cut]);
    for i in original..blocks.len() {
        data.resize(data.len().next_multiple_of(16), 0);
        positions[i] = data.len();
        data.extend_from_slice(&blocks[i].data);
    }
    let delta = (data.len() - cut).next_multiple_of(16);
    data.resize(cut + delta, 0);
    data.extend_from_slice(&doc[cut..]);
    point(&mut data, 8, header.context("unrecognized base metadata")?);
    point(&mut data, 0x38, table);
    point(&mut data, 0x40, cut + delta);
    data[0x4c..0x4e].copy_from_slice(&(blocks.len() as u16).to_le_bytes());
    for (i, b) in blocks.iter().enumerate() {
        let at = table + 16 * i;
        data[at..at + 4].copy_from_slice(&b.ty.to_le_bytes());
        data[at + 4..at + 8].copy_from_slice(&(b.data.len() as u32).to_le_bytes());
        point(&mut data, at + 8, positions[i]);
    }
    for (start, size, offset, cnt) in [(0x28, 32, 16, 0x48), (0x30, 24, 8, 0x4a)] {
        let old = address(doc, start);
        point(&mut data, start, old + delta);
        for i in 0..short(doc, cnt) {
            let at = old + i * size + offset;
            let value = wide(doc, at);
            if (BASE..BASE + doc.len() as u64).contains(&value) {
                ensure!(value >= BASE + cut as u64, "reference before metadata");
                point(&mut data, at + delta, address(doc, at) + delta);
            }
        }
    }
    Ok(data)
}
