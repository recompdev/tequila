//! Convert data-only packages to loose RSC8 resources. A converted package
//! can carry complete sheets or deltas against explicitly supplied loose data.
use crate::package::{Graft, Prepared, file, plain};
use anyhow::{Context, Result, ensure};
use std::fs;
use std::io::Write;
use std::path::Path;

pub(crate) fn rsc(version: u8, cpu: usize, size: usize) -> Result<[u8; 16]> {
    ensure!(
        cpu > 0
            && cpu <= size
            && size <= u32::MAX as usize
            && cpu.is_multiple_of(16)
            && size.is_multiple_of(16),
        "resource CPU/GPU boundary"
    );
    let mut head = *b"RSC8\0\x1f\0\0\0\0\0\0\0\0\0\0";
    head[4] = version;
    head[8..12].copy_from_slice(&((cpu as u32) | u32::from(version >> 4)).to_le_bytes());
    head[12..16].copy_from_slice(&(((size - cpu) as u32) | u32::from(version & 15)).to_le_bytes());
    Ok(head)
}

pub(crate) fn checksum(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf29ce484222325, |h, x| {
        (h ^ u64::from(*x)).wrapping_mul(0x100000001b3)
    })
}

fn delta(diff: &[u8], mut data: Vec<u8>) -> Result<Vec<u8>> {
    ensure!(
        diff.len() >= 32 && diff.starts_with(b"S21DIFF1"),
        "unknown data sheet"
    );
    let word =
        |i: usize| -> usize { u32::from_le_bytes(diff[i..i + 4].try_into().unwrap()) as usize };
    ensure!(
        diff[8..16] == (data.len() as u64).to_le_bytes()
            && diff[16..24] == checksum(&data).to_le_bytes(),
        "incorrect base data sheet"
    );
    let mut at = 32;
    for _ in 0..word(24) {
        ensure!(at + 8 <= diff.len(), "truncated sheet change");
        let offset = word(at);
        let n = word(at + 4);
        at += 8;
        ensure!(
            at + n <= diff.len() && offset + n <= data.len(),
            "change outside sheet"
        );
        data[offset..offset + n].copy_from_slice(&diff[at..at + n]);
        at += n;
    }
    ensure!(at == diff.len(), "trailing sheet data");
    Ok(data)
}

pub(crate) fn sheet(g: &Graft) -> Option<&'static str> {
    ["vehicleinfostr", "handlinginfo"]
        .into_iter()
        .find(|s| g.ty == Some(11) && g.path.split('.').next().unwrap_or_default().ends_with(s))
}

fn base_name(g: &Graft) -> Result<String> {
    let key = g.like.as_ref().context("missing sheet template")?;
    ensure!(
        key.len() == 16 && key.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid template"
    );
    Ok(format!("{}.zmt", key.to_ascii_lowercase()))
}

impl Prepared {
    pub fn requirements(&self, stock: &Path) -> Result<Vec<String>> {
        let mut missing = Vec::new();
        for name in ["vehicleinfostr", "handlinginfo"] {
            let mut matches = self
                .package
                .grafts
                .iter()
                .filter(|g| sheet(g) == Some(name));
            if let Some(g) = matches.next() {
                ensure!(matches.next().is_none(), "duplicate {name}");
                if g.path.ends_with(".s21diff") {
                    let key = base_name(g)?;
                    if !stock.join(&key).try_exists()? {
                        missing.push(key);
                    }
                }
            } else if name == "vehicleinfostr" {
                missing.push(format!("{}_vehicleinfostr.zmt", self.vehicle.id));
            }
        }
        for suffix in ["", "_mid", "_hi"] {
            let name = format!("{}{suffix}.zft", self.vehicle.id);
            if !self
                .package
                .grafts
                .iter()
                .any(|g| g.ty == Some(3) && g.path == name)
            {
                missing.push(name);
            }
        }
        Ok(missing)
    }

    pub(crate) fn write_streams(&self, stock: &Path, out: &Path) -> Result<()> {
        let id = &self.vehicle.id;
        plain(&self.directory, true)?;
        for g in &self.package.grafts {
            let (version, name) = match (g.ty, sheet(g)) {
                (Some(3), _) => (98, g.path.clone()),
                (Some(2), _) => (0xb1, format!("0x{}.zdr", g.name)),
                (Some(11), Some(name)) => (3, format!("{id}_{name}.zmt")),
                _ => continue,
            };
            let input = file(&self.directory.join(&g.path), 512 * 1024 * 1024)?;
            ensure!(
                blake3::hash(&input).to_hex().as_str() == self.files[&g.path],
                "package changed during read"
            );
            let data = if g.path.ends_with(".s21diff") {
                let source = file(&stock.join(base_name(g)?), 16 * 1024 * 1024)?;
                delta(&input, source)?
            } else {
                input
            };
            let cpu = g.virt.context("missing CPU data length")? as usize;
            let data = if g.wrapped {
                let check = rsc(
                    version,
                    cpu,
                    data.len().checked_sub(16).context("short resource")?,
                )?;
                ensure!(data.starts_with(&check), "RSC8 header changed");
                &data[16..]
            } else {
                &data[..]
            };
            let header = rsc(version, cpu, data.len())?;
            let target = out.join(&name);
            if g.ty == Some(2) && target.try_exists()? {
                let prev = file(&target, 512 * 1024 * 1024 + 16)?;
                ensure!(
                    prev.starts_with(&header) && &prev[16..] == data,
                    "wheel resource conflict"
                );
                continue;
            }
            let mut f = fs::File::create_new(target)?;
            f.write_all(&header)?;
            f.write_all(data)?;
            f.sync_all()?;
        }
        Ok(())
    }
}

#[test]
fn reconstitute_sheet() -> Result<()> {
    let base = vec![0u8; 16];
    let mut diff = b"S21DIFF1".to_vec();
    diff.extend(16u64.to_le_bytes());
    diff.extend(checksum(&base).to_le_bytes());
    for n in [1u32, 0, 7, 1] {
        diff.extend(n.to_le_bytes());
    }
    diff.push(22);
    let changed = delta(&diff, base.clone())?;
    assert_eq!(changed[7], 22);
    assert!(delta(&diff, changed).is_err());
    for n in 0..diff.len() {
        assert!(delta(&diff[..n], base.clone()).is_err());
    }
    assert!(rsc(98, 32, 16).is_err());
    assert_eq!(rsc(98, 32, 48)?[8..16], [38, 0, 0, 0, 18, 0, 0, 0]);
    Ok(())
}
