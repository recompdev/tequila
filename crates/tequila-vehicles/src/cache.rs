//! Content-addressed loose vehicle data. A failed build never replaces
//! an existing generation.
use crate::{
    Fleet,
    package::{file, plain},
};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const STREAM: &str = "mods/stream/tequila-vehicles/addon";
const REGISTER: &str = "mods/stream/tequila-vehicles/lights_and_vehicleinfo.zmt";

pub struct Compiled<'a> {
    fleet: &'a Fleet,
    stock: PathBuf,
    files: BTreeMap<&'static str, Vec<u8>>,
    pub models: usize,
}

impl Fleet {
    pub fn len(&self) -> usize {
        self.cars.len()
    }
    pub fn is_empty(&self) -> bool {
        self.cars.is_empty()
    }
    pub fn compile(&self, stock: &Path) -> Result<Compiled<'_>> {
        plain(stock, true)?;
        ensure!(!self.is_empty(), "no enabled vehicle packages");
        let merged = self.merge(&file(&stock.join("register"), 32 * 1024 * 1024)?)?;
        let mut files = BTreeMap::new();
        let mut master = crate::stream::rsc(3, merged.data.len(), merged.data.len())?.to_vec();
        master.extend(merged.data);
        files.insert(REGISTER, master);
        if let Some(table) = crate::handling::compile(self, stock)? {
            files.insert(crate::handling::PATH, table);
        }
        let mut sources = BTreeMap::new();
        for (name, car) in &self.cars {
            let missing = car.requirements(stock)?;
            ensure!(missing.is_empty(), "{name} needs {}", missing.join(", "));
            sources.insert(name, (&car.vehicle, &car.files));
        }
        files.insert("vehicles.json", serde_json::to_vec(&sources)?);
        Ok(Compiled {
            fleet: self,
            stock: stock.to_owned(),
            files,
            models: merged.models,
        })
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Receipt {
    key: String,
    files: BTreeMap<String, String>,
}

fn manifest(dir: &Path, root: &Path, files: &mut BTreeMap<String, String>) -> Result<()> {
    plain(dir, true)?;
    for item in fs::read_dir(dir)? {
        let path = item?.path();
        if path.is_dir() {
            manifest(&path, root, files)?;
            continue;
        }
        let rel = path
            .strip_prefix(root)?
            .to_str()
            .context("invalid asset name")?
            .replace('\\', "/");
        if rel == "ready.json" {
            continue;
        }
        let size = plain(&path, false)?.len();
        ensure!(size <= 512 * 1024 * 1024 + 16, "oversize cache entry");
        let mut hash = blake3::Hasher::new();
        hash.update_reader(fs::File::open(&path)?.take(size + 1))?;
        files.insert(rel, hash.finalize().to_hex().to_string());
    }
    Ok(())
}

fn write(path: &Path, data: &[u8]) -> Result<()> {
    let mut f = fs::File::create_new(path)?;
    f.write_all(data)?;
    f.sync_all()?;
    Ok(())
}

impl Compiled<'_> {
    pub fn key(&self) -> String {
        let mut digest = blake3::Hasher::new();
        digest.update(b"tequila-standalone-v1");
        for (name, bytes) in &self.files {
            digest.update(name.as_bytes());
            digest.update(blake3::hash(bytes).as_bytes());
        }
        digest.finalize().to_hex().to_string()
    }

    pub fn prepare(&self, root: &Path) -> Result<PathBuf> {
        ensure!(!self.fleet.cars.is_empty(), "nothing to prepare");
        fs::create_dir_all(root)?;
        plain(root, true)?;
        let key = self.key();
        let path = root.join(&key);
        if path.try_exists()? {
            self.verify(&path)?;
            return Ok(path);
        }
        let stage = root.join(format!(
            ".pending-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir(&stage)?;
        let build = || -> Result<()> {
            fs::create_dir_all(stage.join(STREAM))?;
            fs::create_dir_all(stage.join("mods/platform/data"))?;
            for (name, bytes) in &self.files {
                write(&stage.join(name), bytes)?;
            }
            for c in self.fleet.cars.values() {
                c.write_streams(&self.stock, &stage.join(STREAM))?;
            }
            let mut files = BTreeMap::new();
            manifest(&stage, &stage, &mut files)?;
            write(
                &stage.join("ready.json"),
                &serde_json::to_vec_pretty(&Receipt { key, files })?,
            )?;
            self.verify(&stage)?;
            fs::rename(&stage, &path)?;
            Ok(())
        };
        if let Err(err) = build() {
            let _ = fs::remove_dir_all(&stage);
            return Err(err);
        }
        Ok(path)
    }

    pub fn verify(&self, path: &Path) -> Result<()> {
        plain(path, true)?;
        let receipt: Receipt =
            serde_json::from_slice(&file(&path.join("ready.json"), 4 * 1024 * 1024)?)?;
        ensure!(receipt.key == self.key(), "incorrect cache identity");
        let mut actual = BTreeMap::new();
        manifest(path, path, &mut actual)?;
        ensure!(
            receipt.files == actual,
            "cache incomplete or changed at {}",
            path.display()
        );
        for (name, bytes) in &self.files {
            ensure!(
                actual.get(*name) == Some(&blake3::hash(bytes).to_hex().to_string()),
                "unexpected compiled file {name}"
            );
        }
        Ok(())
    }
}

pub(crate) fn mount_files(path: &Path) -> Result<BTreeMap<String, String>> {
    let mut receipt: Receipt =
        serde_json::from_slice(&file(&path.join("ready.json"), 4 * 1024 * 1024)?)?;
    receipt.files.remove("vehicles.json");
    Ok(receipt.files)
}
