use anyhow::{Context, Result, ensure};
use std::collections::BTreeSet;
use std::ops::Range;

pub(crate) const VEHICLE: u32 = 0xe59a_a857;
pub(crate) const SPEC: u32 = 0x7881_4510;

fn word(data: &[u8], at: usize) -> Result<u32> {
    let bytes = data.get(at..at + 4).context("truncated registration")?;
    Ok(u32::from_le_bytes(bytes.try_into()?))
}

#[derive(Debug)]
pub(crate) struct Registration {
    pub handling: u32,
    pub item: u32,
    pub spec: u32,
    pub label: u32,
    pub make: u32,
    pub record_count: usize,
    pub blocks: Vec<(u32, Range<usize>)>,
    pub records: Vec<(usize, usize)>,
    pub fixups: Vec<(usize, usize)>,
    spec_start: usize,
    model_start: usize,
}

// Decode S21REG01 block indices, including the explicit record and relocation
// tables. A fragment key also occurs on wheel and light records.
pub(crate) fn parse(bytes: &[u8], id: &str, fragment: u64) -> Result<Registration> {
    ensure!(bytes.starts_with(b"S21REG01"), "expected S21REG01");
    let count = word(bytes, 8)? as usize;
    let records = word(bytes, 12)? as usize;
    let fixups = word(bytes, 16)? as usize;
    ensure!(
        (1..=65535).contains(&count) && records > 0,
        "invalid registration counts"
    );
    let mut cursor = 24;
    let mut blocks = Vec::with_capacity(count);
    let mut has_name = false;
    for _ in 0..count {
        let ty = word(bytes, cursor)?;
        let length = word(bytes, cursor + 4)? as usize;
        cursor += 8;
        let block = bytes
            .get(cursor..cursor + length)
            .context("truncated block")?;
        if ty == 16 && block.split(|b| *b == 0).any(|s| s == id.as_bytes()) {
            has_name = true;
        }
        blocks.push((ty, cursor..cursor + length));
        cursor += length.next_multiple_of(16);
    }
    ensure!(has_name, "missing spawn name {id} in registration");
    ensure!(
        cursor + 8 * (records + fixups) == bytes.len(),
        "invalid registration table size"
    );
    let mut model = None;
    let mut spec = None;
    let mut locations = BTreeSet::new();
    let mut entries = Vec::new();
    let mut refs = Vec::new();
    for index in 0..records + fixups {
        let at = cursor + index * 8;
        let block = word(bytes, at)? as usize;
        let offset = word(bytes, at + 4)? as usize;
        let (ty, range): &(u32, Range<usize>) = blocks
            .get(block)
            .context("invalid registration block index")?;
        let start = range.start + offset;
        ensure!(start < range.end, "invalid registration offset");
        if index >= records {
            ensure!(start + 8 <= range.end, "invalid relocation boundary");
            let reference = u64::from_le_bytes(bytes[start..start + 8].try_into()?);
            let target = (reference & 0xfffff) as usize;
            ensure!(target != 0 && target <= count, "invalid relocation target");
            ensure!(
                reference >> 20 < blocks[target - 1].1.len().max(1) as u64,
                "bad relocation offset"
            );
            ensure!(locations.insert(start), "duplicate relocation");
            refs.push((block, offset));
            continue;
        }
        match *ty {
            VEHICLE => {
                ensure!(
                    start + 184 <= range.end && model.replace(start).is_none(),
                    "expected one vehicle type"
                );
            }
            SPEC => {
                ensure!(start + 32 <= range.end, "short spec");
                if bytes[start + 24..start + 32] == fragment.to_le_bytes() {
                    ensure!(
                        spec.replace(start).is_none(),
                        "ambiguous base specification"
                    );
                } else {
                    anyhow::bail!("unexpected specification for another vehicle in {id}");
                }
            }
            _ => {}
        }
        entries.push((block, offset));
    }
    let spec_start = spec.context("no vehicle specification for this fragment")?;
    let model_start = model.context("no vehicle type")?;
    let spec = word(bytes, spec_start + 8)?;
    let item = word(bytes, spec_start + 20)?;
    ensure!(
        item != 0 && spec != 0,
        "empty inventory item or specification"
    );
    Ok(Registration {
        handling: word(bytes, model_start + 172)?,
        spec,
        item,
        record_count: entries.len(),
        blocks,
        records: entries,
        fixups: refs,
        spec_start,
        model_start,
        label: word(bytes, model_start + 176)?,
        make: word(bytes, model_start + 180)?,
    })
}

impl Registration {
    // The vehicle's metadata dependency array is in a separate u32 block.
    // Legacy packages name archive entries as id/sheet. The loose streamer
    // looks up a single filename stem instead. Do not edit other arrays or
    // guess at unrelated hashes in the resource payload.
    pub fn bind_sheets(&self, bytes: &mut [u8], id: &str, donor: &str, ai: bool) -> Result<()> {
        use crate::keys::joaat;
        let n = word(bytes, self.model_start + 64)? as usize;
        ensure!(n > 0 && n <= 256, "invalid {id} sheet dependency count");
        let slot = self.model_start + 72;
        ensure!(
            self.fixups
                .iter()
                .any(|&(block, offset)| self.blocks[block].1.start + offset == slot),
            "missing {id} sheet dependency pointer"
        );
        let ptr = u64::from_le_bytes(bytes[slot..slot + 8].try_into()?);
        let target = (ptr as usize & 0xfffff)
            .checked_sub(1)
            .context("null sheet dependency pointer")?;
        let (ty, block) = self
            .blocks
            .get(target)
            .context("bad sheet dependency block")?;
        let start = block.start + (ptr >> 20) as usize;
        ensure!(
            *ty == 74 && (ptr >> 20) % 4 == 0 && start + 4 * n <= block.end,
            "bad {id} sheet dependency range"
        );
        let mut found = 0;
        for entry in bytes[start..start + 4 * n].chunks_exact_mut(4) {
            let value = u32::from_le_bytes(entry[..].try_into()?);
            for (kind, loose) in [
                ("vehicleinfostr", true),
                ("handlinginfo", ai),
                ("hullinfo", false),
            ] {
                let old = joaat(&format!("{id}/{kind}"));
                let new = joaat(&format!("{id}_{kind}"));
                if value == old || value == new {
                    let mapped = if loose {
                        new
                    } else {
                        joaat(&format!("{donor}/{kind}"))
                    };
                    entry.copy_from_slice(&mapped.to_le_bytes());
                    found += usize::from(kind == "vehicleinfostr");
                    break;
                }
            }
        }
        ensure!(
            found == 1,
            "{id} requires one vehicle information dependency"
        );
        Ok(())
    }

    // Only edit the in-memory copy of the added record. Never write to the
    // template, on-disk package or any instance in a player's inventory.
    pub fn assign(&self, bytes: &mut [u8], item: u32, model: u32, make: u32) -> Result<()> {
        let explicit = word(bytes, self.spec_start + 12)?;
        if explicit != 0 && model != self.label {
            // A donor trim can have a separate explicit name.
            // Assign the new label on the matching fragment alone.
            bytes[self.spec_start + 12..self.spec_start + 16].copy_from_slice(&model.to_le_bytes());
        }
        for (at, value) in [
            (self.spec_start + 20, item),
            (self.model_start + 176, model),
            (self.model_start + 180, make),
        ] {
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        Ok(())
    }
}

#[test]
fn sheet_names_are_bound_only_in_the_relocated_array() -> Result<()> {
    use crate::keys::joaat;
    let mut r = Registration {
        handling: 0,
        item: 0,
        spec: 0,
        label: 0,
        make: 0,
        record_count: 1,
        blocks: vec![(VEHICLE, 0..192), (74, 192..212)],
        records: vec![(0, 0)],
        fixups: vec![(0, 72)],
        spec_start: 0,
        model_start: 0,
    };
    let mut input = vec![0u8; 212];
    input[64..68].copy_from_slice(&4u32.to_le_bytes());
    input[72..80].copy_from_slice(&((4u64 << 20) | 2).to_le_bytes());
    for (chunk, name) in input[192..].chunks_exact_mut(4).zip([
        "car/hullinfo",
        "car/vehicleinfostr",
        "car/handlinginfo",
        "car/hullinfo",
        "other",
    ]) {
        chunk.copy_from_slice(&joaat(name).to_le_bytes());
    }
    for ai in [false, true] {
        let mut b = input.clone();
        r.bind_sheets(&mut b, "car", "stock", ai)?;
        assert_eq!(&b[..196], &input[..196]);
        assert_eq!(word(&b, 196)?, joaat("car_vehicleinfostr"));
        assert_eq!(
            word(&b, 200)?,
            joaat(if ai {
                "car_handlinginfo"
            } else {
                "stock/handlinginfo"
            })
        );
        assert_eq!(word(&b, 204)?, joaat("stock/hullinfo"));
        assert_eq!(word(&b, 208)?, joaat("other"));
        let before = b.clone();
        r.bind_sheets(&mut b, "car", "stock", ai)?;
        assert_eq!(b, before);
    }
    input[64..68].copy_from_slice(&5u32.to_le_bytes());
    assert!(r.bind_sheets(&mut input, "car", "stock", true).is_err());
    input[64..68].copy_from_slice(&4u32.to_le_bytes());
    r.fixups.clear();
    assert!(r.bind_sheets(&mut input, "car", "stock", true).is_err());
    Ok(())
}
