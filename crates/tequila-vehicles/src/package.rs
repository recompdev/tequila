use crate::catalog::{Catalog, Metadata, Vehicle, valid_id};
use crate::{keys, register};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct Graft {
    #[serde(skip)]
    pub(crate) wrapped: bool,
    pub name: String,
    pub path: String,
    pub ty: Option<u8>,
    pub like: Option<String>,
    pub h32: Option<u32>,
    pub virt: Option<u32>,
    #[serde(default)]
    pub needs: Vec<String>,
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct Part {
    pub kind: String,
    pub path: String,
}

#[derive(Deserialize, Serialize, Debug)]
pub struct Package {
    pub name: String,
    pub register: String,
    pub grafts: Vec<Graft>,
    #[serde(default)]
    pub parts: Vec<Part>,
    #[serde(default)]
    pub patches: Vec<String>,
}

#[derive(Debug)]
pub struct Prepared {
    pub vehicle: Vehicle,
    pub files: BTreeMap<String, String>,
    pub register: Vec<u8>,
    pub records: usize,
    pub package: Package,
    pub directory: PathBuf,
}

#[derive(Debug, Default)]
pub struct Fleet {
    pub(crate) cars: BTreeMap<String, Prepared>,
}

pub(crate) fn plain(path: &Path, dir: bool) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(path).with_context(|| path.display().to_string())?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            m.file_attributes() & 0x400 == 0,
            "linked path {}",
            path.display()
        );
    }
    ensure!(
        if dir { m.is_dir() } else { m.is_file() },
        "unexpected file type {}",
        path.display()
    );
    Ok(m)
}

pub(crate) fn file(path: &Path, max: u64) -> Result<Vec<u8>> {
    let meta = plain(path, false)?;
    ensure!(
        (1..=max).contains(&meta.len()),
        "invalid size {}",
        path.display()
    );
    let mut data = Vec::new();
    File::open(path)?.take(max + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 == meta.len(),
        "changed during read {}",
        path.display()
    );
    Ok(data)
}

pub(crate) fn resource(name: &str) -> Result<()> {
    let (stem, ext) = name
        .split_once('.')
        .context("expected resource extension")?;
    ensure!(
        name.len() <= 120
            && !stem.is_empty()
            && stem
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            && matches!(
                ext,
                "zft"
                    | "zdr"
                    | "ztd"
                    | "zmt"
                    | "s21reg"
                    | "s21models"
                    | "s21walk"
                    | "s21tints"
                    | "s21handling"
                    | "s21rims"
                    | "s21rig"
                    | "s21diff"
            ),
        "expected a local vehicle resource, got {name}"
    );
    let upper = stem.to_ascii_uppercase();
    ensure!(
        !matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            && !((upper.starts_with("COM") || upper.starts_with("LPT"))
                && upper.len() == 4
                && upper.as_bytes()[3].is_ascii_digit()),
        "reserved device name"
    );
    Ok(())
}

#[test]
fn only_local_data() {
    for path in [
        "a.dll",
        "../a.zft",
        "CON.zft",
        "/absolute.zft",
        "c\\a.zft",
        "a:stream.zft",
        "a.zft.exe",
        "x.asi",
        "NUL.zmt",
    ] {
        assert!(resource(path).is_err());
    }
}

fn read_json<T: serde::de::DeserializeOwned>(
    dir: &Path,
    filename: &str,
    files: &mut BTreeMap<String, String>,
) -> Result<T> {
    let data = file(&dir.join(filename), 1024 * 1024)?;
    files.insert(filename.into(), blake3::hash(&data).to_hex().to_string());
    serde_json::from_slice(data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data))
        .with_context(|| format!("parsing {filename}"))
}

fn hex64(value: &str) -> Result<u64> {
    ensure!(value.len() == 16, "invalid resource ID {value}");
    Ok(u64::from_str_radix(value, 16)?)
}

fn native_resources(dir: &Path, id: &str) -> Result<Package> {
    ensure!(valid_id(id), "invalid vehicle ID");
    let mut grafts = Vec::new();
    for suffix in ["", "_mid", "_hi", "_vehicleinfostr", "_handlinginfo"] {
        let model = matches!(suffix, "" | "_mid" | "_hi");
        let stem = format!("{id}{suffix}");
        let path = format!("{stem}.{}", if model { "zft" } else { "zmt" });
        resource(&path)?;
        let p = dir.join(&path);
        if suffix == "_handlinginfo" && !p.try_exists()? {
            continue;
        }
        let size = plain(&p, false)?.len() as usize;
        ensure!(
            (32..=512 * 1024 * 1024).contains(&size),
            "resource size {path}"
        );
        let mut head = [0; 16];
        File::open(&p)?.read_exact(&mut head)?;
        let cpu = u32::from_le_bytes(head[8..12].try_into()?) & !15;
        ensure!(
            head == crate::stream::rsc(if model { 98 } else { 3 }, cpu as usize, size - 16)?,
            "expected uncompressed RSC8 {path}"
        );
        grafts.push(Graft {
            name: format!("{:016x}", keys::fragment(&stem)),
            path,
            ty: Some(if model { 3 } else { 11 }),
            like: None,
            h32: Some(keys::joaat(&stem)),
            virt: Some(cpu),
            needs: Vec::new(),
            wrapped: true,
        });
    }
    let mut parts = vec![Part {
        kind: "models".into(),
        path: format!("{id}.s21models"),
    }];
    let handling = format!("{id}.s21handling");
    if dir.join(&handling).try_exists()? {
        parts.push(Part {
            kind: "handling".into(),
            path: handling,
        });
    }
    let paint = format!("{id}.s21patch");
    let patches = if dir.join(&paint).try_exists()? {
        vec![paint]
    } else {
        Vec::new()
    };
    Ok(Package {
        name: id.into(),
        register: format!("{id}.s21reg"),
        grafts,
        parts,
        patches,
    })
}

fn spec(dir: &Path, catalog: &mut Catalog) -> Result<Prepared> {
    let mut files = BTreeMap::new();
    let mut meta: Metadata = if dir.join("vehicle.json").try_exists()? {
        read_json(dir, "vehicle.json", &mut files)?
    } else {
        Metadata::default()
    };
    let package = if let Some(package) = meta.resources.take() {
        ensure!(
            !dir.join("s21car.json").try_exists()?,
            "ambiguous package description"
        );
        package
    } else if dir.join("s21car.json").try_exists()? {
        read_json(dir, "s21car.json", &mut files)?
    } else {
        native_resources(dir, meta.id.as_deref().context("vehicle.json needs an id")?)?
    };
    let id = package.name.as_str();
    ensure!(valid_id(id), "invalid vehicle ID {id}");
    ensure!(
        package.grafts.len() <= 256 && package.parts.len() <= 32 && package.patches.len() <= 16,
        "too many resources"
    );
    ensure!(
        package.patches.is_empty(),
        "external paint patches require conversion to standalone resources"
    );
    let mut paths = BTreeSet::new();
    let mut levels = BTreeSet::new();
    let mut like = None;
    for g in &package.grafts {
        resource(&g.path)?;
        let key = hex64(&g.name)?;
        ensure!(
            key != 0
                && !g
                    .like
                    .as_ref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(&g.name)),
            "donor collision"
        );
        ensure!(
            g.needs.len() <= 128 && g.needs.iter().all(|x| hex64(x).is_ok()),
            "bad texture reference"
        );
        ensure!(paths.insert(g.path.clone()), "duplicate file {}", g.path);
        match g.ty {
            Some(3) => {
                let stem = g.path.strip_suffix(".zft").context("expected .zft")?;
                let suffix = stem.strip_prefix(id).context("foreign fragment")?;
                ensure!(
                    matches!(suffix, "" | "_hi" | "_mid") && levels.insert(suffix),
                    "duplicate or foreign LOD"
                );
                ensure!(
                    keys::fragment(stem) == key && g.h32 == Some(keys::joaat(stem)),
                    "model identifier mismatch {}",
                    g.path
                );
                if suffix.is_empty() {
                    like = g.like.as_deref().map(hex64).transpose()?;
                }
            }
            Some(2) => ensure!(g.path == format!("{}.zdr", g.name), "invalid shared wheel"),
            Some(11) => {
                let sheet = g
                    .path
                    .strip_suffix(".s21diff")
                    .or_else(|| g.path.strip_suffix(".zmt"))
                    .context("expected data sheet")?;
                let stem = sheet.strip_prefix(&format!("{id}_")).unwrap_or(sheet);
                ensure!(
                    matches!(
                        stem,
                        "vehicleinfo" | "vehicleinfostr" | "handlinginfo" | "lights" | "hullinfo"
                    ) && (key == keys::fragment(&format!("{id}/{stem}"))
                        || key == keys::fragment(&format!("{id}_{stem}"))),
                    "foreign sheet {}",
                    g.path
                );
            }
            Some(17) => ensure!(
                g.path == format!("rt_{}.s21diff", g.name),
                "bad model acceleration resource"
            ),
            _ => anyhow::bail!("unknown vehicle resource {}", g.path),
        }
    }
    ensure!(levels.contains(""), "base fragment missing");
    for g in package.grafts.iter().filter(|g| g.ty == Some(17)) {
        ensure!(
            package
                .grafts
                .iter()
                .any(|z| z.ty == Some(3) && z.name == g.name),
            "foreign model acceleration data"
        );
    }
    let mut kinds = BTreeSet::new();
    for p in &package.parts {
        resource(&p.path)?;
        ensure!(
            matches!(
                p.kind.as_str(),
                "models" | "walk" | "rims" | "handling" | "tints" | "rig"
            ) && p.path.ends_with(&format!(".s21{}", p.kind))
                && kinds.insert(&p.kind)
                && paths.insert(p.path.clone()),
            "invalid shared table part"
        );
    }
    ensure!(
        kinds.iter().any(|kind| kind.as_str() == "models"),
        "{id} needs a .s21models fragment to register its model and levels of detail"
    );
    resource(&package.register)?;
    ensure!(
        package.register.ends_with(".s21reg"),
        "wrong registration type"
    );
    let mut register = file(&dir.join(&package.register), 16 * 1024 * 1024)?;
    files.insert(
        package.register.clone(),
        blake3::hash(&register).to_hex().to_string(),
    );
    let info = register::parse(&register, id, keys::fragment(id))?;
    ensure!(
        info.handling != keys::joaat(id) || kinds.iter().any(|name| name.as_str() == "handling"),
        "{id} needs a matching .s21handling physics record"
    );
    let vehicle = catalog.bind(id, meta, &info, like)?;
    info.bind_sheets(
        &mut register,
        id,
        &vehicle.template,
        package
            .grafts
            .iter()
            .any(|g| crate::stream::sheet(g) == Some("handlinginfo")),
    )?;
    info.assign(
        &mut register,
        vehicle.identity.item,
        vehicle.display,
        vehicle.make,
    )?;
    let confirmed = register::parse(&register, id, vehicle.identity.fragment)?;
    ensure!(
        confirmed.spec == vehicle.identity.spec
            && confirmed.item == vehicle.identity.item
            && confirmed.label == vehicle.display
            && confirmed.make == vehicle.make,
        "registration readback"
    );
    let mut total = 0u64;
    for name in paths {
        let p = dir.join(&name);
        let length = plain(&p, false)?.len();
        total += length;
        ensure!(
            length > 0 && length <= 512 * 1024 * 1024 && total <= 2 * 1024 * 1024 * 1024,
            "resource budget exceeded"
        );
        if let Some(g) = package
            .grafts
            .iter()
            .find(|g| g.path == name && matches!(g.ty, Some(2 | 3)))
        {
            let size = g.virt.context("missing CPU/GPU split")? as u64;
            let length = if g.wrapped {
                length.checked_sub(16).context("short RSC8")?
            } else {
                length
            };
            ensure!(
                size > 0 && size < length && size.is_multiple_of(16) && length.is_multiple_of(16),
                "bad model split {name}"
            );
        }
        let mut hash = blake3::Hasher::new();
        let mut opened =
            std::io::BufReader::with_capacity(256 * 1024, File::open(&p)?.take(length + 1));
        let n = std::io::copy(&mut opened, &mut hash)?;
        ensure!(n == length, "changed resource {name}");
        files.insert(name, hash.finalize().to_hex().to_string());
    }
    Ok(Prepared {
        vehicle,
        files,
        register,
        records: info.record_count,
        package,
        directory: dir.to_owned(),
    })
}

impl Fleet {
    pub fn scan(root: &Path, stock: &Path) -> Result<Self> {
        Self::scan_with_report(root, stock, |message| eprintln!("{message}"))
    }

    /// Report discovery separately from registration, which can still fail.
    pub fn scan_with_report(
        root: &Path,
        stock: &Path,
        mut report: impl FnMut(&str),
    ) -> Result<Self> {
        plain(root, true)?;
        let mut catalog = None;
        let mut fleet = Fleet::default();
        let mut entries = fs::read_dir(root)?.collect::<std::io::Result<Vec<_>>>()?;
        entries.sort_by_key(|e| e.file_name());
        let mut resources = BTreeMap::new();
        for entry in entries {
            if entry.file_type()?.is_file() {
                continue;
            }
            let dir = entry.path();
            plain(&dir, true)?;
            let folder = entry.file_name();
            let name = folder.to_string_lossy();
            if let Some(reason) = disabled(&dir, &name)? {
                report(&format!("{name}: disabled by {reason}"));
                continue;
            }
            if !dir.join("s21car.json").try_exists()? && !dir.join("vehicle.json").try_exists()? {
                let reason = if dir.join("patches.txt").try_exists()? {
                    "patches.txt describes a replacement pack. Use a standalone vehicle package with vehicle.json or s21car.json"
                } else {
                    "no vehicle.json or s21car.json"
                };
                report(&format!("{name}: skipped ({reason})"));
                continue;
            }
            if catalog.is_none() {
                plain(stock, true)?;
                let base = file(&stock.join("register"), 32 * 1024 * 1024)?;
                catalog = Some(crate::master::catalog(&base)?);
            }
            let car = spec(&dir, catalog.as_mut().context("missing stock register")?)
                .with_context(|| format!("{name}: invalid vehicle package"))?;
            for g in &car.package.grafts {
                let key = (g.ty, hex64(&g.name)?);
                let content = (
                    car.files[&g.path].clone(),
                    g.virt,
                    g.like.clone(),
                    g.needs.clone(),
                );
                if let Some(previous) = resources.insert(key, content.clone()) {
                    ensure!(
                        g.ty == Some(2) && previous == content,
                        "conflicting resource {} in {}",
                        g.name,
                        car.vehicle.id
                    );
                }
            }
            report(&format!(
                "{name}: validated {} (0x{:016x}, {} files)",
                car.vehicle.id,
                car.vehicle.identity.fragment,
                car.files.len()
            ));
            ensure!(
                fleet.cars.insert(car.vehicle.id.clone(), car).is_none(),
                "duplicate vehicle"
            );
        }
        let mut ready = BTreeSet::new();
        while ready.len() < fleet.cars.len() {
            let before = ready.len();
            for (id, car) in &fleet.cars {
                for dep in &car.vehicle.requires {
                    ensure!(
                        fleet.cars.contains_key(dep),
                        "{id} requires missing vehicle {dep}"
                    );
                }
                if car.vehicle.requires.iter().all(|dep| ready.contains(dep)) {
                    ready.insert(id.clone());
                }
            }
            ensure!(ready.len() > before, "circular vehicle dependency");
        }
        Ok(fleet)
    }
}

fn disabled(dir: &Path, name: &str) -> Result<Option<&'static str>> {
    if name.starts_with(['_', '-']) {
        return Ok(Some("folder prefix"));
    }
    if dir.join(".disabled").try_exists()? {
        return Ok(Some(".disabled marker"));
    }
    if dir
        .with_file_name(format!("{name}.disabled"))
        .try_exists()?
    {
        return Ok(Some("sibling .disabled marker"));
    }
    Ok(None)
}

#[test]
fn disabled_packages_do_not_open_manifests() -> Result<()> {
    let root = std::env::temp_dir().join(format!("vehicle-scan-{}", std::process::id()));
    fs::create_dir(&root)?;
    for name in ["_a", "-b", "c", "d", "empty"] {
        let dir = root.join(name);
        fs::create_dir(&dir)?;
        if name != "empty" {
            fs::write(dir.join("vehicle.json"), b"malformed")?;
        }
    }
    fs::write(root.join("c/.disabled"), [])?;
    fs::write(root.join("d.disabled"), [])?;
    fs::create_dir(root.join("replace"))?;
    fs::write(root.join("replace/patches.txt"), b"unused")?;
    let mut notes = Vec::new();
    let fleet = Fleet::scan_with_report(&root, &root, |m| notes.push(m.to_owned()))?;
    assert!(fleet.cars.is_empty());
    assert_eq!(notes.len(), 6);
    assert_eq!(
        notes.iter().filter(|m| m.contains("disabled by")).count(),
        4
    );
    assert!(notes.iter().any(|m| m.contains("empty: skipped")));
    assert!(notes.iter().any(|m| m.contains("replace: skipped")
        && m.contains("patches.txt")
        && m.contains("standalone")));
    let mut files = BTreeMap::new();
    let err = format!(
        "{:#}",
        read_json::<Metadata>(&root.join("_a"), "vehicle.json", &mut files).unwrap_err()
    );
    assert!(
        err.contains("parsing vehicle.json") && err.contains("line 1"),
        "{err}"
    );
    fs::remove_dir_all(root)?;
    Ok(())
}
