//! Merge add-on driving profiles into a loose copy of vehiclehandling.
//! Only the 120-block 1.0.2.1 document and single-profile append fragments
//! are supported. All fragment links are relative to their own new data.
use crate::{Fleet, package::file};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub(crate) const PATH: &str = "mods/platform/data/vehiclehandling.zmt";
const STOCK: &str = "b276229b2812641fa1fca317c254603e85b50572ab1a91c0924c4efc121f0946";
const N: usize = 120;
const HEADER: usize = 1936;
const ROOT: usize = 61;
const INDEX: usize = 6;
const PROFILE: usize = 78;
const STOCK_ENTRIES: usize = 1097;

fn word(b: &[u8], i: usize) -> usize {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize
}
fn take<'a>(b: &mut &'a [u8], len: usize) -> Result<&'a [u8]> {
    let (head, rest) = b.split_at_checked(len).context("short handling fragment")?;
    *b = rest;
    Ok(head)
}
fn pointer(i: usize, off: usize) -> Result<[u8; 8]> {
    ensure!(i < N && off < 1 << 20, "handling pointer out of range");
    Ok((((off as u64) << 20) | (i as u64 + 1)).to_le_bytes())
}

fn append(mut data: &[u8], key: u32, blocks: &mut [Vec<u8>], index: &mut Vec<u8>) -> Result<()> {
    let header = take(&mut data, 24)?;
    let (count, fixups) = (word(header, 8), word(header, 12));
    ensure!(
        header.starts_with(b"S21PSIN1")
            && (1..=N).contains(&count)
            && (1..=65535).contains(&fixups)
            && word(header, 16) == 0
            && word(header, 20) == 1,
        "invalid handling header"
    );
    let mut parts = BTreeMap::new();
    for _ in 0..count {
        let row = take(&mut data, 8)?;
        let (i, n) = (word(row, 0), word(row, 4));
        ensure!(
            i < N && i != ROOT && n > 0 && n + blocks[i].len() < 1 << 20 && !parts.contains_key(&i),
            "invalid handling block"
        );
        parts.insert(i, take(&mut data, n)?.to_vec());
    }
    let car = parts.get(&PROFILE).context("missing handling profile")?;
    ensure!(
        car.len() == 72 && word(car, 8) == key as usize,
        "handling ID differs from vehicle"
    );
    let mut supplied = BTreeSet::new();
    for _ in 0..fixups {
        let link = take(&mut data, 16)?;
        let (src, pos, target, offset) =
            (word(link, 0), word(link, 4), word(link, 8), word(link, 12));
        ensure!(
            parts.get(&target).is_some_and(|b| offset < b.len()) && supplied.insert((src, pos)),
            "invalid handling link"
        );
        if src == PROFILE {
            ensure!(
                pos == 24 && target == INDEX && offset == 0,
                "invalid handling component array"
            );
        }
        let dst = parts
            .get_mut(&src)
            .context("missing handling link source")?;
        ensure!(
            pos + 8 <= dst.len() && pos % 4 == 0,
            "handling source bounds"
        );
        dst[pos..pos + 8].copy_from_slice(&pointer(target, blocks[target].len() + offset)?);
    }
    ensure!(
        supplied.contains(&(PROFILE, 24)) && word(&parts[&PROFILE], 16) * 8 <= parts[&INDEX].len(),
        "handling component count"
    );
    let tail = take(&mut data, 44)?;
    ensure!(
        data.is_empty()
            && word(tail, 0) == ROOT
            && word(tail, 4) == 0
            && word(tail, 8) == 8
            && word(tail, 12) == 1
            && matches!(word(tail, 16), 8 | 16)
            && word(tail, 28) == 1
            && word(tail, 32) == 0
            && word(tail, 36) == PROFILE
            && word(tail, 40) == 0,
        "expected one appended handling row"
    );
    index.extend(pointer(PROFILE, blocks[PROFILE].len())?);
    for (i, bytes) in parts {
        blocks[i].extend(bytes);
    }
    Ok(())
}

fn serialize(base: &[u8], blocks: &[Vec<u8>], suffix: usize) -> Result<Vec<u8>> {
    let mut data = base[..HEADER].to_vec();
    for (i, block) in blocks.iter().enumerate() {
        let at = 12 + 16 * i;
        data[at..at + 4].copy_from_slice(&(block.len() as u32).to_le_bytes());
        data.extend(block);
        data.resize(data.len().next_multiple_of(16), 0);
    }
    let length = (data.len() as u32).to_be_bytes();
    data[4..8].copy_from_slice(&length);
    data.extend_from_slice(&base[suffix..]);
    // The PSIN CHKS footer covers the complete document, with both its
    // own length and its signed-byte one-at-a-time checksum initially zero.
    let end = data.len();
    ensure!(
        &data[end - 20..end - 16] == b"CHKS",
        "unexpected handling footer"
    );
    data[end - 12..end - 4].fill(0);
    let mut sum = 0x3fac_7125u32;
    for &v in &data {
        sum = sum.wrapping_add(v as i8 as u32).wrapping_mul(1025);
        sum ^= sum >> 6;
    }
    sum = sum.wrapping_mul(9);
    sum ^= sum >> 11;
    sum = sum.wrapping_mul(32769);
    data[end - 12..end - 8].copy_from_slice(&(end as u32).to_be_bytes());
    data[end - 8..end - 4].copy_from_slice(&sum.to_be_bytes());
    Ok(data)
}

pub(crate) fn compile(fleet: &Fleet, stock: &Path) -> Result<Option<Vec<u8>>> {
    let entries: Vec<_> = fleet
        .cars
        .values()
        .filter_map(|car| {
            car.package
                .parts
                .iter()
                .find(|p| p.kind == "handling")
                .map(|p| (car, &p.path))
        })
        .collect();
    if entries.is_empty() {
        return Ok(None);
    }
    let base = file(&stock.join("handling"), 8 * 1024 * 1024)?;
    ensure!(
        blake3::hash(&base).to_hex().as_str() == STOCK,
        "expected loose 1.0.2.1 handling table"
    );
    let mut offset = HEADER;
    let mut blocks = Vec::new();
    for i in 0..N {
        let end = offset + word(&base, 12 + 16 * i);
        blocks.push(base[offset..end].to_vec());
        offset = end.next_multiple_of(16);
    }
    let mut index = blocks[INDEX][..STOCK_ENTRIES * 8].to_vec();
    let ids: BTreeSet<_> = blocks[PROFILE]
        .chunks_exact(72)
        .map(|row| word(row, 8))
        .collect();
    for (car, rel) in entries {
        let fragment = file(&car.directory.join(rel), 4 * 1024 * 1024)?;
        ensure!(
            car.files.get(rel) == Some(&blake3::hash(&fragment).to_hex().to_string()),
            "handling part changed"
        );
        ensure!(
            !ids.contains(&(car.vehicle.identity.spawn as usize)),
            "stock handling collision"
        );
        append(
            &fragment,
            car.vehicle.identity.spawn,
            &mut blocks,
            &mut index,
        )
        .with_context(|| format!("appending {rel}"))?;
    }
    let count = (index.len() / 8) as u16;
    let at = blocks[INDEX].len().next_multiple_of(16);
    blocks[INDEX].resize(at, 0);
    blocks[INDEX].extend(index);
    blocks[ROOT][..8].copy_from_slice(&pointer(INDEX, at)?);
    for pos in [8, 10] {
        blocks[ROOT][pos..pos + 2].copy_from_slice(&count.to_le_bytes());
    }
    Ok(Some(serialize(&base, &blocks, offset)?))
}
