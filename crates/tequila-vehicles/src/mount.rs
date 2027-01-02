//! VISE mounts loose resources before loading the stock type tables. Keep
//! the combined register above the add-on directory. Never replace an
//! existing file in the user's mods folder.
use crate::{
    Compiled, handling, lock,
    package::{file, plain},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const STREAM: &str = "mods/stream/tequila-vehicles";
const RECEIPT: &str = "tequila-vehicle-state/mounted.json";

pub struct Mount {
    runtime: PathBuf,
    _lock: lock::Lock,
}

fn paths(runtime: &Path, handling: bool) -> Result<()> {
    for rel in [
        "mods",
        "mods/stream",
        "mods/stream/tequila-vehicles",
        "mods/stream/tequila-vehicles/addon",
        "mods/platform",
        "mods/platform/data",
    ] {
        if !handling && rel.starts_with("mods/platform") {
            continue;
        }
        let dir = runtime.join(rel);
        if !dir.try_exists()? {
            fs::create_dir(&dir)?;
        }
        plain(&dir, true)?;
    }
    Ok(())
}

fn permitted(name: &str) -> bool {
    if name == handling::PATH || name == "mods/stream/tequila-vehicles/lights_and_vehicleinfo.zmt" {
        return true;
    }
    name.strip_prefix("mods/stream/tequila-vehicles/addon/")
        .is_some_and(|leaf| {
            crate::package::resource(leaf).is_ok()
                && [".zft", ".zdr", ".zmt"]
                    .iter()
                    .any(|ext| leaf.ends_with(ext))
        })
}

impl Mount {
    fn lock(runtime: &Path) -> Result<Self> {
        plain(runtime, true)?;
        let dir = runtime.join("tequila-vehicle-state");
        if !dir.try_exists()? {
            fs::create_dir(&dir)?;
        }
        plain(&dir, true)?;
        let lock = lock::acquire(&dir.join("active.lock"))
            .context("another session owns the vehicle mount")?;
        Ok(Self {
            runtime: runtime.to_owned(),
            _lock: lock,
        })
    }

    pub fn recover(runtime: &Path) -> Result<()> {
        if runtime.join(RECEIPT).try_exists()? {
            Self::lock(runtime)?.remove()?;
        }
        Ok(())
    }

    fn remove(&self) -> Result<()> {
        let marker = self.runtime.join(RECEIPT);
        if !marker.try_exists()? {
            return Ok(());
        }
        let hashes: BTreeMap<String, String> =
            serde_json::from_slice(&file(&marker, 4 * 1024 * 1024)?)?;
        paths(&self.runtime, hashes.contains_key(handling::PATH))?;
        for (name, expected) in &hashes {
            ensure!(permitted(name), "invalid vehicle mount receipt");
            let path = self.runtime.join(name);
            if path.try_exists()? {
                plain(&path, false)?;
                let mut hash = blake3::Hasher::new();
                hash.update_reader(fs::File::open(&path)?)?;
                ensure!(
                    hash.finalize().to_hex().as_str() == expected,
                    "{name} changed. Preserving the mounted files for review"
                );
            }
        }
        for name in hashes.keys() {
            let path = self.runtime.join(name);
            if path.try_exists()? {
                fs::remove_file(path)?;
            }
        }
        fs::remove_file(marker)?;
        for dir in [
            self.runtime.join(STREAM).join("addon"),
            self.runtime.join(STREAM),
        ] {
            let _ = fs::remove_dir(dir);
        }
        Ok(())
    }
}
impl Drop for Mount {
    fn drop(&mut self) {
        if let Err(e) = self.remove() {
            eprintln!("Could not unmount add-on vehicles: {e:#}");
        }
    }
}

impl Compiled<'_> {
    pub fn mount(&self, prepared: &Path, runtime: &Path) -> Result<Mount> {
        self.verify(prepared)?;
        let mounted = Mount::lock(runtime)?;
        mounted.remove()?;
        let hashes = crate::cache::mount_files(prepared)?;
        paths(runtime, hashes.contains_key(handling::PATH))?;
        for name in hashes.keys() {
            ensure!(permitted(name), "unexpected loose resource {name}");
            ensure!(
                !runtime.join(name).try_exists()?,
                "existing mod already provides {name}"
            );
        }
        let marker = runtime.join(RECEIPT);
        let staging = marker.with_extension(format!("{}.tmp", std::process::id()));
        let mut f = fs::File::create_new(&staging)?;
        serde_json::to_writer(&mut f, &hashes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(staging, marker)?;
        for name in hashes.keys() {
            let src = prepared.join(name);
            let dst = runtime.join(name);
            if fs::hard_link(&src, &dst).is_err() {
                let mut target = fs::File::create_new(&dst)?;
                std::io::copy(&mut fs::File::open(src)?, &mut target)?;
                target.sync_all()?;
            }
        }
        Ok(mounted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_mount_preserves_external_edits_and_unrelated_files() -> Result<()> {
        let root = std::env::temp_dir().join(format!("vehicle-mount-{}", std::process::id()));
        fs::create_dir(&root)?;
        Mount::recover(&root)?;
        assert!(!root.join("mods").exists());
        let guard = Mount::lock(&root)?;
        assert!(Mount::lock(&root).is_err());
        paths(&root, false)?;
        let name = format!("{STREAM}/addon/demo.zft");
        let extra = root.join(STREAM).join("readme.txt");
        fs::write(&extra, b"user")?;
        let hashes = BTreeMap::from([(name.as_str(), blake3::hash(b"model").to_hex().to_string())]);
        fs::write(root.join(RECEIPT), serde_json::to_vec(&hashes)?)?;
        fs::write(root.join(&name), b"changed")?;
        assert!(guard.remove().is_err());
        assert_eq!(fs::read(root.join(&name))?, b"changed");
        fs::write(root.join(&name), b"model")?;
        drop(guard);
        assert!(!root.join(&name).exists());
        assert!(!root.join(RECEIPT).exists());
        assert_eq!(fs::read(&extra)?, b"user");
        assert!(!permitted("mods/stream/tequila-vehicles/addon/../data.zft"));
        assert!(!permitted("mods/stream/tequila-vehicles/addon/demo.dll"));
        fs::remove_dir_all(&root)?;
        Ok(())
    }
}
