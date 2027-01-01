//! Local OptiScaler NR weights. Discovery is read-only. Only an explicit action
//! may copy weights or change the startup network. Never install an RTX runtime.
use super::{
    TOOL, TOOL_SHA, check_file, checked_dir, checked_native, commit, hash, linked, present,
};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

#[path = "nr_panel.rs"]
pub(crate) mod panel;

const INI: &str = "dlssnr-amd.ini";
const DATA: &str = "dlssnr-amd";
const DLL: &str = "nvngx_dlssnr.dll";
const SMALL: &str = "CC_SMALL_FP8";
const SILVER: &str = "CC_SILVER_AARDWOLD";
const SMALL_OPT: &str = "CC_SMALL_FP8_OPTIMIZED";
const SILVER_OPT: &str = "CC_SILVER_AARDWOLD_OPTIMIZED";
const NETWORKS: [&str; 4] = [SMALL, SILVER, SMALL_OPT, SILVER_OPT];
const DLL_3109: &str = "2bc19bc09a7b89dd44f73e2ac0108fcc586e2154bdd0830f242f4f040e28789f";
const DLL_3108: &str = "e16bcf15e16e13f527491cdf7845b2fe6521a738d8f7c9c721866a8496e1fc8e";

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Mode {
    Ready,
    Local,
    Extract,
    Auxiliary,
    Empty,
}

#[derive(Debug, Serialize)]
pub(super) struct Info {
    pub mode: Mode,
    pub selected: String,
    pub target: String,
    pub files: Vec<String>,
    pub dll: Option<PathBuf>,
    pub path: Option<PathBuf>,
    pub panel: Option<panel::Panel>,
}

#[path = "../../../shared/dlssnr_ini.rs"]
mod common;
use common::section;
fn layer(name: &str) -> Option<u32> {
    name.strip_prefix("layer")?.parse().ok().filter(|n| *n > 0)
}
fn first_layer(ini: &str) -> Option<u32> {
    ini.lines()
        .filter_map(section)
        .filter_map(|s| layer(&s))
        .min()
}
pub(super) fn startup(ini: &str) -> String {
    let first = first_layer(ini);
    let mut current = String::new();
    let (mut default, mut start) = (None, None);
    for line in ini.lines() {
        if let Some(s) = section(line) {
            current = s;
            continue;
        }
        let Some((key, value)) = line.split([';', '#']).next().unwrap_or("").split_once('=') else {
            continue;
        };
        let value = value.trim().to_ascii_uppercase();
        if !NETWORKS.contains(&value.as_str()) {
            continue;
        }
        if current == "network" && key.trim().eq_ignore_ascii_case("model") {
            default = Some(value)
        } else if first.is_some()
            && layer(&current) == first
            && key.trim().eq_ignore_ascii_case("network")
        {
            start = Some(value)
        }
    }
    start.or(default).unwrap_or_else(|| SMALL.to_owned())
}

// Match RedOtter: update the global network and the first layer only. Preserve
// comments, line endings, other layers and all the player's unrelated settings.
pub(super) fn set_startup(ini: &str, name: &str) -> String {
    let eol = if ini.contains("\r\n") || ini.is_empty() {
        "\r\n"
    } else {
        "\n"
    };
    let first = first_layer(ini);
    let mut out = String::new();
    let mut key = None;
    let mut written = false;
    let mut network = false;
    let add = |out: &mut String, key: &str| {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str(eol);
        }
        out.push_str(&format!("{key} = {name}{eol}"));
    };
    for line in ini.split_inclusive('\n') {
        if let Some(s) = section(line) {
            if let Some(k) = key
                && !written
            {
                add(&mut out, k)
            }
            key = if s == "network" {
                network = true;
                Some("Model")
            } else if first.is_some() && layer(&s) == first {
                Some("Network")
            } else {
                None
            };
            written = false;
        } else if let Some(k) = key
            && let Some((field, rest)) = line.split_once('=')
            && field.trim().eq_ignore_ascii_case(k)
        {
            let end = rest.find([';', '#', '\r', '\n']).unwrap_or(rest.len());
            let value = &rest[..end];
            let offset = value.len() - value.trim_start().len();
            out.push_str(&line[..field.len() + 1 + offset]);
            out.push_str(name);
            out.push_str(&rest[value.trim_end().len().max(offset)..]);
            written = true;
            continue;
        }
        out.push_str(line);
    }
    if let Some(k) = key
        && !written
    {
        add(&mut out, k)
    }
    if !network {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str(eol)
        }
        out.push_str("[Network]");
        out.push_str(eol);
        add(&mut out, "Model");
    }
    out
}

fn dirs(root: &Path) -> Vec<PathBuf> {
    let native = root.join("native");
    let mut dirs = vec![
        native.join(DATA),
        root.join(DATA),
        native.join("OptiScaler/plugins/dlssnr-amd"),
        root.join("components/dlssnr/dlssnr-amd"),
        native.clone(),
        root.to_owned(),
        root.join("dlss"),
        native.join("OptiScaler/streamline"),
        root.join("OptiScaler/streamline"),
        root.join("streamline"),
    ];
    #[cfg(all(windows, not(test)))]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let base = PathBuf::from(local).join("DLSSNR-AMD");
        for app in fs::read_dir(base.join("apps"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                e.path()
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_dir() && !linked(&m))
            })
            .take(24)
        {
            dirs.push(app.path().join(DATA));
            dirs.push(app.path());
        }
        for d in [base.join("models"), base.join(DATA), base] {
            dirs.push(d.join(DATA));
            dirs.push(d);
        }
    }
    dirs.retain(|p| {
        p.symlink_metadata()
            .is_ok_and(|m| m.is_dir() && !linked(&m))
    });
    dirs
}
fn network(file: &str) -> Option<&'static str> {
    match file.to_ascii_uppercase().as_str() {
        "CC_SMALL_FP8.BIN" | "DLSSNR-SMALL.BIN" => Some(SMALL),
        "CC_SILVER_AARDWOLD.BIN" | "DLSSNR.BIN" => Some(SILVER),
        "CC_SMALL_FP8_OPTIMIZED.BIN" | "CC_SMALL_FP8_OPTIMIZED_RDNA4.BIN" => Some(SMALL_OPT),
        "CC_SILVER_AARDWOLD_OPTIMIZED.BIN" | "CC_SILVER_AARDWOLD_OPTIMIZED_RDNA4.BIN" => {
            Some(SILVER_OPT)
        }
        _ => None,
    }
}
fn dest_name(file: &str, net: &str) -> String {
    if file.to_ascii_uppercase().ends_with("_RDNA4.BIN") {
        format!("{net}_RDNA4.bin")
    } else {
        format!("{net}.bin")
    }
}
fn config(native: &Path) -> Result<String> {
    let file = native.join(INI);
    if !file.try_exists()? {
        return Ok(String::new());
    }
    check_file(&file)?;
    ensure!(
        file.metadata()?.len() < 2 * 1024 * 1024,
        "NR INI is too large"
    );
    fs::read_to_string(&file).context("Reading dlssnr-amd.ini")
}
pub(super) fn scan(root: &Path) -> Info {
    let native = root.join("native");
    let data = native.join(DATA);
    let ini = config(&native).unwrap_or_default();
    let selected = startup(&ini);
    let panel = (!ini.trim().is_empty() && !ini.contains('\0')).then(|| panel::parse(&ini));
    let mut files = Vec::new();
    let mut candidates = Vec::new();
    let mut dll = None;
    for dir in dirs(root) {
        if dll.is_none() && present(&dir.join(DLL)) {
            dll = Some(dir.join(DLL))
        }
        // Never count auxiliary INT4 shards or the thousands of shader .bin
        // files nested inside the plugin resources as a primary network.
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let upper = name.to_ascii_uppercase();
            if !upper.ends_with(".BIN")
                || !(upper.starts_with("CC_") || upper.starts_with("DLSSNR"))
            {
                continue;
            }
            if !entry.file_type().is_ok_and(|t| t.is_file()) || !present(&entry.path()) {
                continue;
            }
            if !files.contains(&name) {
                files.push(name.clone())
            }
            let Some(net) = network(&name) else { continue };
            if net == SILVER_OPT && !present(&data.join("CC_SILVER_AARDWOLD.bin")) {
                continue;
            }
            let installed = dir == data && name.eq_ignore_ascii_case(&dest_name(&name, net));
            let rank = NETWORKS.iter().position(|s| *s == net).unwrap();
            candidates.push((
                (
                    net != selected,
                    !installed,
                    rank,
                    !upper.ends_with("_RDNA4.BIN"),
                ),
                net,
                entry.path(),
                installed,
            ));
        }
    }
    files.sort();
    candidates.sort_by_key(|c| c.0);
    let (mode, target, path) =
        if let Some((_, net, path, installed)) = candidates.into_iter().next() {
            let ready = installed && net == selected;
            (
                if ready { Mode::Ready } else { Mode::Local },
                net.to_owned(),
                Some(path),
            )
        } else {
            let mode = if dll.is_some() {
                Mode::Extract
            } else if files.is_empty() {
                Mode::Empty
            } else {
                Mode::Auxiliary
            };
            (mode, String::new(), None)
        };
    Info {
        mode,
        selected,
        target,
        files,
        dll,
        path,
        panel,
    }
}

fn stage_weight(stage: &Path, native: &Path, from: &Path, name: &str) -> Result<()> {
    let to = native.join(DATA).join(name);
    check_file(&to)?;
    if present(&to) {
        return Ok(());
    }
    check_file(from)?;
    let input = File::open(from)?;
    let size = input.metadata()?.len();
    ensure!(
        size > 0 && size <= 512 * 1024 * 1024,
        "Invalid NR model size"
    );
    let mut file = File::create_new(stage.join(DATA).join(name))?;
    ensure!(
        io::copy(&mut input.take(size), &mut file)? == size,
        "Incomplete NR model copy"
    );
    Ok(())
}

fn apply(root: &Path, sources: &[(PathBuf, String)], target: &str) -> Result<()> {
    ensure!(NETWORKS.contains(&target), "Unsupported NR network");
    let native = checked_native(root)?;
    checked_dir(&native.join(DATA))?;
    let stage = tempfile::tempdir_in(&native)?;
    fs::create_dir(stage.path().join(DATA))?;
    for (path, name) in sources {
        stage_weight(stage.path(), &native, path, name)?;
    }
    let ini = config(&native)?;
    if startup(&ini) != target || ini.is_empty() {
        let next = set_startup(&ini, target);
        ensure!(
            startup(&next) == target,
            "Unable to select the NR startup network"
        );
        fs::write(stage.path().join(INI), next)?;
    }
    commit(&native, stage)?;
    let after = scan(root);
    ensure!(
        after.mode == Mode::Ready && after.selected == target,
        "The configured NR model is still unavailable. Check the model folder and INI."
    );
    Ok(())
}

// Some archives include a second DLL for a different backend. Only a known
// original may be passed to the extractor. Never unpack other ZIP members.
fn dll_version(file: &Path) -> Option<&'static str> {
    match hash(file).ok()?.as_str() {
        DLL_3109 => Some(DLL_3109),
        DLL_3108 => Some(DLL_3108),
        _ => None,
    }
}
fn import_zip(zip: &Path, dest: &Path) -> Result<()> {
    let mut archive =
        zip::ZipArchive::new(File::open(zip)?).context("Cannot open the NR archive")?;
    ensure!(archive.len() <= 16000, "Unexpected NR archive");
    let mut count = 0;
    for i in 0..archive.len() {
        let file = archive.by_index(i)?;
        if !file
            .name()
            .rsplit(['/', '\\'])
            .next()
            .is_some_and(|n| n.eq_ignore_ascii_case(DLL))
            || file.is_symlink()
            || file.size() > super::LIMIT
        {
            continue;
        }
        count += 1;
        ensure!(count <= 4, "Unexpected NR archive");
        let mut out = File::create(dest)?;
        ensure!(
            io::copy(&mut file.take(super::LIMIT + 1), &mut out)? <= super::LIMIT,
            "Unexpected NR archive"
        );
        drop(out);
        if dll_version(dest).is_some() {
            return Ok(());
        }
    }
    bail!("No supported original NR DLL in this ZIP")
}
const BAD_DLL: &str = "Select an original nvngx_dlssnr.dll (310.9.16 or 310.8.0)";
const BAD_TOOL: &str = "Unexpected NR model tool. Repair DLSSNR-AMD.";
const BAD_MODEL: &str = "Choose a supported NR model BIN";
pub(super) fn prepare(
    root: &Path,
    action: &str,
    input: Option<&Path>,
    download: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let info = scan(root);
    let dir = tempfile::tempdir()?;
    let incoming = dir.path().join(DLL);
    let local = match action {
        "model" => match info.mode {
            Mode::Ready => return Ok(()),
            Mode::Local => info.path.context(BAD_MODEL)?,
            Mode::Extract => dirs(root)
                .into_iter()
                .map(|p| p.join(DLL))
                .find(|p| present(p) && check_file(p).is_ok() && dll_version(p).is_some())
                .context(BAD_DLL)?,
            _ => bail!("No local NR model or DLL found. Select a local file."),
        },
        "nr-import" => input.context(BAD_MODEL)?.to_owned(),
        "nr-download" => {
            ensure!(
                info.mode == Mode::Empty,
                "Local NR files detected. Refresh and use the local files."
            );
            incoming.clone()
        }
        _ => bail!("Unknown plugin operation"),
    };
    check_file(&local)?;
    let name = local
        .file_name()
        .and_then(|n| n.to_str())
        .context(BAD_MODEL)?;
    let dll = match local
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "bin" => {
            let target = network(name).context(BAD_MODEL)?;
            ensure!(
                target != SILVER_OPT
                    || present(&root.join("native/dlssnr-amd/CC_SILVER_AARDWOLD.bin")),
                "Import CC_SILVER_AARDWOLD.bin before its optimized model."
            );
            let dest = dest_name(name, target);
            return apply(root, &[(local, dest)], target);
        }
        "zip" => {
            import_zip(&local, &incoming)?;
            incoming
        }
        "dll" => local,
        _ => bail!(BAD_MODEL),
    };
    let tool = dir.path().join("dlssnr_extract_model.exe");
    let installed = root.join("native").join(TOOL);
    check_file(&installed)?;
    fs::copy(installed, &tool).context(BAD_TOOL)?;
    ensure!(hash(&tool)? == TOOL_SHA, BAD_TOOL);
    if action == "nr-download" {
        download(&dll)?;
    }
    let version = dll_version(&dll).context(BAD_DLL)?;
    let out = dir.path().join("model");
    fs::create_dir(&out)?;
    let mut cmd = std::process::Command::new(tool);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    ensure!(
        cmd.current_dir(dir.path())
            .arg(dll.canonicalize()?)
            .arg(&out)
            .status()?
            .success(),
        "NR model preparation failed"
    );
    let mut files = Vec::new();
    for (net, digest) in [
        (
            SILVER,
            "2b41c888cf4155b8958c665ba64018ab0bd25c85fc71a2b6db86d0d04d1f7fbd",
        ),
        (
            SMALL,
            "7e966e2639dbec6596aa0bac3b8761137d2c40ca8cb4aca30df7ca10043c6e33",
        ),
    ] {
        if net == SMALL && version == DLL_3108 {
            continue;
        }
        let name = format!("{net}.bin");
        let path = out.join(&name);
        ensure!(
            hash(&path).is_ok_and(|s| s == digest),
            "Extracted NR model verification failed"
        );
        files.push((path, name));
    }
    let target = if info.selected == SILVER_OPT
        && [
            "CC_SILVER_AARDWOLD_OPTIMIZED.bin",
            "CC_SILVER_AARDWOLD_OPTIMIZED_RDNA4.bin",
        ]
        .iter()
        .any(|n| present(&root.join("native").join(DATA).join(n)))
    {
        SILVER_OPT
    } else if version == DLL_3108 || info.selected.starts_with(SILVER) {
        SILVER
    } else {
        SMALL
    };
    apply(root, &files, target)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn offline(_: &Path) -> Result<()> {
        panic!("local NR operations must not download anything")
    }

    #[test]
    fn already_installed_rdna4_model_wins_over_rtx_dll() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let native = root.join("native");
        fs::create_dir_all(native.join(DATA))?;
        fs::create_dir_all(native.join("OptiScaler/plugins"))?;
        fs::write(
            native.join("OptiScaler/plugins/dlssnr-amd.asi"),
            "installed",
        )?;
        let ini = "\u{feff}[Network]\r\nModel=CC_SILVER_AARDWOLD\r\n[Layer3]\r\nNetwork=CC_SILVER_AARDWOLD\r\n[Layer1]\r\nNetwork=CC_SMALL_FP8_OPTIMIZED ; saved\r\n";
        fs::write(native.join(INI), ini)?;
        fs::write(
            native.join(DATA).join("CC_SMALL_FP8_OPTIMIZED_RDNA4.bin"),
            "mine",
        )?;
        fs::create_dir(root.join("dlss"))?;
        let rtx = root.join("dlss").join(DLL);
        fs::write(&rtx, "unrelated RTX file")?;
        let plugin = super::super::lookup("nr")?;
        assert!(plugin.runtime.is_none());
        let status = plugin.status(root);
        assert!(status.found && !status.missing.iter().any(|s| s == TOOL));
        assert_eq!(status.nr.unwrap().selected, SMALL_OPT);
        plugin.prepare_nr(root, "model", None, offline)?;
        assert!(
            plugin
                .prepare_nr(root, "nr-download", None, offline)
                .is_err()
        );
        assert_eq!(fs::read_to_string(native.join(INI))?, ini);
        assert_eq!(fs::read_to_string(rtx)?, "unrelated RTX file");
        Ok(())
    }

    #[test]
    fn local_fallback_only_changes_startup_after_confirmation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let native = root.join("native");
        fs::create_dir_all(native.join(DATA))?;
        let ini = "[User]\r\nModel=custom\r\n[Network]\r\nModel = CC_SMALL_FP8 ; keep\r\n[Layer2]\r\nNetwork=CC_SMALL_FP8\r\n[Layer1]\r\nNetwork=CC_SMALL_FP8_OPTIMIZED\r\n[NRControl]\r\nMenuKey=F7";
        fs::write(native.join(INI), ini)?;
        fs::write(native.join(DATA).join("CC_SILVER_AARDWOLD.bin"), "local")?;
        let info = scan(root);
        assert_eq!(info.mode, Mode::Local);
        assert_eq!(info.selected, SMALL_OPT);
        assert_eq!(info.target, SILVER);
        assert_eq!(fs::read_to_string(native.join(INI))?, ini);
        prepare(root, "model", None, offline)?;
        assert_eq!(scan(root).mode, Mode::Ready);
        assert_eq!(
            fs::read_to_string(native.join(INI))?,
            ini.replace("Model = CC_SMALL_FP8", "Model = CC_SILVER_AARDWOLD")
                .replace(
                    "Network=CC_SMALL_FP8_OPTIMIZED",
                    "Network=CC_SILVER_AARDWOLD"
                )
        );
        assert!(!root.join("dlss").exists());
        Ok(())
    }

    #[test]
    fn imports_legacy_files_and_ignores_shaders_and_empty_bins() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let data = root.join("native").join(DATA);
        fs::create_dir_all(data.join("shaders"))?;
        fs::write(data.join("shaders/CC_SMALL_FP8.bin"), "not a model")?;
        fs::write(data.join("CC_SMALL_FP8.bin"), "")?;
        assert_eq!(scan(root).mode, Mode::Empty);
        fs::write(data.join("CC_SMALL_FP8_OPTIMIZED_INT4.bin"), "shard")?;
        assert_eq!(scan(root).mode, Mode::Auxiliary);
        assert!(prepare(root, "nr-download", None, offline).is_err());
        fs::create_dir(root.join(DATA))?;
        fs::write(root.join(DATA).join("dlssnr-small.bin"), "weights")?;
        assert_eq!(scan(root).mode, Mode::Local);
        prepare(root, "model", None, offline)?;
        assert_eq!(scan(root).mode, Mode::Ready);
        assert_eq!(
            fs::read_to_string(data.join("CC_SMALL_FP8.bin"))?,
            "weights"
        );
        assert_eq!(
            fs::read_to_string(root.join(DATA).join("dlssnr-small.bin"))?,
            "weights"
        );
        Ok(())
    }
    #[test]
    fn invalid_local_dll_never_triggers_an_rtx_install() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        fs::create_dir_all(root.join("native").join(DATA))?;
        for dir in [
            root.to_owned(),
            root.join("native"),
            root.join("native").join(DATA),
            root.join("dlss"),
            root.join("OptiScaler/streamline"),
        ] {
            fs::create_dir_all(&dir)?;
            let file = dir.join(DLL);
            fs::write(&file, "unsupported")?;
            assert_eq!(scan(root).mode, Mode::Extract);
            assert_eq!(
                prepare(root, "model", None, offline)
                    .unwrap_err()
                    .to_string(),
                BAD_DLL
            );
            assert!(prepare(root, "nr-download", None, offline).is_err());
            assert_eq!(fs::read_to_string(&file)?, "unsupported");
            fs::remove_file(file)?;
        }
        assert!(prepare(root, "model", None, offline).is_err());
        Ok(())
    }
    #[test]
    fn explicit_import_keeps_existing_files_and_requires_silver_base() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("install");
        fs::create_dir(&root)?;
        let opt = temp.path().join("CC_SILVER_AARDWOLD_OPTIMIZED_RDNA4.bin");
        let base = temp.path().join("CC_SILVER_AARDWOLD.bin");
        fs::write(&opt, "optimized")?;
        fs::write(&base, "silver")?;
        assert!(prepare(&root, "nr-import", Some(&opt), offline).is_err());
        prepare(&root, "nr-import", Some(&base), offline)?;
        fs::write(&base, "replacement")?;
        prepare(&root, "nr-import", Some(&base), offline)?;
        assert_eq!(
            fs::read_to_string(root.join("native/dlssnr-amd/CC_SILVER_AARDWOLD.bin"))?,
            "silver"
        );
        prepare(&root, "nr-import", Some(&opt), offline)?;
        let info = scan(&root);
        assert_eq!(info.mode, Mode::Ready);
        assert_eq!(info.selected, SILVER_OPT);
        assert!(!root.join("dlss").exists());
        Ok(())
    }
}
