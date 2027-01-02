//! Optional integration with VISE Menu's Vehicle Spawner.
//!
//! Use the fragment identity, not the shorter item or model label. VISE
//! recomputes the 64-bit model hash before accepting an Installed Add-on.
//! The index belongs to Vehicle Forge. Publish a merged copy for the session
//! and put the original bytes back only if the copy is still ours.
use crate::{Fleet, keys, package::plain};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const MAX_ROWS: usize = 256;
const MAX_BYTES: u64 = 64 * 1024;

pub struct MenuIndex {
    dir: PathBuf,
    _lock: crate::lock::Lock,
}

#[derive(Serialize, Deserialize)]
struct Receipt {
    merged: String,
    // An absent index falls back to VehicleSDKStudio, even if that
    // fallback is non-empty. An existing empty index suppresses it.
    original: Option<usize>,
    before: String,
}

fn digest(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    plain(path, false)?;
    let mut data = Vec::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= MAX_BYTES,
        "oversized {}",
        path.display()
    );
    Ok(Some(data))
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = File::create_new(&tmp)?;
    let publish = || -> Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        Ok(())
    };
    let result = publish();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn merge(source: &[u8], rows: BTreeMap<&str, (u64, String)>) -> Result<Vec<u8>> {
    let mut ids = BTreeMap::new();
    for line in std::str::from_utf8(source)?.lines() {
        let mut fields = line.splitn(3, '\t');
        if let (Some(id), Some(hash), Some(_)) = (fields.next(), fields.next(), fields.next()) {
            ids.insert(id, hash);
        }
    }
    let mut merged = source.to_vec();
    for (id, (hash, label)) in rows {
        ensure!(
            hash != 0 && hash == keys::fragment(id),
            "invalid model hash for {id}"
        );
        ensure!(
            !label.is_empty() && !label.chars().any(char::is_control),
            "invalid spawner label for {id}"
        );
        // The VISE Luau and Menu readers both accept a 64-byte name.
        // Preserve the complete spawn ID and never split a UTF-8 sequence.
        let mut label = label;
        if label.len() > 64 {
            let mut end = 64 - "...".len();
            while !label.is_char_boundary(end) {
                end -= 1;
            }
            label.truncate(end);
            label.push_str("...");
        }
        if let Some(existing) = ids.get(id) {
            ensure!(
                existing.eq_ignore_ascii_case(&format!("{hash:016x}")),
                "conflicting Vehicle Forge model {id}"
            );
            continue;
        }
        ensure!(
            ids.len() < MAX_ROWS,
            "VISE supports at most {MAX_ROWS} installed add-ons"
        );
        ids.insert(id, "");
        if !merged.is_empty() && !merged.ends_with(b"\n") {
            merged.push(b'\n');
        }
        writeln!(merged, "{id}\t{hash:016x}\t{label}")?;
    }
    ensure!(
        merged.len() as u64 <= MAX_BYTES,
        "merged VISE index too large"
    );
    Ok(merged)
}

impl Fleet {
    pub fn menu_index(&self, local: &Path) -> Result<MenuIndex> {
        let rows = self
            .cars
            .values()
            .map(|car| {
                let v = &car.vehicle;
                (
                    v.id.as_str(),
                    (
                        v.identity.fragment,
                        format!("{} {}", v.manufacturer, v.name)
                            .trim_start()
                            .to_owned(),
                    ),
                )
            })
            .collect();
        MenuIndex::publish(local, rows)
    }
}

impl MenuIndex {
    /// Recover an interrupted session, including when there are no add-ons
    /// left to publish. Do not create a profile for a stock start.
    pub fn recover(local: &Path) -> Result<()> {
        let dir = local.join("VehicleForge");
        if dir.join("tequila-menu.json").try_exists()? {
            plain(&dir, true)?;
            let lock = crate::lock::acquire(&dir.join("tequila-menu.lock"))?;
            Self { dir, _lock: lock }.restore()?;
        }
        Ok(())
    }

    fn publish(local: &Path, rows: BTreeMap<&str, (u64, String)>) -> Result<Self> {
        ensure!(local.is_absolute(), "LOCALAPPDATA must be absolute");
        let dir = local.join("VehicleForge");
        fs::create_dir_all(&dir)?;
        plain(&dir, true)?;
        let lock_path = dir.join("tequila-menu.lock");
        let lock = crate::lock::acquire(&lock_path)
            .context("another Tequila session owns the VISE menu index")?;
        let index = Self { dir, _lock: lock };
        index.restore()?;
        let path = index.dir.join("addons.tsv");
        let current = read(&path)?;
        let original = current.as_ref().map(Vec::len);
        let source = match &current {
            Some(bytes) => bytes.clone(),
            None => {
                let old = local.join("VehicleSDKStudio");
                if old.try_exists()? {
                    plain(&old, true)?;
                }
                read(&old.join("addons.tsv"))?.unwrap_or_default()
            }
        };
        let merged = merge(&source, rows)?;
        if merged != source {
            let receipt = Receipt {
                merged: digest(&merged),
                original,
                before: digest(current.as_deref().unwrap_or_default()),
            };
            write(
                &index.dir.join("tequila-menu.json"),
                &serde_json::to_vec(&receipt)?,
            )?;
            ensure!(
                read(&path)? == current,
                "Vehicle Forge changed during registration"
            );
            write(&path, &merged)?;
        }
        Ok(index)
    }

    fn restore(&self) -> Result<()> {
        let marker = self.dir.join("tequila-menu.json");
        let Some(meta) = read(&marker)? else {
            return Ok(());
        };
        let receipt: Receipt = serde_json::from_slice(&meta)?;
        let path = self.dir.join("addons.tsv");
        let current = read(&path)?;
        let data = current.as_deref().unwrap_or_default();
        if digest(data) == receipt.merged {
            if let Some(len) = receipt.original {
                let original = data.get(..len).context("invalid VISE index length")?;
                ensure!(
                    digest(original) == receipt.before,
                    "invalid VISE index backup"
                );
                write(&path, original)?;
            } else {
                fs::remove_file(path)?;
            }
        } else {
            ensure!(
                current.as_ref().map(Vec::len) == receipt.original
                    && digest(data) == receipt.before,
                "addons.tsv was edited externally. Preserving it and tequila-menu.json for review"
            );
        }
        fs::remove_file(marker)?;
        Ok(())
    }
}

impl Drop for MenuIndex {
    fn drop(&mut self) {
        if let Err(e) = self.restore() {
            eprintln!("Could not restore VISE menu index: {e:#}");
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> BTreeMap<&'static str, (u64, String)> {
        ["one_car", "two_bikes"]
            .into_iter()
            .map(|id| (id, (keys::fragment(id), format!("Demo {id}"))))
            .collect()
    }

    #[test]
    fn registration_uses_exact_vehicle_hashes() -> Result<()> {
        let data = merge(b"", rows())?;
        let text = std::str::from_utf8(&data)?;
        for (id, (hash, label)) in rows() {
            assert!(
                text.lines()
                    .any(|l| l == format!("{id}\t{hash:016x}\t{label}"))
            );
        }
        assert_eq!(merge(&data, rows())?, data);
        Ok(())
    }

    #[test]
    fn long_labels_keep_the_spawn_key_and_valid_utf8() -> Result<()> {
        let row = BTreeMap::from([("demo", (keys::fragment("demo"), "\u{e9}".repeat(50)))]);
        let line = String::from_utf8(merge(&[], row)?)?;
        let (key, text) = line.trim_end().rsplit_once('\t').unwrap();
        assert_eq!(key, format!("demo\t{:016x}", keys::fragment("demo")));
        assert!(text.len() <= 64 && text.ends_with("..."));
        Ok(())
    }

    #[test]
    fn rejects_conflicts_and_overflow() {
        assert!(merge(b"one_car\t0000000000000001\tOther", rows()).is_err());
        let full = (0..MAX_ROWS)
            .map(|i| {
                format!(
                    "ext{i}\t{:016x}\tOther\n",
                    keys::fragment(&format!("ext{i}"))
                )
            })
            .collect::<String>();
        assert!(merge(full.as_bytes(), rows()).is_err());
        let mut bad = rows();
        bad.get_mut("one_car").unwrap().1.push('\n');
        assert!(merge(b"", bad).is_err());
    }

    #[test]
    fn recovers_after_an_interrupted_launch_without_republishing() -> Result<()> {
        let root = std::env::temp_dir().join(format!("tequila-recover-{}", std::process::id()));
        fs::create_dir(&root)?;
        MenuIndex::recover(&root)?;
        let dir = root.join("VehicleForge");
        assert!(!dir.exists());
        fs::create_dir(&dir)?;
        let original = b"# retained entry\r\n";
        let data = merge(original, rows())?;
        let marker = dir.join("tequila-menu.json");
        let index = dir.join("addons.tsv");
        let receipt = Receipt {
            merged: digest(&data),
            before: digest(original),
            original: Some(original.len()),
        };
        fs::write(&marker, serde_json::to_vec(&receipt)?)?;
        fs::write(&index, data)?;
        MenuIndex::recover(&root)?;
        assert_eq!(fs::read(index)?, original);
        assert!(!marker.exists());
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn sessions_restore_exact_index_and_respect_legacy() -> Result<()> {
        let root = std::env::temp_dir().join(format!(
            "tequila-menu-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let current = root.join("VehicleForge/addons.tsv");
        let legacy = root.join("VehicleSDKStudio/addons.tsv");
        fs::create_dir_all(legacy.parent().unwrap())?;
        let old = format!("third\t{:016x}\tExisting", keys::fragment("third"));
        fs::write(&legacy, &old)?;
        {
            let _first = MenuIndex::publish(&root, rows())?;
            assert!(fs::read_to_string(&current)?.starts_with(&old));
            assert!(MenuIndex::publish(&root, rows()).is_err());
        }
        assert!(!current.try_exists()?);
        for prior in ["", old.as_str(), "# comment\r\n"] {
            fs::write(&current, prior)?;
            {
                let _index = MenuIndex::publish(&root, rows())?;
                assert_eq!(fs::read(&current)?, merge(prior.as_bytes(), rows())?);
            }
            assert_eq!(fs::read_to_string(&current)?, prior);
        }
        {
            let _index = MenuIndex::publish(&root, rows())?;
            fs::write(&current, "New external data")?;
        }
        assert_eq!(fs::read_to_string(&current)?, "New external data");
        assert!(MenuIndex::publish(&root, rows()).is_err());
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
