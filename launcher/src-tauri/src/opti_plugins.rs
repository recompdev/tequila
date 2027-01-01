//! Three independently versioned OptiScaler providers. No proxy or third-party installer.
use anyhow::{Context, Result, bail, ensure};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tempfile::TempDir;
use zip::ZipArchive;

const LIMIT: u64 = 384 * 1024 * 1024;
const TOOL: &str = "dlssnr-amd/model-tools/dlssnr_extract_model.exe";
const TOOL_SHA: &str = "233ebd378471e5e3bf765107c583dc8c6f4376d3372d35867ec581cdea35b44d";
#[path = "opti_nr.rs"]
pub(crate) mod nr;
#[path = "opti_rr.rs"]
mod rr;
const META: &str = ".tequila-version.json";
pub struct Plugin {
    id: &'static str,
    repo: &'static str,
    folder: &'static str,
    pin: &'static str,
    sha: &'static str,
    pinned_asi_sha: &'static str,
    model: &'static str,
    pub runtime: Option<&'static str>,
}
const PLUGINS: [Plugin; 3] = [
    Plugin {
        id: "sr",
        repo: "OpenSR-ACO",
        folder: "opensr-amd",
        pin: "0.1.7.1",
        sha: "7791cb8e8465744a6edacfcf726fc40f92113bedb38f2684ca3723397da8d580",
        pinned_asi_sha: "ad28d81fa77b9d3eeb12f5759ad8d03e5584a8ef3c17f6ceb2cb4df09715f643",
        model: "nvngx_dlss.dll",
        runtime: Some("dlss"),
    },
    Plugin {
        id: "rr",
        repo: "OtterRR",
        folder: "OtterRR",
        pin: "2.1.3",
        sha: "799b447a680781fa9689b4295ddbcb732f135c52f6c52d6201dffb1ff39c5e6f",
        pinned_asi_sha: "f739f6cbcace2276c755851f4206992d513c07456feda1e8e0cb7e3c509fc326",
        model: "nvngx_dlssd.dll",
        runtime: Some("dlss-rr"),
    },
    Plugin {
        id: "nr",
        repo: "DLSSNR-AMD",
        folder: "dlssnr-amd",
        pin: "0.1.2m7",
        sha: "93b7952bf9d5f5b316005668ee059f2d98a3e72d499f21d4805f76c2a60669ce",
        pinned_asi_sha: "67a0547306e995451bf95982e817a878d4a51e40fb74a7c04f114c639405df93",
        model: "CC_SMALL_FP8.bin",
        runtime: None,
    },
];

pub fn lookup(id: &str) -> Result<&'static Plugin> {
    PLUGINS
        .iter()
        .find(|p| p.id == id)
        .context("Unknown OptiScaler plugin")
}
#[derive(Serialize, Deserialize)]
struct Installed {
    version: String,
    asi_sha256: String,
}
#[derive(Serialize)]
pub struct Status {
    id: &'static str,
    folder: &'static str,
    pin: &'static str,
    version: Option<String>,
    installed: bool,
    pub(crate) enabled: bool,
    assets: bool,
    missing: Vec<String>,
    model: String,
    found: bool,
    nr: Option<nr::Info>,
    pub(crate) rr: Option<rr::Info>,
}
pub fn list(root: &Path) -> Vec<Status> {
    PLUGINS.iter().map(|p| p.status(root)).collect()
}
fn valid_version(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 40
        && v.starts_with(|c: char| c.is_ascii_digit())
        && !v.contains("..")
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
}
fn hash(file: &Path) -> Result<String> {
    let mut source = File::open(file)?;
    ensure!(source.metadata()?.len() <= LIMIT, "Unexpected file size");
    let mut hasher = Sha256::new();
    io::copy(&mut source, &mut hasher)?;
    Ok(hex::encode(hasher.finalize()))
}
fn present(file: &Path) -> bool {
    file.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
}
fn client() -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(600))
        .user_agent("Tequila-OptiPlugins/1.1")
        .build()?)
}
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    digest: Option<String>,
}
impl Plugin {
    fn asi(&self, enabled: bool) -> String {
        format!(
            "OptiScaler/plugins/{}.asi{}",
            self.folder,
            if enabled { "" } else { ".disabled" }
        )
    }
    fn asset_name(&self, v: &str) -> String {
        match self.id {
            "sr" => format!("OpenSR-v{v}-OptiScaler.zip"),
            "rr" => format!("OtterRR-v{v}.zip"),
            _ => format!("RedOtter-dlssnr-win64-{v}.zip"), // DLSSNR-AMD's own Win64 asset name
        }
    }
    fn status(&self, root: &Path) -> Status {
        let native = root.join("native");
        let data = native.join(self.folder);
        let active = native.join(self.asi(true));
        let off = native.join(self.asi(false));
        let enabled = present(&active);
        let asi = if enabled { &active } else { &off };
        let installed = enabled || present(&off);
        let record = fs::read(data.join(META))
            .ok()
            .and_then(|b| serde_json::from_slice::<Installed>(&b).ok())
            .filter(|m| valid_version(&m.version));
        let version = if installed {
            hash(asi).ok().and_then(|sha| {
                if self.id == "rr" && sha == self.pinned_asi_sha {
                    return Some(self.pin.to_owned());
                }
                record
                    .filter(|m| m.asi_sha256 == sha && !(self.id == "rr" && m.version == self.pin))
                    .map(|m| m.version)
                    .or_else(|| (sha == self.pinned_asi_sha).then(|| self.pin.to_owned()))
            })
        } else {
            // A missing binary can still be restored at the last recorded version.
            // Download and checksum always come from the selected upstream release.
            record.map(|m| m.version)
        };
        let nr = (self.id == "nr").then(|| nr::scan(root));
        let model = self.model.to_owned();
        let rr = (self.id == "rr").then(|| rr::scan(root));
        let found = if let Some(info) = &rr {
            info.path.as_deref().is_some_and(|p| present(&root.join(p)))
        } else {
            nr.as_ref().map_or_else(
                || {
                    present(&data.join(&model))
                        || present(&native.join(&model))
                        || present(&root.join("dlss").join(&model))
                },
                |info| info.mode == nr::Mode::Ready,
            )
        };
        // Shared DLSS runtimes and the stock OptiScaler INI are present even on
        // clean installations. Only provider-specific files imply a partial copy.
        let ini = format!("{}.ini", self.folder);
        let detected = active.is_file()
            || off.is_file()
            || data.is_dir()
            || (self.id != "sr" && native.join(&ini).is_file());
        let mut missing = Vec::new();
        if detected {
            if !installed {
                missing.push(self.asi(!off.is_file()));
            }
            if self.id != "sr" && !present(&native.join(&ini)) {
                missing.push(ini);
            }
            for sub in ["shaders", "aco", "lang"] {
                if !data
                    .join(sub)
                    .read_dir()
                    .is_ok_and(|mut entries| entries.any(|e| e.is_ok()))
                {
                    missing.push(format!("{}/{sub}/", self.folder));
                }
            }
            if self.id == "rr" && version.as_deref() == Some(self.pin) {
                // The 2.1.3 release includes both AMD kernel sets. A partial
                // manual copy must offer Repair even if a directory exists.
                for (folder, min) in [("shaders", 137), ("shaders-gfx11", 130), ("patches", 7)] {
                    let count = data
                        .join(folder)
                        .read_dir()
                        .into_iter()
                        .flatten()
                        .flatten()
                        .filter(|f| {
                            f.path()
                                .extension()
                                .and_then(|s| s.to_str())
                                .is_some_and(|e| {
                                    if folder == "patches" {
                                        matches!(e, "onrwdiff" | "onrslim1" | "onrv2c1")
                                    } else {
                                        e == "spv"
                                    }
                                })
                                && f.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
                        })
                        .count();
                    let name = format!("{}/{folder}/", self.folder);
                    if count < min && !missing.contains(&name) {
                        missing.push(name);
                    }
                }
            }
            if let Some(info) = &nr {
                let probe = "dlssnr-amd/nr_present_probe.exe";
                if !present(&native.join(probe)) {
                    missing.push(probe.to_owned());
                }
                if matches!(info.mode, nr::Mode::Empty | nr::Mode::Extract)
                    && !present(&native.join(TOOL))
                {
                    missing.push(TOOL.to_owned());
                }
            }
        }
        let assets = installed && missing.is_empty();
        Status {
            id: self.id,
            folder: self.folder,
            pin: self.pin,
            version,
            installed,
            enabled,
            assets,
            missing,
            model,
            found,
            nr,
            rr,
        }
    }
    fn release(&self, r: Release) -> Result<(String, String)> {
        let v = r
            .tag_name
            .strip_prefix('v')
            .filter(|v| valid_version(v))
            .context("Unexpected release tag")?;
        let a = r
            .assets
            .iter()
            .find(|a| a.name == self.asset_name(v))
            .context("No compatible Windows OptiScaler ZIP in this release")?;
        let h = a
            .digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
            .context("Missing GitHub SHA-256")?;
        ensure!(
            h.len() == 64
                && h.bytes().all(|b| b.is_ascii_hexdigit())
                && (v != self.pin || h == self.sha),
            "Invalid or changed release digest"
        );
        Ok((v.to_owned(), h.to_owned()))
    }
    fn github(&self, path: &str) -> Result<(String, String)> {
        let url = format!(
            "https://api.github.com/repos/TheAutomatic/{}/releases/{path}",
            self.repo
        );
        let mut body = Vec::new();
        client()?
            .get(url)
            .send()?
            .error_for_status()?
            .take(2_000_000)
            .read_to_end(&mut body)?;
        self.release(serde_json::from_slice(&body)?)
    }
    pub fn latest(&self) -> Result<String> {
        Ok(self.github("latest")?.0)
    }
    pub fn install(
        &self,
        root: &Path,
        update: Option<&str>,
        progress: impl Fn(u64, Option<u64>),
    ) -> Result<()> {
        let (v, h) = if let Some(expected) = update {
            let release = self.github("latest")?;
            ensure!(
                expected == release.0,
                "Release changed. Check for updates again."
            );
            release
        } else {
            let v = self
                .status(root)
                .version
                .unwrap_or_else(|| self.pin.to_owned());
            if v == self.pin {
                (v, self.sha.to_owned())
            } else {
                self.github(&format!("tags/v{v}"))?
            }
        };
        let url = format!(
            "https://github.com/TheAutomatic/{}/releases/download/v{v}/{}",
            self.repo,
            self.asset_name(&v)
        );
        let mut response = client()?.get(url).send()?.error_for_status()?;
        let total = response.content_length();
        ensure!(total.unwrap_or(0) <= LIMIT, "Plugin download too large");
        let mut tmp = tempfile::NamedTempFile::new()?;
        let mut buf = [0u8; 131072];
        let mut bytes = 0;
        let mut last = 0;
        progress(0, total);
        loop {
            let n = response.read(&mut buf)?;
            if n == 0 {
                break;
            }
            bytes += n as u64;
            ensure!(bytes <= LIMIT, "Plugin download too large");
            tmp.write_all(&buf[..n])?;
            if bytes - last >= 1048576 {
                progress(bytes, total);
                last = bytes;
            }
        }
        tmp.flush()?;
        progress(bytes, total);
        let lang = if self.id == "nr" && !root.join("native/dlssnr-amd/lang/zh-CN.txt").exists() {
            let mut file = tempfile::NamedTempFile::new()?;
            let response=client()?.get("https://github.com/TheAutomatic/DLSSNR-AMD/releases/download/v0.1.2m7/DLSSNR-AMD-lang-CJK-0.1.2-alpha-hotfix.zip").send()?.error_for_status()?;
            io::copy(&mut response.take(16 * 1024 * 1024), &mut file)?;
            Some(file)
        } else {
            None
        };
        self.unpack(root, tmp.path(), &v, &h, lang.as_ref().map(|f| f.path()))
    }

    fn target(&self, name: &str) -> Option<String> {
        if name == self.asi(true)
            || name == format!("{}.asi", self.folder)
            || name == format!("plugins/{}.asi", self.folder)
            || self.id == "nr" && name == "optiscaler/asi/dlssnr-amd.asi"
        {
            return Some(self.asi(true));
        }
        if self.id == "nr" {
            let dst = match name {
                "optiscaler/asi/nr_present_probe.exe" => "nr_present_probe.exe",
                "model-tools/dlssnr_extract_model.exe" => "model-tools/dlssnr_extract_model.exe",
                "optiscaler/asi/DearImGui-LICENSE.txt" => "DearImGui-LICENSE.txt",
                "optiscaler/asi/Inter-LICENSE.txt" => "Inter-LICENSE.txt",
                "LICENSE" | "NOTICE" | "README.txt" => name,
                _ => "",
            };
            if !dst.is_empty() {
                return Some(format!("{}/{dst}", self.folder));
            }
        }
        if self.id == "rr"
            && matches!(
                name,
                "OtterRR/tools/otterrr-cap-check.exe" | "OtterRR/tools/otterrr-cap-check.py"
            )
        {
            return Some(name.to_owned());
        }
        let sub = name.strip_prefix(self.folder)?.strip_prefix('/')?;
        let ext = sub.rsplit_once('.')?.1;
        let ok = if let Some((first, _)) = sub.split_once('/') {
            (matches!(
                first,
                "shaders" | "shaders-gfx11" | "aco" | "lang" | "patches"
            ) || self.id == "nr" && first.starts_with("CC_") && first.contains("_OPTIMIZED"))
                && matches!(
                    ext,
                    "spv"
                        | "osra"
                        | "nrp"
                        | "json"
                        | "msgpack"
                        | "txt"
                        | "ttf"
                        | "onrwdiff"
                        | "onrslim1"
                        | "onrv2c1"
                        | "nra"
                        | "bin"
                        | "iu4"
                )
        } else {
            matches!(ext, "md" | "txt") || sub == "compat.json"
        };
        ok.then(|| name.to_owned())
    }
    fn unpack(
        &self,
        root: &Path,
        archive: &Path,
        v: &str,
        sha: &str,
        lang: Option<&Path>,
    ) -> Result<()> {
        ensure!(hash(archive)? == sha, "Plugin ZIP SHA-256 mismatch");
        let native = checked_native(root)?;
        let off = native.join(self.asi(false)).exists();
        ensure!(
            !(off && native.join(self.asi(true)).exists()),
            "Both active and disabled ASIs exist"
        );
        let stage = tempfile::tempdir_in(&native)?;
        let mut files = HashSet::new();
        let mut total = 0u64;
        let mut zip = ZipArchive::new(File::open(archive)?)?;
        ensure!(zip.len() <= 16000, "Unexpected plugin archive");
        let mut config = None;
        for i in 0..zip.len() {
            let f = zip.by_index(i)?;
            if f.is_dir() {
                continue;
            }
            let is_ini = matches!(
                (self.id, f.name()),
                ("rr", "OtterRR.ini") | ("nr", "ini/dlssnr-amd-optiscaler-renodx.ini")
            );
            if is_ini {
                ensure!(f.size() < 512 * 1024, "Plugin configuration too large");
                let mut text = String::new();
                f.take(512 * 1024).read_to_string(&mut text)?;
                config = Some(defaults(&text));
                continue;
            }
            let Some(mut rel) = self.target(f.name()) else {
                continue;
            };
            ensure!(
                f.enclosed_name().is_some() && safe_name(&rel) && !f.is_symlink(),
                "Unsafe plugin path"
            );
            if off && rel == self.asi(true) {
                rel = self.asi(false)
            }
            ensure!(
                files.insert(rel.to_ascii_lowercase()),
                "Duplicate plugin file"
            );
            ensure!(f.size() <= 128 * 1024 * 1024, "Plugin member too large");
            total += f.size();
            ensure!(total < 768 * 1024 * 1024, "Plugin archive too large");
            let to = stage.path().join(&rel);
            fs::create_dir_all(to.parent().unwrap())?;
            let size = f.size();
            ensure!(
                io::copy(&mut f.take(size + 1), &mut File::create_new(&to)?)? == size,
                "Invalid ZIP entry"
            );
        }
        let data = stage.path().join(self.folder);
        let asi = stage.path().join(self.asi(!off));
        ensure!(
            present(&asi)
                && ["shaders", "aco", "lang"]
                    .iter()
                    .all(|p| data.join(p).is_dir()),
            "Incomplete plugin package"
        );
        if self.id == "nr" {
            if let Some(path) = lang {
                ensure!(
                    hash(path)?
                        == "35f34a39611bfcc32a6cd90caf1c7545f9682889cd2b56864e7c230547661eb9",
                    "CJK ZIP SHA-256 mismatch"
                );
                let mut z = ZipArchive::new(File::open(path)?)?;
                fs::create_dir_all(data.join("lang/fonts"))?;
                for file in [
                    "lang/fonts/Noto-CJK-LICENSE.txt",
                    "lang/fonts/NotoSansCJKsc-Regular.ttf",
                    "lang/zh-CN.txt",
                    "lang/ja.txt",
                    "lang/ko.txt",
                ] {
                    if !data.join(file).exists() && !native.join(self.folder).join(file).exists() {
                        io::copy(
                            &mut z.by_name(file)?,
                            &mut File::create_new(data.join(file))?,
                        )?;
                    }
                }
            }
            ensure!(
                present(&data.join("nr_present_probe.exe")),
                "Missing NR menu support"
            );
            // A newer unapproved extractor must never replace an already approved one.
            if hash(&stage.path().join(TOOL))? != TOOL_SHA {
                ensure!(
                    hash(&native.join(TOOL))? == TOOL_SHA,
                    "The NR extractor changed. Update Tequila before using it."
                );
                fs::remove_file(stage.path().join(TOOL))?;
            }
        }
        if self.id != "sr" {
            let ini = config.context("Plugin INI template missing")?;
            let name = format!("{}.ini", self.folder);
            if !present(&native.join(&name)) {
                let mut initial = ini.clone();
                if self.id == "nr" {
                    let info = nr::scan(root);
                    if info.path.as_ref().is_some_and(|p| {
                        p.parent() == Some(native.join(self.folder).as_path())
                            && p.file_name().is_some_and(|n| {
                                n.to_string_lossy().to_ascii_uppercase().starts_with("CC_")
                            })
                    }) {
                        initial = nr::set_startup(&initial, &info.target);
                    }
                }
                fs::write(stage.path().join(name), initial)?
            }
            if self.id == "nr" && !present(&native.join("dlssnr-amd/dlssnr-amd.default.ini")) {
                fs::write(data.join("dlssnr-amd.default.ini"), &ini)?;
            }
        }
        fs::write(
            data.join(META),
            serde_json::to_vec(&Installed {
                version: v.to_owned(),
                asi_sha256: hash(&asi)?,
            })?,
        )?;
        commit(&native, stage)
    }
    pub fn toggle(&self, root: &Path, on: bool) -> Result<()> {
        let native = checked_native(root)?;
        let from = native.join(self.asi(!on));
        let to = native.join(self.asi(on));
        checked_dir(&native.join("OptiScaler"))?;
        checked_dir(from.parent().unwrap())?;
        check_file(&from)?;
        ensure!(
            from.is_file() && !to.try_exists()?,
            "Refresh the plugin list before changing its state"
        );
        fs::rename(from, to)?;
        Ok(())
    }
    pub fn prepare_nr(
        &self,
        root: &Path,
        action: &str,
        input: Option<&Path>,
        download: impl FnOnce(&Path) -> Result<()>,
    ) -> Result<()> {
        ensure!(
            self.id == "nr" && self.status(root).installed,
            "Install DLSSNR-AMD first"
        );
        nr::prepare(root, action, input, download)
    }
}
fn defaults(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        out.push_str(match line.split_once('=').map(|x| x.0.trim()) {
            Some("MenuKey") => "MenuKey = End",
            // Start new installations with the same off default as the game.
            // Existing dlssnr-amd.ini files are preserved during repair and update.
            Some("NeuralUplift") => "NeuralUplift = 0",
            Some("NRToggleKey") => "NRToggleKey = Ctrl+Shift+N",
            Some("NRScreenshotKey") => "NRScreenshotKey =",
            Some("NRHookPoint") => "NRHookPoint = 0",
            _ => line,
        });
        out.push_str("\r\n");
    }
    out
}
fn safe_name(name: &str) -> bool {
    name.split('/').all(|part| {
        let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        !stem.is_empty()
            && !part.ends_with('.')
            && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            && !(matches!(stem.get(..3), Some("COM" | "LPT"))
                && stem.len() == 4
                && stem.ends_with(|c: char| c.is_ascii_digit()))
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
    })
}
fn linked(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    m.is_symlink()
}
fn checked_dir(path: &Path) -> Result<()> {
    if !path.try_exists()? {
        fs::create_dir(path)?
    }
    let m = path.symlink_metadata()?;
    ensure!(
        m.is_dir() && !linked(&m),
        "Expected a regular directory: {}",
        path.display()
    );
    Ok(())
}
fn checked_native(root: &Path) -> Result<PathBuf> {
    let native = root.join("native");
    checked_dir(&native)?;
    Ok(native)
}
fn check_file(file: &Path) -> Result<()> {
    match file.symlink_metadata() {
        Ok(m) => ensure!(
            m.is_file() && !linked(&m),
            "Not a regular file: {}",
            file.display()
        ),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    Ok(())
}
// Only overwrite individual files owned by this provider. Keep models, INIs,
// additional languages, custom presets and all other providers in place.
fn plan(src: &Path, dst: &Path, ops: &mut Vec<(PathBuf, PathBuf)>) -> Result<()> {
    for entry in src.read_dir()? {
        let entry = entry?;
        let to = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            checked_dir(&to)?;
            plan(&entry.path(), &to, ops)?;
        } else {
            check_file(&to)?;
            ops.push((entry.path(), to));
        }
    }
    Ok(())
}
fn commit(native: &Path, stage: TempDir) -> Result<()> {
    let mut ops = Vec::new();
    plan(stage.path(), native, &mut ops)?;
    let backup = tempfile::tempdir_in(native)?;
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let result = (|| -> Result<()> {
        for (src, to) in ops {
            let old = if to.try_exists()? {
                let saved = backup.path().join(done.len().to_string());
                fs::rename(&to, &saved)?;
                Some(saved)
            } else {
                None
            };
            done.push((to.clone(), old));
            fs::rename(src, &to).with_context(|| format!("Installing {}", to.display()))?;
        }
        Ok(())
    })();
    if let Err(e) = result {
        let mut failed = false;
        for (to, old) in done.into_iter().rev() {
            if to.exists() && fs::remove_file(&to).is_err() {
                failed = true;
            }
            if let Some(old) = old {
                if fs::rename(old, to).is_err() {
                    failed = true;
                }
            }
        }
        if failed {
            bail!(
                "{e:#}. Restore incomplete, backups saved in {}",
                backup.keep().display()
            )
        }
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_copy_does_not_need_an_asi_or_a_marker() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let native = root.join("native");
        fs::create_dir_all(native.join("OptiScaler/plugins"))?;
        fs::create_dir(root.join("dlss"))?;
        for name in ["nvngx_dlss.dll", "nvngx_dlssd.dll", "nvngx_dlssnr.dll"] {
            fs::write(root.join("dlss").join(name), "shared")?;
        }
        fs::write(
            native.join("OptiScaler.saved.ini"),
            "[Plugin.opensr-amd]\nEnabled=true",
        )?;
        for p in &PLUGINS {
            let clean = p.status(root);
            assert!(!clean.installed && clean.missing.is_empty());
            let data = native.join(p.folder);
            if p.id != "sr" {
                let ini = native.join(format!("{}.ini", p.folder));
                fs::write(&ini, "[User]\nkeep=true")?;
                assert!(p.status(root).missing.contains(&p.asi(true)));
                fs::remove_file(ini)?;
            }
            fs::create_dir(&data)?;
            fs::write(data.join(p.model), "model")?;
            let partial = p.status(root);
            assert!(!partial.installed && !partial.enabled && partial.found);
            assert!(partial.missing.contains(&p.asi(true)));
            if p.id != "sr" {
                assert!(partial.missing.contains(&format!("{}.ini", p.folder)));
            }
            fs::write(native.join(p.asi(false)), "disabled")?;
            let off = p.status(root);
            assert!(off.installed && !off.enabled && !off.missing.contains(&p.asi(true)));
        }
        Ok(())
    }

    #[test]
    fn independent_assets_only() {
        assert!(lookup("dxgi").is_err());
        for p in &PLUGINS {
            for s in [
                "standalone/dxgi.dll",
                "OptiScaler.dll",
                "install.ps1",
                "OptiScaler.ini",
                "dxvk/x86/dxgi.dll",
                "OptiScaler/plugins/unknown.asi",
            ] {
                assert!(p.target(s).is_none());
            }
            assert!(p.target(&format!("{}/{}", p.folder, p.model)).is_none());
            assert_eq!(p.target(&p.asi(true)), Some(p.asi(true)));
            let r = Release {
                tag_name: format!("v{}", p.pin),
                assets: vec![Asset {
                    name: p.asset_name(p.pin),
                    digest: Some(format!("sha256:{}", p.sha)),
                }],
            };
            assert_eq!(p.release(r).unwrap(), (p.pin.to_owned(), p.sha.to_owned()));
        }
        for s in [
            "dir/../x",
            "/x",
            "x//y",
            "a\\b",
            "a:b",
            "a/NUL.txt",
            "a/LPT1",
            "x/dir.",
        ] {
            assert!(!safe_name(s));
        }
        for s in ["v1/2", "1#2", "..", "cmd", "1..2"] {
            assert!(!valid_version(s));
        }
    }

    #[test]
    fn conflicting_file_does_not_replace_working_files() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let stage = tempfile::tempdir_in(dir).unwrap();
        fs::write(dir.join("old"), "keep").unwrap();
        fs::write(stage.path().join("old"), "replace").unwrap();
        fs::create_dir(dir.join("conflict")).unwrap();
        fs::write(stage.path().join("conflict"), "bad").unwrap();
        assert!(commit(dir, stage).is_err());
        assert_eq!(fs::read_to_string(dir.join("old")).unwrap(), "keep");
    }

    #[test]
    fn keep_the_provider_language_default() {
        for line in ["Language =", "Language = en", "Language = zh-CN"] {
            assert_eq!(defaults(line).trim_end(), line);
        }
    }

    // No network during tests. Set the folder to the three official release
    // archives and the DLSSNR CJK archive to exercise the real deployment.
    #[test]
    #[ignore = "requires unmodified official plugin release ZIPs"]
    fn upstream_archives() -> Result<()> {
        let archives = PathBuf::from(std::env::var_os("TEQUILA_PLUGIN_TEST_ZIPS").unwrap());
        let test = tempfile::tempdir()?;
        let root = test.path();
        let native = root.join("native");
        fs::create_dir(&native)?;
        fs::write(native.join("dxgi.dll"), "managed")?;
        fs::write(native.join("OptiScaler.ini"), "[Menu]\nShortcutKey=0x2D")?;
        for p in &PLUGINS {
            let zip = archives.join(p.asset_name(p.pin));
            let lang = archives.join("DLSSNR-AMD-lang-CJK-0.1.2-alpha-hotfix.zip");
            let lang = (p.id == "nr").then_some(lang.as_path());
            assert!(!p.status(root).installed);
            assert!(p.unpack(root, &zip, p.pin, "bad", lang).is_err());
            assert!(!p.status(root).installed);
            // A player brought over only the data folder, with no plugin binary.
            let data = native.join(p.folder);
            fs::create_dir_all(data.join("lang"))?;
            fs::write(data.join("lang/custom.txt"), "my copy")?;
            assert!(p.status(root).missing.contains(&p.asi(true)));
            p.unpack(root, &zip, p.pin, p.sha, lang)?;
            let s = p.status(root);
            assert!(s.enabled && s.assets && !s.found);
            assert!(s.missing.is_empty(), "{:?}", s.missing);
            assert_eq!(fs::read_to_string(data.join("lang/custom.txt"))?, "my copy");
            assert_eq!(s.version.as_deref(), Some(p.pin));
            fs::remove_file(data.join(META))?;
            assert_eq!(p.status(root).version.as_deref(), Some(p.pin));
            assert!(native.join(p.folder).join("lang/zh-CN.txt").is_file());
            if p.id != "sr" {
                let cfg = native.join(format!("{}.ini", p.folder));
                let text = fs::read_to_string(&cfg)?;
                assert!(text.lines().any(|line| line.trim() == "Language ="));
                if p.id == "nr" {
                    assert!(text.contains("NRHookPoint = 0") && text.contains("MenuKey = End"));
                    assert!(text.contains("NeuralUplift = 0"));
                }
                fs::write(&cfg, "[User]\nkeep=true")?;
            }
            let file = native.join(p.folder).join(p.model);
            fs::write(&file, "private model")?;
            assert!(p.status(root).found);
            fs::remove_file(native.join(p.asi(true)))?;
            assert_eq!(p.status(root).missing, vec![p.asi(true)]);
            p.unpack(root, &zip, p.pin, p.sha, None)?;
            assert!(p.status(root).enabled && p.status(root).missing.is_empty());
            p.toggle(root, false)?;
            assert!(!p.status(root).enabled && p.status(root).missing.is_empty());
            p.unpack(root, &zip, p.pin, p.sha, None)?;
            assert!(!p.status(root).enabled);
            assert_eq!(fs::read_to_string(&file)?, "private model");
            if p.id != "sr" {
                assert_eq!(
                    fs::read_to_string(native.join(format!("{}.ini", p.folder)))?,
                    "[User]\nkeep=true"
                );
            }
            p.toggle(root, true)?;
        }
        assert!(
            list(root)
                .iter()
                .all(|p| p.enabled && p.installed && p.found && p.assets)
        );
        assert_eq!(fs::read_to_string(native.join("dxgi.dll"))?, "managed");
        assert_eq!(
            fs::read_to_string(native.join("OptiScaler.ini"))?,
            "[Menu]\nShortcutKey=0x2D"
        );
        Ok(())
    }
}
