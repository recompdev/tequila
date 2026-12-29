use std::{
    env, fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::{bindings, config::Config, pcsetup::{GameFolder, game_folder}};

const DEFAULT_TITLE: &str = "7952987A";

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VkImportOptions {
    pub saves: bool,
    pub settings: bool,
    pub bindings: bool,
    pub launcher_options: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VkProfilePreview {
    pub found: bool,
    pub auto_detected: bool,
    pub source_dir: PathBuf,
    pub data_dir: PathBuf,
    pub same_as_current: bool,
    pub save_slots: usize,
    pub save_files: usize,
    pub save_bytes: u64,
    pub has_settings_ini: bool,
    pub has_bindings_ini: bool,
    pub bindings_path: Option<PathBuf>,
    pub has_launcher_config: bool,
    pub detected_game_dir: Option<String>,
    pub detected_cache_dir: Option<String>,
    pub detected_options_summary: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VkImportReport {
    pub files_copied: u64,
    pub backup_path: PathBuf,
    pub imported_sections: Vec<String>,
    pub config: Config,
}

/// Default `%APPDATA%\app.skuza.vodka` profile folder (or `F:\UserData\vodka-launcher` if present).
pub fn default_vk_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(appdata) = env::var_os("APPDATA").map(PathBuf::from) {
        candidates.push(appdata.join("app.skuza.vodka"));
    }
    candidates.push(PathBuf::from("F:/UserData/vodka-launcher"));
    if let Some(found) = candidates.iter().find(|p| p.is_dir()) {
        return Some(found.clone());
    }
    candidates.into_iter().next()
}

fn canonical_or_owned(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

/// Resolves the VK profile root and its `data` folder from either a profile root
/// (containing `launcher-config.json` / `data\`) or a direct `data\` folder.
fn resolve_vk_layout(input: &Path) -> (PathBuf, PathBuf, Option<Config>) {
    let cfg_path = input.join("launcher-config.json");
    let loaded_cfg = fs::read(&cfg_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Config>(&bytes).ok());

    let data_dir = if let Some(ref cfg) = loaded_cfg {
        if !cfg.paths.data_dir.as_os_str().is_empty() && cfg.paths.data_dir.is_dir() {
            cfg.paths.data_dir.clone()
        } else {
            input.join("data")
        }
    } else if input.join("data").is_dir() {
        input.join("data")
    } else if input.join(DEFAULT_TITLE).is_dir() {
        input.to_owned()
    } else {
        input.join("data")
    };

    (input.to_owned(), data_dir, loaded_cfg)
}

fn title_dirs(data_dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    if let Ok(entries) = fs::read_dir(data_dir) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.starts_with("backup-") && !name.starts_with("saves-backup-") {
                    names.push(name);
                }
            }
        }
    }
    if names.is_empty() && data_dir.join(DEFAULT_TITLE).is_dir() {
        names.push(DEFAULT_TITLE.to_owned());
    }
    names.sort();
    names
}

fn count_tree_stats(dir: &Path) -> (usize, usize, u64) {
    let mut slots = 0usize;
    let mut files = 0usize;
    let mut bytes = 0u64;
    let Ok(entries) = fs::read_dir(dir) else {
        return (0, 0, 0);
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("SARC") {
            slots += 1;
        }
        let path = entry.path();
        if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
            let (s, f, b) = count_tree_stats(&path);
            slots += s;
            files += f;
            bytes += b;
        } else if let Ok(meta) = entry.metadata() {
            files += 1;
            bytes += meta.len();
        }
    }
    (slots, files, bytes)
}

fn locate_bindings_ini(
    source_dir: &Path,
    data_dir: &Path,
    vk_cfg: Option<&Config>,
) -> Option<PathBuf> {
    if let Some(cfg) = vk_cfg {
        if !cfg.paths.bindings.as_os_str().is_empty() && cfg.paths.bindings.is_file() {
            return Some(cfg.paths.bindings.clone());
        }
        if !cfg.paths.game_dir.as_os_str().is_empty() {
            let in_game = cfg.paths.game_dir.join("bindings.ini");
            if in_game.is_file() {
                return Some(in_game);
            }
        }
    }
    for candidate in [source_dir.join("bindings.ini"), data_dir.join("bindings.ini")] {
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn summarize_launch_options(cfg: &Config) -> String {
    let l = &cfg.launch;
    let mut parts = Vec::new();
    parts.push(if l.console == "series-x" {
        "Series X".to_owned()
    } else {
        "Series S".to_owned()
    });
    if l.resolution != "default" && !l.resolution.is_empty() {
        parts.push(l.resolution.clone());
    }
    if l.ultrawide {
        parts.push("Ultrawide".to_owned());
    }
    if let Some(mb) = l.mip_bias {
        parts.push(format!("Mip Bias {mb:.1}"));
    }
    if let Some(km) = l.kept_mips_mb {
        parts.push(format!("Mip Cache {km} MB"));
    }
    if let Some(mb) = l.card_budget {
        parts.push(format!("Card VRAM Budget {mb} MB"));
    }
    parts.push(format!("{} workers", l.subrender_workers));
    parts.join(" · ")
}

/// Inspects a VK profile folder (read-only) and returns a preview of everything available to import.
pub fn inspect_vk_profile(
    tequila_base: &Path,
    tequila_data_dir: &Path,
    custom_dir: Option<&Path>,
) -> VkProfilePreview {
    let auto_detected = custom_dir.is_none();
    let candidate = custom_dir
        .map(Path::to_owned)
        .or_else(default_vk_dir)
        .unwrap_or_default();

    if candidate.as_os_str().is_empty() || !candidate.is_dir() {
        return VkProfilePreview {
            found: false,
            auto_detected,
            source_dir: candidate,
            data_dir: PathBuf::new(),
            same_as_current: false,
            save_slots: 0,
            save_files: 0,
            save_bytes: 0,
            has_settings_ini: false,
            has_bindings_ini: false,
            bindings_path: None,
            has_launcher_config: false,
            detected_game_dir: None,
            detected_cache_dir: None,
            detected_options_summary: String::new(),
        };
    }

    let (source_dir, data_dir, vk_cfg) = resolve_vk_layout(&candidate);
    let teq_base_c = canonical_or_owned(tequila_base);
    let teq_data_c = canonical_or_owned(tequila_data_dir);
    let src_c = canonical_or_owned(&source_dir);
    let data_c = canonical_or_owned(&data_dir);
    let same_as_current = src_c == teq_base_c || data_c == teq_data_c;

    let mut save_slots = 0usize;
    let mut save_files = 0usize;
    let mut save_bytes = 0u64;
    let mut has_settings_ini = false;

    for title in title_dirs(&data_dir) {
        let tdir = data_dir.join(&title);
        for sub in ["saves", "storage"] {
            let sub_path = tdir.join(sub);
            if sub_path.is_dir() {
                let (s, f, b) = count_tree_stats(&sub_path);
                save_slots += s;
                save_files += f;
                save_bytes += b;
            }
        }
        if tdir.join("settings.ini").is_file() {
            has_settings_ini = true;
        }
    }

    let bindings_path = locate_bindings_ini(&source_dir, &data_dir, vk_cfg.as_ref());
    let has_bindings_ini = bindings_path.is_some();
    let has_launcher_config = vk_cfg.is_some();
    let detected_game_dir = vk_cfg
        .as_ref()
        .filter(|c| !c.paths.game_dir.as_os_str().is_empty())
        .map(|c| c.paths.game_dir.to_string_lossy().into_owned());
    let detected_cache_dir = vk_cfg
        .as_ref()
        .filter(|c| !c.paths.cache_dir.as_os_str().is_empty())
        .map(|c| c.paths.cache_dir.to_string_lossy().into_owned());
    let detected_options_summary = vk_cfg
        .as_ref()
        .map(summarize_launch_options)
        .unwrap_or_default();

    let found = !same_as_current
        && (save_files > 0 || has_settings_ini || has_bindings_ini || has_launcher_config);

    VkProfilePreview {
        found,
        auto_detected,
        source_dir,
        data_dir,
        same_as_current,
        save_slots,
        save_files,
        save_bytes,
        has_settings_ini,
        has_bindings_ini,
        bindings_path,
        has_launcher_config,
        detected_game_dir,
        detected_cache_dir,
        detected_options_summary,
    }
}

/// A link or junction could pull in files from outside the profile.
fn ensure_not_linked(path: &Path) -> Result<()> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        ensure!(!crate::saves::linked(&meta), "Cannot import linked entry {}", path.display());
    }
    Ok(())
}

fn copy_tree_clean(from: &Path, to: &Path) -> Result<u64> {
    ensure_not_linked(from)?;
    fs::create_dir_all(to)
        .with_context(|| format!("Creating directory {}", to.display()))?;
    let src = fs::canonicalize(from)?;
    let dst = fs::canonicalize(to)?;
    ensure!(!src.starts_with(&dst) && !dst.starts_with(&src), "Source and destination folders overlap");
    let mut copied = 0u64;
    for entry in fs::read_dir(from)
        .with_context(|| format!("Reading directory {}", from.display()))?
    {
        let entry = entry?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with("backup-") || name_str.starts_with("saves-backup-") {
            continue;
        }
        let target = to.join(&name);
        let meta = fs::symlink_metadata(entry.path())?;
        ensure!(!crate::saves::linked(&meta), "Cannot import linked entry {}", entry.path().display());
        if meta.is_dir() {
            copied += copy_tree_clean(&entry.path(), &target)?;
        } else {
            copy_import_file(&entry.path(), &target)?;
            copied += 1;
        }
    }
    Ok(copied)
}

/// The PC's own date and time as a folder's name can hold them, for the backups made before an import: `2026-12-31_23-05-09`.
fn timestamp_slug() -> String {
    #[cfg(windows)]
    {
        // SAFETY: GetLocalTime returns the current local time by copy.
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        local_slug([t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond])
    }
    #[cfg(not(windows))]
    utc_slug()
}

#[cfg(windows)]
fn local_slug([year, month, day, hour, minute, second]: [u16; 6]) -> String {
    format!("{year:04}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}")
}

#[cfg(not(windows))]
fn utc_slug() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // Convert Unix seconds into readable UTC YYYYMMDD-HHMMSS without external crates.
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;
    // Civil date from days since 1970-01-01 (Howard Hinnant algorithm).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}_{hh:02}-{mm:02}-{ss:02}")
}

/// The active bindings may live in the game folder, while an import always
/// installs a private copy in the profile. Preserve both if they differ.
fn backup_bindings(active: &Path, tequila_base: &Path, backup_dir: &Path) -> Result<()> {
    let local = tequila_base.join("bindings.ini");
    if local.is_file() {
        copy_import_file(&local, &backup_dir.join("bindings.ini"))?;
    }
    if active.is_file() && canonical_or_owned(active) != canonical_or_owned(&local) {
        let name = if local.is_file() { "active-bindings.ini" } else { "bindings.ini" };
        copy_import_file(active, &backup_dir.join(name))?;
    }
    Ok(())
}

fn backup_tequila_profile(tequila_base: &Path, current_config: &Config) -> Result<PathBuf> {
    let stamp = timestamp_slug();
    let mut backup_dir = tequila_base.join(format!("backup-before-vk-import-{stamp}"));
    let mut n = 1u32;
    while backup_dir.exists() {
        backup_dir = tequila_base.join(format!("backup-before-vk-import-{stamp}-{n}"));
        n += 1;
    }
    fs::create_dir_all(&backup_dir)
        .with_context(|| format!("Creating backup folder {}", backup_dir.display()))?;

    let cfg_file = tequila_base.join("launcher-config.json");
    if cfg_file.is_file() {
        copy_import_file(&cfg_file, &backup_dir.join("launcher-config.json"))?;
    }

    let existing_bindings = bindings::resolve_path(
        &current_config.paths.bindings,
        &current_config.paths.game_dir,
        tequila_base,
    );
    backup_bindings(&existing_bindings, tequila_base, &backup_dir)?;

    let teq_data = if current_config.paths.data_dir.as_os_str().is_empty() {
        tequila_base.join("data")
    } else {
        current_config.paths.data_dir.clone()
    };
    if teq_data.is_dir() {
        for title in title_dirs(&teq_data) {
            let src_title = teq_data.join(&title);
            let dst_title = backup_dir.join("data").join(&title);
            ensure_not_linked(&src_title)?;
            let settings_file = src_title.join("settings.ini");
            if settings_file.is_file() {
                copy_import_file(&settings_file, &dst_title.join("settings.ini"))?;
            }
            for sub in ["saves", "storage"] {
                let sub_dir = src_title.join(sub);
                if sub_dir.is_dir() {
                    let _ = copy_tree_clean(&sub_dir, &dst_title.join(sub))?;
                }
            }
        }
    }

    Ok(backup_dir)
}

/// Selectively imports data from a VK profile into TEQUILA.
///
/// Guarantees:
/// - **Copy-only**: never writes to, renames, or deletes any file in `source_dir`.
/// - **Automatic backup**: backs up existing TEQUILA profile files into
///   `<tequila_base>/backup-before-vk-import-<timestamp>` before writing anything.
/// - **Identity preserved**: never overwrites TEQUILA's `larpExe` (`tequila.exe`),
///   isolated `dataDir`, `shaderReplace`, or launcher `theme`.
pub fn import_from_vk(
    tequila_base: &Path,
    mut current_config: Config,
    source_dir: &Path,
    options: &VkImportOptions,
) -> Result<VkImportReport> {
    ensure!(
        options.saves || options.settings || options.bindings || options.launcher_options,
        "Select at least one item to import from VK"
    );
    ensure!(
        source_dir.is_dir(),
        "VK folder does not exist: {}",
        source_dir.display()
    );

    let teq_data_dir = if current_config.paths.data_dir.as_os_str().is_empty() {
        tequila_base.join("data")
    } else {
        current_config.paths.data_dir.clone()
    };

    let (resolved_root, vk_data_dir, vk_cfg) = resolve_vk_layout(source_dir);
    let teq_base_c = canonical_or_owned(tequila_base);
    let teq_data_c = canonical_or_owned(&teq_data_dir);
    let src_root_c = canonical_or_owned(&resolved_root);
    let src_data_c = canonical_or_owned(&vk_data_dir);

    ensure!(
        src_root_c != teq_base_c && src_data_c != teq_data_c,
        "The selected folder is already TEQUILA's own profile folder"
    );

    let backup_path = backup_tequila_profile(tequila_base, &current_config)?;

    let mut files_copied = 0u64;
    let mut imported_sections = Vec::new();
    let titles = title_dirs(&vk_data_dir);

    // 1. Game saves (`saves/` + `storage/` under each TitleID)
    if options.saves {
        let mut save_copied = 0u64;
        for title in &titles {
            let src_title = vk_data_dir.join(title);
            let dst_title = teq_data_dir.join(title);
            for sub in ["saves", "storage"] {
                let src_sub = src_title.join(sub);
                if src_sub.is_dir() {
                    save_copied += copy_tree_clean(&src_sub, &dst_title.join(sub))?;
                }
            }
        }
        if save_copied > 0 {
            files_copied += save_copied;
            imported_sections.push(format!("Game saves ({save_copied} files)"));
        }
    }

    // 2. Graphics & game settings (`settings.ini`)
    if options.settings {
        let mut settings_copied = 0u64;
        for title in &titles {
            let src_ini = vk_data_dir.join(title).join("settings.ini");
            if src_ini.is_file() {
                let dst_title = teq_data_dir.join(title);
                fs::create_dir_all(&dst_title)?;
                copy_import_file(&src_ini, &dst_title.join("settings.ini")).with_context(|| {
                    format!("Copying {}", src_ini.display())
                })?;
                settings_copied += 1;
            }
        }
        if settings_copied > 0 {
            files_copied += settings_copied;
            imported_sections.push("Graphics settings (settings.ini)".to_owned());
        }
    }

    // 3. Controls / keybinds (`bindings.ini`) — copied into TEQUILA's own profile folder
    // so TEQUILA never mutates VK's original bindings file.
    if options.bindings
        && let Some(src_bindings) = locate_bindings_ini(&resolved_root, &vk_data_dir, vk_cfg.as_ref())
    {
        fs::create_dir_all(tequila_base)?;
        let dst_bindings = tequila_base.join("bindings.ini");
        if canonical_or_owned(&src_bindings) != canonical_or_owned(&dst_bindings) {
            copy_import_file(&src_bindings, &dst_bindings).with_context(|| {
                format!("Copying {}", src_bindings.display())
            })?;
        }
        current_config.paths.bindings = dst_bindings;
        files_copied += 1;
        imported_sections.push("Controls (bindings.ini)".to_owned());
    }

    // 4. Launcher paths & launch options — strictly preserving TEQUILA's larpExe,
    // isolated dataDir, shaderReplace, and launcher theme!
    if options.launcher_options
        && let Some(vcfg) = vk_cfg
    {
        // (VK's may be one with a copy of the program alone: a folder here that holds all of the game stays then.)
        let whole = |dir: &Path| matches!(game_folder(dir), GameFolder::Whole);
        let theirs = vcfg.paths.game_dir;
        if !theirs.as_os_str().is_empty() && theirs.is_dir() && (whole(&theirs) || !whole(&current_config.paths.game_dir)) {
            current_config.paths.game_dir = theirs;
        }
        // The shader cache stays Tequila's own: adopting VK's cache folder
        // made Tequila write into VK's profile, and clearing one cleared both.
        if current_config.paths.cache_dir.as_os_str().is_empty() {
            current_config.paths.cache_dir = tequila_base.join("cache");
        }

        // Preserve TEQUILA's isolated dataDir (ensure non-empty)
        if current_config.paths.data_dir.as_os_str().is_empty() {
            current_config.paths.data_dir = teq_data_dir.clone();
        }

        // Merge launch options with TEQUILA's safety invariants
        let mut launch = vcfg.launch;
        // (VK's file knows none of these: what Tequila had stays.)
        launch.engine = current_config.launch.engine.clone();
        launch.fg_camera = current_config.launch.fg_camera.clone();
        launch.frame_cap = current_config.launch.frame_cap.clone();
        launch.debug_vars = current_config.launch.debug_vars.clone();
        launch.allow_dev_updates = current_config.launch.allow_dev_updates;
        launch.dev_updates_reviewed = current_config.launch.dev_updates_reviewed;
        // (Nor this mark, without which the next start moves the imported Series S to Series X.)
        launch.console_reviewed = true;
        launch.subrender_workers = launch.subrender_workers.clamp(5, 8);
        if launch.rt != "hardware" {
            launch.rt = "hardware".into();
        }
        launch.drop_idle_card_budget(crate::settings::detected_vram);
        current_config.launch = launch;
        // VODKA can store presets that this launcher cannot select. Repair before save validates them.
        current_config.repair_values();
        // Note: current_config.paths.larp_exe, current_config.paths.shader_replace,
        // current_config.paths.data_dir, current_config.paths.cache_dir and
        // current_config.theme are intentionally untouched!

        imported_sections.push("Game paths & launch options".to_owned());
    }

    if imported_sections.is_empty() {
        bail!("None of the selected items were found in {}", source_dir.display());
    }

    current_config.save(tequila_base)?;

    Ok(VkImportReport {
        files_copied,
        backup_path,
        imported_sections,
        config: current_config,
    })
}

// Adapted from Ememas07/tequila b42fc01 and dc78ab6 (GPL-3.0-or-later).
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TequilaImportOptions {
    pub saves: bool,
    pub mods: bool,
    pub settings: bool,
    pub bindings: bool,
    pub launcher_options: bool,
    #[serde(default)]
    pub shaders: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TequilaInstallPreview {
    pub found: bool,
    pub auto_detected: bool,
    pub source_dir: PathBuf,
    pub install_dir: Option<PathBuf>,
    pub data_dir: PathBuf,
    pub same_data_dir: bool,
    pub same_install_dir: bool,
    pub save_slots: usize,
    pub save_files: usize,
    pub save_bytes: u64,
    pub mod_files: usize,
    pub mod_bytes: u64,
    pub settings_files: usize,
    pub has_bindings_ini: bool,
    pub bindings_path: Option<PathBuf>,
    pub has_launcher_config: bool,
    pub has_compatible_shaders: bool,
    pub shader_files: usize,
    pub shader_bytes: u64,
    pub shader_summary: String,
    pub detected_game_dir: Option<String>,
    pub detected_options_summary: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TequilaImportReport {
    pub files_copied: u64,
    pub backup_path: PathBuf,
    pub imported_sections: Vec<String>,
    pub config: Config,
}

/// Drop-in mod / VISE / plugin host files at a TEQUILA install root that are safe to copy.
/// Core executables and runtime libraries (`tequila.exe`, `tequila-launcher.exe`, `native/`, `D3D12/`, etc.) are never touched.
const TEQUILA_ROOT_MOD_FILES: &[&str] = &[
    "xinput1_4.dll",
    "vise_core.dll",
    "ViceHook.dll",
    "winmm.dll",
    "dinput8.dll",
    "version.dll",
    "vise.ini",
    "ViceHook.ini",
    "PadLights.ini",
];

const TEQUILA_ROOT_MOD_DIRS: &[&str] = &["plugins", "scripts", "packages", "profiles", "ultrawide"];

/// Default previous `%APPDATA%\app.tequila.launcher` profile if present and distinct from `current_base`.
fn default_tequila_dir(current_base: &Path) -> Option<PathBuf> {
    let appdata = env::var_os("APPDATA").map(PathBuf::from)?;
    let candidate = appdata.join("app.tequila.launcher");
    if candidate.is_dir() && canonical_or_owned(&candidate) != canonical_or_owned(current_base) {
        Some(candidate)
    } else {
        None
    }
}

fn is_tequila_install_root(dir: &Path) -> bool {
    dir.join("tequila.exe").is_file()
        || dir.join("tequila-launcher.exe").is_file()
        || dir.join("mods").is_dir()
        || dir.join("native").join("render.pack").is_file()
        || dir.join("tequila-portable.txt").is_file()
}

fn resolve_tequila_layout(input: &Path) -> (PathBuf, Option<PathBuf>, PathBuf, Option<Config>) {
    let cfg_path = input.join("launcher-config.json");
    let loaded_cfg = fs::read(&cfg_path)
        .ok()
        .and_then(|bytes| Config::parse_saved(&bytes).ok());

    let is_install = is_tequila_install_root(input);
    let install_dir = if is_install {
        Some(input.to_owned())
    } else {
        loaded_cfg
            .as_ref()
            .and_then(|c| c.paths.larp_exe.parent())
            .filter(|p| !p.as_os_str().is_empty() && p.is_dir())
            .map(Path::to_owned)
    };

    let data_dir = if let Some(ref cfg) = loaded_cfg
        && !cfg.paths.data_dir.as_os_str().is_empty()
        && cfg.paths.data_dir.is_dir()
    {
        cfg.paths.data_dir.clone()
    } else if input.join("data").is_dir() {
        input.join("data")
    } else if is_install
        && !input.join("tequila-portable.txt").is_file()
        && let Some(appdata_data) = env::var_os("APPDATA")
            .map(|a| PathBuf::from(a).join("app.tequila.launcher").join("data"))
            .filter(|p| p.is_dir())
    {
        appdata_data
    } else if input.join(DEFAULT_TITLE).is_dir() {
        input.to_owned()
    } else {
        input.join("data")
    };

    (input.to_owned(), install_dir, data_dir, loaded_cfg)
}

fn is_settings_file(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ini") || e.eq_ignore_ascii_case("json"))
}

const NATIVE_PACK_TAG: &[u8; 8] = b"HUSTLER2";
const NATIVE_PIPELINE_CACHE_TAG: &[u8; 8] = b"HPCPIPE1";
const NATIVE_PIPELINE_HEAD_LEN: usize = 64;
const NATIVE_PACK_STEP_VERSION: &str = "1";

fn read_exact_head<const N: usize>(path: &Path) -> Option<[u8; N]> {
    use std::io::Read;
    let mut f = fs::File::open(path).ok()?;
    let mut buf = [0u8; N];
    f.read_exact(&mut buf).ok()?;
    Some(buf)
}

/// Checks whether `<native_dir>/render.pack` is whole and compatible with the current game build.
/// Any maker digest is accepted because `making.rs` handles `There::Older` packs incrementally.
fn is_compatible_native_pack(native_dir: &Path) -> Option<(u64, Vec<PathBuf>)> {
    let pack = native_dir.join("render.pack");
    let from = native_dir.join("render.pack.from");
    let head: [u8; 8] = read_exact_head(&pack)?;
    if &head != NATIVE_PACK_TAG {
        return None;
    }
    let len = fs::metadata(&pack).ok()?.len();
    let note = fs::read_to_string(&from).ok()?;
    let first = note.lines().next().unwrap_or_default();
    let parts: Vec<&str> = first.split_whitespace().collect();
    if parts.len() < 4
        || parts[0] != crate::native::BUILD
        || parts[2] != NATIVE_PACK_STEP_VERSION
        || parts[3] != len.to_string()
    {
        return None;
    }
    let mut total_bytes = len + fs::metadata(&from).ok()?.len();
    let mut files = vec![pack, from];
    let pipelines = native_dir.join("render.pipelines");
    if pipelines.is_file()
        && let Ok(meta) = fs::metadata(&pipelines)
        && meta.len() >= 8
        && read_exact_head::<8>(&pipelines).as_ref() == Some(b"VICPSOS1")
    {
        total_bytes = total_bytes.saturating_add(meta.len());
        files.push(pipelines);
        let p_from = native_dir.join("render.pipelines.from");
        if p_from.is_file() {
            total_bytes = total_bytes.saturating_add(fs::metadata(&p_from).ok()?.len());
            files.push(p_from);
        }
    }
    Some((total_bytes, files))
}

/// Reads the PE `TimeDateStamp` + `SizeOfImage` stamp from `<install_dir>/native/D3D12/D3D12Core.dll`
/// matching `native/crates/tequila-pc/src/render/compiled.rs::runtime()`.
fn d3d12_core_stamp(install_dir: &Path) -> Option<[u8; 8]> {
    use std::io::{Read, Seek, SeekFrom};
    let dll = install_dir.join("native").join("D3D12").join("D3D12Core.dll");
    let mut f = fs::File::open(dll).ok()?;
    let mut mz = [0u8; 0x40];
    f.read_exact(&mut mz).ok()?;
    if &mz[..2] != b"MZ" {
        return None;
    }
    let pe = u32::from_le_bytes(mz[0x3c..0x40].try_into().ok()?) as u64;
    let mut hdr = [0u8; 0x54];
    f.seek(SeekFrom::Start(pe)).ok()?;
    f.read_exact(&mut hdr).ok()?;
    if &hdr[..4] != b"PE\0\0" {
        return None;
    }
    let mut stamp = [0u8; 8];
    stamp[..4].copy_from_slice(&hdr[8..12]);
    stamp[4..].copy_from_slice(&hdr[0x50..0x54]);
    Some(stamp)
}

/// Checks whether `<src_cache>/pipelines/pc/{pipelines.bin, pipelines.list}` exist, have identical
/// `HPCPIPE1` 64-byte headers, and match the destination `D3D12Core.dll` stamp when known.
/// Path-specific `ready-*.bin` / `finished-*.bin` markers are never copied.
fn is_compatible_native_pipelines(src_cache: &Path, dst_install: Option<&Path>) -> Option<(u64, PathBuf)> {
    let pc_dir = crate::native::pipelines(src_cache);
    let bin = pc_dir.join("pipelines.bin");
    let list = pc_dir.join("pipelines.list");
    let bin_len = fs::metadata(&bin).ok()?.len();
    let list_len = fs::metadata(&list).ok()?.len();
    if bin_len <= NATIVE_PIPELINE_HEAD_LEN as u64 || list_len <= NATIVE_PIPELINE_HEAD_LEN as u64 {
        return None;
    }
    let bin_head: [u8; NATIVE_PIPELINE_HEAD_LEN] = read_exact_head(&bin)?;
    let list_head: [u8; NATIVE_PIPELINE_HEAD_LEN] = read_exact_head(&list)?;
    if &bin_head[..8] != NATIVE_PIPELINE_CACHE_TAG || bin_head != list_head {
        return None;
    }
    if let Some(inst) = dst_install
        && let Some(stamp) = d3d12_core_stamp(inst)
        && bin_head[32..40] != stamp
    {
        return None;
    }
    Some((bin_len.saturating_add(list_len), pc_dir))
}

// Classic uses 32-byte content keys split into a two-digit bucket and a
// 62-digit file. The runtime validates the key, translator identity and digest.
// `open`: also look into each one. A cache holds hundreds of thousands, and to
// open them takes minutes, so what is only shown goes by names and sizes.
fn compatible_classic_shaders(src_cache: &Path, open: bool) -> (Vec<PathBuf>, u64) {
    let mut files = Vec::new();
    let mut bytes = 0u64;
    let hex = |entry: &fs::DirEntry, n| {
        let name = entry.file_name();
        name.to_str().is_some_and(|s| s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit()))
    };
    let Ok(buckets) = fs::read_dir(src_cache.join("shaders")) else { return (files, bytes) };
    for bucket in buckets.flatten() {
        if !hex(&bucket, 2) || !bucket.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Ok(entries) = fs::read_dir(bucket.path()) else { continue };
        for entry in entries.flatten() {
            if hex(&entry, 62) && entry.file_type().is_ok_and(|t| t.is_file())
                && let Ok(meta) = entry.metadata()
                && meta.len() > 44 && (!open || read_exact_head::<4>(&entry.path()).as_ref() == Some(b"VSH5"))
            {
                bytes += meta.len();
                files.push(PathBuf::from(bucket.file_name()).join(entry.file_name()));
            }
        }
    }
    (files, bytes)
}

fn resolve_tequila_cache_dir(input: &Path, teq_cfg: Option<&Config>) -> PathBuf {
    if let Some(cfg) = teq_cfg
        && !cfg.paths.cache_dir.as_os_str().is_empty()
        && cfg.paths.cache_dir.is_dir()
    {
        return cfg.paths.cache_dir.clone();
    }
    let direct = input.join("cache");
    if direct.is_dir() {
        return direct;
    }
    if is_tequila_install_root(input)
        && !input.join("tequila-portable.txt").is_file()
        && let Some(appdata_cache) = env::var_os("APPDATA")
            .map(|a| PathBuf::from(a).join("app.tequila.launcher").join("cache"))
            .filter(|p| p.is_dir())
    {
        return appdata_cache;
    }
    direct
}

fn format_bytes_short(bytes: u64) -> String {
    const GIB: f64 = (1u64 << 30) as f64;
    const MIB: f64 = (1u64 << 20) as f64;
    if bytes >= (1u64 << 30) {
        format!("{:.1} GB", bytes as f64 / GIB)
    } else if bytes >= (1u64 << 20) {
        format!("{:.0} MB", bytes as f64 / MIB)
    } else {
        format!("{} KB", (bytes / 1024).max(1))
    }
}

fn inspect_compatible_shaders(
    src_install: Option<&Path>,
    src_cache: &Path,
    dst_install: Option<&Path>,
    same_install_dir: bool,
    same_cache_dir: bool,
) -> (usize, u64, String) {
    let mut files = 0usize;
    let mut bytes = 0u64;
    let mut parts = Vec::new();
    if !same_install_dir
        && let Some(inst) = src_install
        && let Some((pack_bytes, pack_files)) = is_compatible_native_pack(&inst.join("native"))
    {
        files += pack_files.len();
        bytes = bytes.saturating_add(pack_bytes);
        parts.push(format!("Native pack ({})", format_bytes_short(pack_bytes)));
    }
    if !same_cache_dir && src_cache.is_dir() {
        if let Some((pso_bytes, _)) = is_compatible_native_pipelines(src_cache, dst_install) {
            files += 2;
            bytes = bytes.saturating_add(pso_bytes);
            parts.push(format!("Native pipelines ({})", format_bytes_short(pso_bytes)));
        }
        let (classic, sh_bytes) = compatible_classic_shaders(src_cache, false);
        if !classic.is_empty() {
            files += classic.len();
            bytes = bytes.saturating_add(sh_bytes);
            parts.push(format!("Classic shaders ({})", format_bytes_short(sh_bytes)));
        }
    }
    (files, bytes, parts.join(" · "))
}

fn count_tequila_mods(install_dir: &Path) -> (usize, u64) {
    let mut files = 0usize;
    let mut bytes = 0u64;
    for dir in [install_dir.join("mods"), install_dir.join("native").join("mods")] {
        if dir.is_dir() {
            let (_, f, b) = count_tree_stats(&dir);
            files += f;
            bytes += b;
        }
    }
    for name in TEQUILA_ROOT_MOD_FILES {
        let path = install_dir.join(name);
        if path.is_file() {
            files += 1;
            bytes += path.metadata().map_or(0, |m| m.len());
        }
    }
    for name in TEQUILA_ROOT_MOD_DIRS {
        let dir = install_dir.join(name);
        if dir.is_dir() {
            let (_, f, b) = count_tree_stats(&dir);
            files += f;
            bytes += b;
        }
    }
    (files, bytes)
}

/// Inspects a previous TEQUILA install or profile folder (read-only).
pub fn inspect_tequila_install(
    tequila_base: &Path,
    tequila_data_dir: &Path,
    tequila_install_dir: Option<&Path>,
    tequila_cache_dir: Option<&Path>,
    custom_dir: Option<&Path>,
) -> TequilaInstallPreview {
    let auto_detected = custom_dir.is_none();
    let candidate = custom_dir
        .map(Path::to_owned)
        .or_else(|| default_tequila_dir(tequila_base))
        .unwrap_or_default();

    if candidate.as_os_str().is_empty() || !candidate.is_dir() {
        return TequilaInstallPreview {
            found: false,
            auto_detected,
            source_dir: candidate,
            install_dir: None,
            data_dir: PathBuf::new(),
            same_data_dir: false,
            same_install_dir: false,
            save_slots: 0,
            save_files: 0,
            save_bytes: 0,
            mod_files: 0,
            mod_bytes: 0,
            settings_files: 0,
            has_bindings_ini: false,
            bindings_path: None,
            has_launcher_config: false,
            has_compatible_shaders: false,
            shader_files: 0,
            shader_bytes: 0,
            shader_summary: String::new(),
            detected_game_dir: None,
            detected_options_summary: String::new(),
        };
    }

    let (source_dir, install_dir, data_dir, teq_cfg) = resolve_tequila_layout(&candidate);
    let src_cache_dir = resolve_tequila_cache_dir(&source_dir, teq_cfg.as_ref());
    let teq_base_c = canonical_or_owned(tequila_base);
    let default_data = tequila_base.join("data");
    let dst_data = if tequila_data_dir.as_os_str().is_empty() { &default_data } else { tequila_data_dir };
    let src_c = canonical_or_owned(&source_dir);
    let same_data_dir = src_c == teq_base_c || canonical_or_owned(&data_dir) == canonical_or_owned(dst_data);
    let same_install_dir = match (&install_dir, tequila_install_dir) {
        (Some(src_inst), Some(dst_inst)) => canonical_or_owned(src_inst) == canonical_or_owned(dst_inst),
        (None, _) => true,
        (Some(_), None) => false,
    };
    let dst_cache_fallback = tequila_base.join("cache");
    let dst_cache = tequila_cache_dir.filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(&dst_cache_fallback);
    let same_cache_dir = canonical_or_owned(&src_cache_dir) == canonical_or_owned(dst_cache);

    let mut save_slots = 0usize;
    let mut save_files = 0usize;
    let mut save_bytes = 0u64;
    let mut settings_files = 0usize;

    if data_dir.is_dir() {
        for title in title_dirs(&data_dir) {
            let tdir = data_dir.join(&title);
            for sub in ["saves", "storage"] {
                let sub_path = tdir.join(sub);
                if sub_path.is_dir() {
                    let (s, f, b) = count_tree_stats(&sub_path);
                    save_slots += s;
                    save_files += f;
                    save_bytes += b;
                }
            }
            if let Ok(entries) = fs::read_dir(&tdir) {
                for entry in entries.flatten() {
                    if is_settings_file(&entry.path()) {
                        settings_files += 1;
                    }
                }
            }
        }
    }

    let (mod_files, mod_bytes) = match install_dir.as_deref() {
        Some(dir) if !same_install_dir => count_tequila_mods(dir),
        _ => (0, 0),
    };

    let bindings_path = locate_bindings_ini(&source_dir, &data_dir, teq_cfg.as_ref());
    let has_bindings_ini = bindings_path.is_some();
    let has_launcher_config = teq_cfg.is_some();
    let detected_game_dir = teq_cfg
        .as_ref()
        .filter(|c| !c.paths.game_dir.as_os_str().is_empty())
        .map(|c| c.paths.game_dir.to_string_lossy().into_owned());
    let detected_options_summary = teq_cfg
        .as_ref()
        .map(summarize_launch_options)
        .unwrap_or_default();

    let (shader_files, shader_bytes, shader_summary) = inspect_compatible_shaders(
        install_dir.as_deref(),
        &src_cache_dir,
        tequila_install_dir,
        same_install_dir,
        same_cache_dir,
    );
    let has_compatible_shaders = shader_files > 0;

    let found = (!same_data_dir
        && (save_files > 0 || settings_files > 0 || has_bindings_ini || has_launcher_config))
        || (!same_install_dir && mod_files > 0)
        || has_compatible_shaders;

    TequilaInstallPreview {
        found,
        auto_detected,
        source_dir,
        install_dir,
        data_dir,
        same_data_dir,
        same_install_dir,
        save_slots,
        save_files,
        save_bytes,
        mod_files,
        mod_bytes,
        settings_files,
        has_bindings_ini,
        bindings_path,
        has_launcher_config,
        has_compatible_shaders,
        shader_files,
        shader_bytes,
        shader_summary,
        detected_game_dir,
        detected_options_summary,
    }
}

/// Stage on the destination volume. Neither a failed copy nor an existing hard
/// link can truncate a live file or change the previous installation.
fn staged_file(src: &Path, dst: &Path) -> Result<tempfile::NamedTempFile> {
    ensure_not_linked(src)?;
    let dir = dst.parent().context("Missing import destination folder")?;
    fs::create_dir_all(dir)?;
    let mut staged = tempfile::NamedTempFile::new_in(dir)?;
    let mut input = fs::File::open(src).with_context(|| format!("Opening {}", src.display()))?;
    let len = input.metadata()?.len();
    ensure!(std::io::copy(&mut input, &mut staged)? == len && input.metadata()?.len() == len,
        "Source changed while importing {}", src.display());
    Ok(staged)
}

fn copy_import_file(src: &Path, dst: &Path) -> Result<()> {
    staged_file(src, dst)?.persist(dst).with_context(|| format!("Installing {}", dst.display()))?;
    Ok(())
}

/// Stage both halves before publishing a pack or a pipeline cache.
fn copy_shader_files(files: &[PathBuf], dir: &Path) -> Result<(u64, u64)> {
    let mut pending = Vec::new();
    let mut bytes = 0;
    for src in files {
        let dst = dir.join(src.file_name().context("Missing shader file name")?);
        let file = staged_file(src, &dst)?;
        bytes += file.as_file().metadata()?.len();
        pending.push((file, dst));
    }
    let files = pending.len() as u64;
    for (file, dst) in pending {
        file.persist(&dst).with_context(|| format!("Installing {}", dst.display()))?;
    }
    Ok((files, bytes))
}

fn pipeline_pair(dir: &Path) -> [PathBuf; 2] {
    [dir.join("pipelines.bin"), dir.join("pipelines.list")]
}

// Use the same allowlist for backup and import, including native mods and proxy DLLs.
fn copy_tequila_mods(from: &Path, to: &Path) -> Result<u64> {
    let mut copied = 0;
    for name in ["mods", "native/mods"].into_iter().chain(TEQUILA_ROOT_MOD_DIRS.iter().copied()) {
        let dir = from.join(name);
        if dir.is_dir() {
            if name == "native/mods" {
                ensure_not_linked(&from.join("native"))?;
            }
            copied += copy_tree_clean(&dir, &to.join(name))?;
        }
    }
    for name in TEQUILA_ROOT_MOD_FILES {
        let path = from.join(name);
        if path.is_file() {
            copy_import_file(&path, &to.join(name))?;
            copied += 1;
        }
    }
    Ok(copied)
}

fn backup_tequila_for_tequila_import(
    tequila_base: &Path,
    dst_install: Option<&Path>,
    current_config: &Config,
    options: &TequilaImportOptions,
    dst_cache: &Path,
) -> Result<PathBuf> {
    let stamp = timestamp_slug();
    let mut backup_dir = tequila_base.join(format!("backup-before-tequila-import-{stamp}"));
    let mut n = 1u32;
    while backup_dir.exists() {
        backup_dir = tequila_base.join(format!("backup-before-tequila-import-{stamp}-{n}"));
        n += 1;
    }
    fs::create_dir_all(&backup_dir)
        .with_context(|| format!("Creating backup folder {}", backup_dir.display()))?;

    let cfg_file = tequila_base.join("launcher-config.json");
    if cfg_file.is_file() {
        copy_import_file(&cfg_file, &backup_dir.join("launcher-config.json"))?;
    }

    let existing_bindings = bindings::resolve_path(
        &current_config.paths.bindings,
        &current_config.paths.game_dir,
        tequila_base,
    );
    backup_bindings(&existing_bindings, tequila_base, &backup_dir)?;

    let teq_data = if current_config.paths.data_dir.as_os_str().is_empty() {
        tequila_base.join("data")
    } else {
        current_config.paths.data_dir.clone()
    };
    if teq_data.is_dir() {
        for title in title_dirs(&teq_data) {
            let src_title = teq_data.join(&title);
            let dst_title = backup_dir.join("data").join(&title);
            ensure_not_linked(&src_title)?;
            if let Ok(entries) = fs::read_dir(&src_title) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if is_settings_file(&path) {
                        copy_import_file(&path, &dst_title.join(entry.file_name()))?;
                    }
                }
            }
            for sub in ["saves", "storage"] {
                let sub_dir = src_title.join(sub);
                if sub_dir.is_dir() {
                    let _ = copy_tree_clean(&sub_dir, &dst_title.join(sub))?;
                }
            }
        }
    }

    if let Some(install) = dst_install {
        if options.mods {
            copy_tequila_mods(install, &backup_dir)?;
        }
        if options.shaders {
            for name in ["render.pack", "render.pack.from", "render.pipelines", "render.pipelines.from"] {
                let src = install.join("native").join(name);
                if src.is_file() {
                    ensure_not_linked(&install.join("native"))?;
                    copy_import_file(&src, &backup_dir.join("native").join(name))?;
                }
            }
            for name in ["pipelines.bin", "pipelines.list"] {
                let src = crate::native::pipelines(dst_cache).join(name);
                if src.is_file() {
                    let to = crate::native::pipelines(&backup_dir.join("cache"));
                    copy_import_file(&src, &to.join(name))?;
                }
            }
        }
    }

    Ok(backup_dir)
}

/// Selectively imports data from a previous TEQUILA install or profile into the current one.
///
/// Guarantees:
/// - **Copy-only**: never writes to, renames, or deletes any file in `source_dir`.
/// - **Automatic backup**: backs up existing files to
///   `<tequila_base>/backup-before-tequila-import-<timestamp>` before writing.
/// - **Core runtimes & identity preserved**: never copies `tequila.exe`, `tequila-launcher.exe`,
///   native runtime libraries, `D3D12/`, `shader-replace/`, or `SDL3.dll`, and preserves current `larpExe`,
///   `dataDir`, `cacheDir`, `shaderReplace`, and `theme`.
pub fn import_from_tequila(
    tequila_base: &Path,
    tequila_install_dir: Option<&Path>,
    mut current_config: Config,
    source_dir: &Path,
    options: &TequilaImportOptions,
) -> Result<TequilaImportReport> {
    let wants_data = options.saves || options.settings || options.bindings || options.launcher_options;
    ensure!(
        wants_data || options.mods || options.shaders,
        "Select at least one item to import from TEQUILA"
    );
    ensure!(
        source_dir.is_dir(),
        "TEQUILA folder does not exist: {}",
        source_dir.display()
    );

    let teq_data_dir = if current_config.paths.data_dir.as_os_str().is_empty() {
        tequila_base.join("data")
    } else {
        current_config.paths.data_dir.clone()
    };

    let (resolved_root, src_install_dir, src_data_dir, src_cfg) = resolve_tequila_layout(source_dir);
    let src_cache_dir = resolve_tequila_cache_dir(&resolved_root, src_cfg.as_ref());
    let teq_base_c = canonical_or_owned(tequila_base);
    let teq_data_c = canonical_or_owned(&teq_data_dir);
    let src_root_c = canonical_or_owned(&resolved_root);
    let src_data_c = canonical_or_owned(&src_data_dir);
    ensure!(src_root_c != teq_base_c, "Select a previous TEQUILA folder, not the active profile");
    let same_data_dir = src_data_c == teq_data_c;
    let dst_cache_dir = if current_config.paths.cache_dir.as_os_str().is_empty() {
        tequila_base.join("cache")
    } else {
        current_config.paths.cache_dir.clone()
    };
    let same_cache_dir = canonical_or_owned(&src_cache_dir) == canonical_or_owned(&dst_cache_dir);

    let dst_install_dir = tequila_install_dir
        .map(Path::to_owned)
        .or_else(|| {
            current_config
                .paths
                .larp_exe
                .parent()
                .filter(|p| !p.as_os_str().is_empty() && p.is_dir())
                .map(Path::to_owned)
        })
        .unwrap_or_else(|| tequila_base.to_owned());

    let same_install_dir = src_install_dir
        .as_deref()
        .is_some_and(|src| canonical_or_owned(src) == canonical_or_owned(&dst_install_dir));

    if same_data_dir && wants_data && !options.mods && !options.shaders {
        bail!("The selected folder is already this TEQUILA installation's own profile folder");
    }
    if same_install_dir && options.mods && (!wants_data || same_data_dir) && (!options.shaders || same_cache_dir) {
        bail!("The selected folder is already this TEQUILA installation's own folder");
    }

    let backup_path = backup_tequila_for_tequila_import(
        tequila_base,
        Some(&dst_install_dir),
        &current_config,
        options,
        &dst_cache_dir,
    )?;

    let mut files_copied = 0u64;
    let mut imported_sections = Vec::new();
    let titles = if src_data_dir.is_dir() {
        title_dirs(&src_data_dir)
    } else {
        Vec::new()
    };

    // 1. Game saves (`saves/` + `storage/`)
    if options.saves && !same_data_dir {
        let mut save_copied = 0u64;
        for title in &titles {
            let src_title = src_data_dir.join(title);
            let dst_title = teq_data_dir.join(title);
            for sub in ["saves", "storage"] {
                let src_sub = src_title.join(sub);
                if src_sub.is_dir() {
                    save_copied += copy_tree_clean(&src_sub, &dst_title.join(sub))?;
                }
            }
        }
        if save_copied > 0 {
            files_copied += save_copied;
            imported_sections.push(format!("Game saves ({save_copied} files)"));
        }
    }

    // 2. Mods & VISE / plugin host files (never core executables or runtimes)
    if options.mods && !same_install_dir
        && let Some(src_install) = src_install_dir.as_deref()
    {
        let mod_copied = copy_tequila_mods(src_install, &dst_install_dir)?;
        if mod_copied > 0 {
            files_copied += mod_copied;
            imported_sections.push(format!("Mods & plugins ({mod_copied} files)"));
        }
    }

    // 3. Per-title settings (all `.ini` and `.json` files directly under each TitleID folder)
    if options.settings && !same_data_dir {
        let mut settings_copied = 0u64;
        for title in &titles {
            let src_title = src_data_dir.join(title);
            let dst_title = teq_data_dir.join(title);
            if let Ok(entries) = fs::read_dir(&src_title) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if is_settings_file(&path) {
                        fs::create_dir_all(&dst_title)?;
                        copy_import_file(&path, &dst_title.join(entry.file_name()))
                            .with_context(|| format!("Copying {}", path.display()))?;
                        settings_copied += 1;
                    }
                }
            }
        }
        if settings_copied > 0 {
            files_copied += settings_copied;
            imported_sections.push(format!("Settings ({settings_copied} files)"));
        }
    }

    // 4. Controls / keybinds (`bindings.ini`)
    if options.bindings && !same_data_dir
        && let Some(src_bindings) = locate_bindings_ini(&resolved_root, &src_data_dir, src_cfg.as_ref())
    {
        fs::create_dir_all(tequila_base)?;
        let dst_bindings = tequila_base.join("bindings.ini");
        if canonical_or_owned(&src_bindings) != canonical_or_owned(&dst_bindings) {
            copy_import_file(&src_bindings, &dst_bindings)
                .with_context(|| format!("Copying {}", src_bindings.display()))?;
        }
        current_config.paths.bindings = dst_bindings;
        files_copied += 1;
        imported_sections.push("Controls (bindings.ini)".to_owned());
    }

    // 5. Game paths & launch options (preserving current identity)
    if options.launcher_options && !same_data_dir
        && let Some(tcfg) = src_cfg
    {
        let whole = |dir: &Path| matches!(game_folder(dir), GameFolder::Whole);
        let theirs = tcfg.paths.game_dir;
        if !theirs.as_os_str().is_empty() && theirs.is_dir() && (whole(&theirs) || !whole(&current_config.paths.game_dir)) {
            current_config.paths.game_dir = theirs;
        }
        if current_config.paths.cache_dir.as_os_str().is_empty() {
            current_config.paths.cache_dir = tequila_base.join("cache");
        }
        if current_config.paths.data_dir.as_os_str().is_empty() {
            current_config.paths.data_dir = teq_data_dir.clone();
        }
        let mut launch = tcfg.launch;
        // Where this install's updates come from is its own choice, and so is what is being tried here.
        launch.allow_dev_updates = current_config.launch.allow_dev_updates;
        launch.dev_updates_reviewed = current_config.launch.dev_updates_reviewed;
        launch.debug_vars = current_config.launch.debug_vars.clone();
        if launch.subrender_workers != 0 {
            launch.subrender_workers = launch.subrender_workers.clamp(5, 8);
        }
        if launch.rt != "hardware" {
            launch.rt = "hardware".into();
        }
        launch.drop_idle_card_budget(crate::settings::detected_vram);
        current_config.launch = launch;
        current_config.repair_values();
        imported_sections.push("Game paths & launch options".to_owned());
    }

    // 6. Compatible compiled shaders (Native pack, Native pipelines, Classic shader cache)
    if options.shaders {
        let mut shader_copied = 0u64;
        if !same_install_dir
            && let Some(src_install) = src_install_dir.as_deref()
            && let Some((_, pack_files)) = is_compatible_native_pack(&src_install.join("native"))
        {
            shader_copied += copy_shader_files(&pack_files, &dst_install_dir.join("native"))?.0;
        }
        if !same_cache_dir && src_cache_dir.is_dir() {
            if let Some((_, pc_dir)) = is_compatible_native_pipelines(&src_cache_dir, Some(&dst_install_dir)) {
                shader_copied += copy_shader_files(&pipeline_pair(&pc_dir), &crate::native::pipelines(&dst_cache_dir))?.0;
            }
            // Content-addressed Classic entries can be merged without replacing
            // anything already cached here. Never copy temp files or markers.
            let shaders = dst_cache_dir.join("shaders");
            for entry in compatible_classic_shaders(&src_cache_dir, true).0 {
                let src = src_cache_dir.join("shaders").join(&entry);
                let dst = shaders.join(&entry);
                if !dst.try_exists()? {
                    staged_file(&src, &dst)?.persist_noclobber(&dst)?;
                    shader_copied += 1;
                }
            }
        }
        if shader_copied > 0 {
            files_copied += shader_copied;
            imported_sections.push(format!("Compatible shaders ({shader_copied} files)"));
        }
    }

    if imported_sections.is_empty() {
        bail!("None of the selected items were found in {}", source_dir.display());
    }

    if !same_data_dir && (options.bindings || options.launcher_options) {
        current_config.save(tequila_base)?;
    }

    Ok(TequilaImportReport {
        files_copied,
        backup_path,
        imported_sections,
        config: current_config,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{LaunchOptions, Paths, Theme};

    #[test]
    fn inspect_and_import_preserves_source_and_tequila_identity() {
        let tmp = tempfile::tempdir().unwrap();
        let vk_root = tmp.path().join("app.skuza.vodka");
        let vk_data = vk_root.join("data");
        let vk_game = tmp.path().join("GameDir");
        let vk_cache = tmp.path().join("SharedCache");
        fs::create_dir_all(&vk_game).unwrap();
        fs::create_dir_all(&vk_cache).unwrap();

        let save_slot = vk_data
            .join(DEFAULT_TITLE)
            .join("saves")
            .join("0009000000000001")
            .join("t")
            .join("SARC0001~slot");
        let storage_dir = vk_data.join(DEFAULT_TITLE).join("storage").join("slot0");
        fs::create_dir_all(&save_slot).unwrap();
        fs::create_dir_all(&storage_dir).unwrap();
        fs::write(save_slot.join("save.dat"), b"STORY_SAVE_BYTES").unwrap();
        fs::write(storage_dir.join("profile.bin"), b"STORAGE_BYTES").unwrap();
        fs::write(
            vk_data.join(DEFAULT_TITLE).join("settings.ini"),
            b"[picture]\nhdr = on\n",
        )
        .unwrap();
        fs::write(vk_root.join("bindings.ini"), b"[mouse]\nsensitivity = 1.5\n").unwrap();

        let vk_cfg = Config {
            paths: Paths {
                game_dir: vk_game.clone(),
                larp_exe: tmp.path().join("vodka.exe"),
                data_dir: vk_data.clone(),
                cache_dir: vk_cache.clone(),
                bindings: vk_root.join("bindings.ini"),
                shader_replace: tmp.path().join("vk-shaders"),
            },
            launch: LaunchOptions {
                console: "series-x".into(),
                ultrawide: true,
                mip_bias: Some(-0.6),
                kept_mips_mb: Some(2048),
                card_budget: Some(64),
                subrender_workers: 8,
                ..LaunchOptions::default()
            },
            theme: Theme {
                preset: "obsidian".into(),
                colors: Default::default(),
            },
            ..Config::default()
        };
        vk_cfg.save(&vk_root).unwrap();

        // Prepare existing TEQUILA profile
        let teq_base = tmp.path().join("app.tequila.launcher");
        let teq_data = teq_base.join("data");
        let teq_exe = tmp.path().join("tequila.exe");
        let teq_shaders = tmp.path().join("tequila-shaders");
        fs::create_dir_all(teq_data.join(DEFAULT_TITLE).join("saves")).unwrap();
        fs::write(teq_data.join(DEFAULT_TITLE).join("settings.ini"), b"[picture]\nhdr = off\n").unwrap();
        fs::write(teq_data.join(DEFAULT_TITLE).join("saves").join("old.dat"), b"OLD").unwrap();

        let teq_cfg = Config {
            paths: Paths {
                game_dir: PathBuf::new(),
                larp_exe: teq_exe.clone(),
                data_dir: teq_data.clone(),
                cache_dir: teq_base.join("cache"),
                bindings: PathBuf::new(),
                shader_replace: teq_shaders.clone(),
            },
            launch: LaunchOptions {
                engine: crate::config::ENGINE_NATIVE.into(),
                fg_camera: crate::config::FG_CAMERA_PROJECTION.into(),
                frame_cap: "120".into(),
                allow_dev_updates: false,
                ..LaunchOptions::default()
            },
            theme: Theme::default(), // sunset (default theme)
            ..Config::default()
        };
        teq_cfg.save(&teq_base).unwrap();

        // 1. Inspect (read-only)
        let preview = inspect_vk_profile(&teq_base, &teq_data, Some(&vk_root));
        assert!(preview.found);
        assert!(!preview.same_as_current);
        assert_eq!(preview.save_slots, 1);
        assert_eq!(preview.save_files, 2);
        assert!(preview.has_settings_ini);
        assert!(preview.has_bindings_ini);
        assert!(preview.has_launcher_config);
        assert!(preview.detected_options_summary.contains("Series X"));
        assert!(preview.detected_options_summary.contains("Card VRAM Budget 64 MB"), "a limit is not taken over unseen");

        // 2. Import all 4 sections
        let report = import_from_vk(
            &teq_base,
            teq_cfg,
            &vk_root,
            &VkImportOptions {
                saves: true,
                settings: true,
                bindings: true,
                launcher_options: true,
            },
        )
        .unwrap();

        assert_eq!(report.files_copied, 4); // 2 saves + settings.ini + bindings.ini
        assert_eq!(report.imported_sections.len(), 4);
        assert!(report.backup_path.is_dir());
        assert!(report.backup_path.join("launcher-config.json").is_file());
        assert!(
            report
                .backup_path
                .join("data")
                .join(DEFAULT_TITLE)
                .join("settings.ini")
                .is_file()
        );
        assert!(
            report
                .backup_path
                .join("data")
                .join(DEFAULT_TITLE)
                .join("saves")
                .join("old.dat")
                .is_file()
        );

        // Verify TEQUILA identity was strictly preserved
        assert_eq!(report.config.paths.larp_exe, teq_exe);
        assert_eq!(report.config.paths.data_dir, teq_data);
        assert_eq!(report.config.paths.shader_replace, teq_shaders);
        assert_eq!(report.config.theme.preset, "sunset");
        assert_eq!(report.config.launch.engine, crate::config::ENGINE_NATIVE);
        assert_eq!(report.config.launch.fg_camera, crate::config::FG_CAMERA_PROJECTION);
        assert_eq!(report.config.launch.frame_cap, "120");
        assert!(!report.config.launch.allow_dev_updates);

        // Verify VK paths & options were imported
        assert_eq!(report.config.paths.game_dir, vk_game);
        assert_eq!(report.config.paths.cache_dir, teq_base.join("cache"));
        assert_eq!(report.config.launch.console, "series-x");
        assert!(report.config.launch.ultrawide);
        assert_eq!(report.config.launch.mip_bias, Some(-0.6));
        assert_eq!(report.config.launch.card_budget, Some(64), "a real limit is kept");
        assert_eq!(report.config.paths.bindings, teq_base.join("bindings.ini"));

        // Verify copied data
        assert_eq!(
            fs::read(teq_data.join(DEFAULT_TITLE).join("settings.ini")).unwrap(),
            b"[picture]\nhdr = on\n"
        );
        assert_eq!(
            fs::read(
                teq_data
                    .join(DEFAULT_TITLE)
                    .join("storage")
                    .join("slot0")
                    .join("profile.bin")
            )
            .unwrap(),
            b"STORAGE_BYTES"
        );

        // Verify VK source files are completely untouched (copy-only!)
        assert_eq!(
            fs::read(save_slot.join("save.dat")).unwrap(),
            b"STORY_SAVE_BYTES"
        );
        assert_eq!(
            fs::read(vk_root.join("bindings.ini")).unwrap(),
            b"[mouse]\nsensitivity = 1.5\n"
        );
        assert_eq!(
            fs::read(vk_data.join(DEFAULT_TITLE).join("settings.ini")).unwrap(),
            b"[picture]\nhdr = on\n"
        );
    }

    #[test]
    fn a_whole_game_folder_is_not_given_up_for_one_with_the_program_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let [ours, theirs] = ["ours", "theirs"].map(|name| tmp.path().join(name));
        let game = |dir: &Path, files: &[&str]| {
            for name in files {
                let file = dir.join(name.replace('\\', "/"));
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, b"x").unwrap();
            }
        };
        let all = ["game_scarlett_master.exe", "appdata0.rpf", r"data\ttdb\graphics\ttdb_graphics.ttpf"];
        game(&ours, &all);
        game(&theirs, &all[..1]);
        let vk = tmp.path().join("app.skuza.vodka");
        let base = tmp.path().join("app.tequila.launcher");
        let mut cfg = Config::initial(&vk);
        cfg.paths.game_dir = theirs.clone();
        cfg.save(&vk).unwrap();
        let import = || {
            let mut cfg = Config::initial(&base);
            cfg.paths.data_dir = base.join("data");
            cfg.paths.game_dir = ours.clone();
            let options = VkImportOptions { saves: false, settings: false, bindings: false, launcher_options: true };
            import_from_vk(&base, cfg, &vk, &options).unwrap().config.paths.game_dir
        };
        assert_eq!(import(), ours);
        game(&theirs, &all);
        assert_eq!(import(), theirs);
    }

    #[test]
    fn vk_import_repairs_unsupported_presets_independently() {
        let tmp = tempfile::tempdir().unwrap();
        let vk = tmp.path().join("vk");
        fs::create_dir_all(&vk).unwrap();
        let options = VkImportOptions { saves: false, settings: false, bindings: false, launcher_options: true };
        for (dlss, rr, expected) in [("K", "M", ("K", "default")), ("F", "E", ("default", "E")), ("auto", "", ("default", "default"))] {
            let base = tmp.path().join(dlss);
            let config = serde_json::json!({"launch":{"dlssPreset":dlss,"rrPreset":rr}});
            fs::write(vk.join("launcher-config.json"), config.to_string()).unwrap();
            import_from_vk(&base, Config::initial(&base), &vk, &options).unwrap();
            let saved = Config::parse_saved(&fs::read(base.join("launcher-config.json")).unwrap()).unwrap();
            assert_eq!((saved.launch.dlss_preset.as_str(), saved.launch.rr_preset.as_str()), expected);
        }
    }

    #[test]
    fn an_imported_series_s_is_not_moved_to_series_x_at_the_next_start() {
        let tmp = tempfile::tempdir().unwrap();
        let vodka = tmp.path().join("app.skuza.vodka");
        let base = tmp.path().join("app.tequila.launcher");
        fs::create_dir_all(&vodka).unwrap();
        // As VODKA writes it: without the mark.
        fs::write(vodka.join("launcher-config.json"), r#"{"launch":{"console":"series-s"}}"#).unwrap();
        let options = VkImportOptions { saves: false, settings: false, bindings: false, launcher_options: true };
        import_from_vk(&base, Config::initial(&base), &vodka, &options).unwrap();
        let saved = Config::parse_saved(&fs::read(base.join("launcher-config.json")).unwrap()).unwrap();
        assert_eq!((saved.launch.console.as_str(), saved.launch.console_reviewed), ("series-s", true));
    }

    #[test]
    fn import_refuses_tequila_own_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let teq_base = tmp.path().join("app.tequila.launcher");
        let teq_data = teq_base.join("data");
        fs::create_dir_all(&teq_data).unwrap();
        let teq_cfg = Config::initial(&teq_base);
        let err = import_from_vk(
            &teq_base,
            teq_cfg,
            &teq_base,
            &VkImportOptions {
                saves: true,
                settings: false,
                bindings: false,
                launcher_options: false,
            },
        )
        .unwrap_err();
        assert!(err.to_string().contains("already TEQUILA's own"));
    }

    #[test]
    fn partial_import_only_copies_selected_sections() {
        let tmp = tempfile::tempdir().unwrap();
        let vk_root = tmp.path().join("app.skuza.vodka");
        let vk_data = vk_root.join("data");
        fs::create_dir_all(vk_data.join(DEFAULT_TITLE).join("saves")).unwrap();
        fs::write(vk_data.join(DEFAULT_TITLE).join("saves").join("s1.bin"), b"S1").unwrap();
        fs::write(vk_data.join(DEFAULT_TITLE).join("settings.ini"), b"[picture]\ngamma = 10\n").unwrap();

        let teq_base = tmp.path().join("app.tequila.launcher");
        let teq_data = teq_base.join("data");
        fs::create_dir_all(&teq_data).unwrap();
        let mut teq_cfg = Config::initial(&teq_base);
        teq_cfg.paths.data_dir = teq_data.clone();
        teq_cfg.save(&teq_base).unwrap();

        let report = import_from_vk(
            &teq_base,
            teq_cfg,
            &vk_root,
            &VkImportOptions {
                saves: false,
                settings: true,
                bindings: false,
                launcher_options: false,
            },
        )
        .unwrap();

        assert_eq!(report.files_copied, 1);
        assert!(teq_data.join(DEFAULT_TITLE).join("settings.ini").is_file());
        assert!(!teq_data.join(DEFAULT_TITLE).join("saves").join("s1.bin").exists());
    }

    #[test]
    fn tequila_portable_import_copies_data_and_mods_without_touching_core_files() {
        let tmp = tempfile::tempdir().unwrap();
        let old_teq = tmp.path().join("tequila-0.7.1");
        let old_data = old_teq.join("data");
        let old_game = tmp.path().join("GameDir");
        fs::create_dir_all(&old_game).unwrap();
        fs::create_dir_all(&old_teq).unwrap();
        fs::write(old_teq.join("tequila-portable.txt"), b"").unwrap();
        fs::write(old_teq.join("tequila.exe"), b"OLD-CORE-EXE").unwrap();
        fs::write(old_teq.join("SDL3.dll"), b"OLD-SDL3").unwrap();
        fs::create_dir_all(old_teq.join("native")).unwrap();
        fs::write(old_teq.join("native").join("tequila_native.dll"), b"OLD-NATIVE-DLL").unwrap();
        fs::create_dir_all(old_teq.join("mods")).unwrap();
        fs::write(old_teq.join("mods").join("trainer.asi"), b"TRAINER").unwrap();
        fs::create_dir_all(old_teq.join("native").join("mods")).unwrap();
        fs::write(old_teq.join("native").join("mods").join("extra.dll"), b"EXTRA").unwrap();
        fs::write(old_teq.join("xinput1_4.dll"), b"VISE-PROXY").unwrap();
        fs::write(old_teq.join("vise_core.dll"), b"VISE-CORE").unwrap();
        fs::write(old_teq.join("vise.ini"), b"[vise]\nenabled=1\n").unwrap();
        fs::create_dir_all(old_teq.join("plugins")).unwrap();
        fs::write(old_teq.join("plugins").join("cool.asi"), b"COOL").unwrap();

        let save_slot = old_data.join(DEFAULT_TITLE).join("saves").join("SARC0001");
        fs::create_dir_all(&save_slot).unwrap();
        fs::write(save_slot.join("save.dat"), b"MY_SAVE").unwrap();
        fs::write(old_data.join(DEFAULT_TITLE).join("settings.ini"), b"[picture]\nhdr = on\n").unwrap();
        fs::write(old_data.join(DEFAULT_TITLE).join("prefs.json"), b"{\"ok\":true}").unwrap();
        fs::write(old_teq.join("bindings.ini"), b"[keys]\njump = Space\n").unwrap();

        let old_cfg = Config {
            paths: Paths {
                game_dir: old_game.clone(),
                larp_exe: old_teq.join("tequila.exe"),
                data_dir: old_data.clone(),
                cache_dir: old_teq.join("cache"),
                bindings: old_teq.join("bindings.ini"),
                shader_replace: old_teq.join("shader-replace"),
            },
            launch: LaunchOptions {
                console: "series-x".into(),
                subrender_workers: 7,
                allow_dev_updates: true,
                ..LaunchOptions::default()
            },
            theme: Theme { preset: "obsidian".into(), colors: Default::default() },
            ..Config::default()
        };
        old_cfg.save(&old_teq).unwrap();

        let new_teq = tmp.path().join("tequila-dev");
        let new_data = new_teq.join("data");
        fs::create_dir_all(new_teq.join("mods")).unwrap();
        fs::write(new_teq.join("mods").join("existing.dll"), b"EXISTING").unwrap();
        fs::write(new_teq.join("tequila.exe"), b"NEW-CORE-EXE").unwrap();
        fs::write(new_teq.join("SDL3.dll"), b"NEW-SDL3").unwrap();
        fs::create_dir_all(new_teq.join("native")).unwrap();
        fs::write(new_teq.join("native").join("tequila_native.dll"), b"NEW-NATIVE-DLL").unwrap();
        fs::create_dir_all(new_teq.join("native/mods")).unwrap();
        fs::write(new_teq.join("native/mods/extra.dll"), b"PREVIOUS MOD").unwrap();
        fs::write(new_teq.join("xinput1_4.dll"), b"PREVIOUS PROXY").unwrap();
        fs::write(new_teq.join("bindings.ini"), b"LOCAL BINDINGS").unwrap();
        let active_bindings = tmp.path().join("custom-bindings.ini");
        fs::write(&active_bindings, b"CUSTOM BINDINGS").unwrap();
        fs::create_dir_all(&new_data).unwrap();
        let new_cfg = Config {
            paths: Paths {
                game_dir: PathBuf::new(),
                larp_exe: new_teq.join("tequila.exe"),
                data_dir: new_data.clone(),
                cache_dir: new_teq.join("cache"),
                bindings: active_bindings.clone(),
                shader_replace: new_teq.join("shader-replace"),
            },
            launch: LaunchOptions { allow_dev_updates: false, ..LaunchOptions::default() },
            theme: Theme::default(),
            ..Config::default()
        };
        new_cfg.save(&new_teq).unwrap();

        let preview = inspect_tequila_install(&new_teq, &new_data, Some(&new_teq), None, Some(&old_teq));
        assert!(preview.found);
        assert!(!preview.same_data_dir);
        assert!(!preview.same_install_dir);
        assert_eq!(preview.save_files, 1);
        assert_eq!(preview.mod_files, 6); // trainer.asi, extra.dll, xinput1_4.dll, vise_core.dll, vise.ini, plugins/cool.asi
        assert_eq!(preview.settings_files, 2); // settings.ini + prefs.json
        assert!(preview.has_bindings_ini);
        assert!(preview.has_launcher_config);

        let report = import_from_tequila(
            &new_teq,
            Some(&new_teq),
            new_cfg,
            &old_teq,
            &TequilaImportOptions {
                saves: true,
                mods: true,
                settings: true,
                bindings: true,
                launcher_options: true,
                shaders: false,
            },
        )
        .unwrap();

        assert_eq!(report.files_copied, 10); // 1 save + 6 mod files + 2 settings + 1 bindings
        assert!(report.backup_path.is_dir());
        assert!(report.backup_path.join("mods").join("existing.dll").is_file());
        assert_eq!(fs::read(report.backup_path.join("native/mods/extra.dll")).unwrap(), b"PREVIOUS MOD");
        assert_eq!(fs::read(report.backup_path.join("xinput1_4.dll")).unwrap(), b"PREVIOUS PROXY");
        assert_eq!(fs::read(report.backup_path.join("bindings.ini")).unwrap(), b"LOCAL BINDINGS");
        assert_eq!(fs::read(report.backup_path.join("active-bindings.ini")).unwrap(), b"CUSTOM BINDINGS");
        assert_eq!(fs::read(active_bindings).unwrap(), b"CUSTOM BINDINGS");
        assert_eq!(fs::read(new_teq.join("bindings.ini")).unwrap(), fs::read(old_teq.join("bindings.ini")).unwrap());
        // Core runtimes untouched!
        assert_eq!(fs::read(new_teq.join("tequila.exe")).unwrap(), b"NEW-CORE-EXE");
        assert_eq!(fs::read(new_teq.join("SDL3.dll")).unwrap(), b"NEW-SDL3");
        assert_eq!(fs::read(new_teq.join("native").join("tequila_native.dll")).unwrap(), b"NEW-NATIVE-DLL");
        // Identity preserved!
        assert_eq!(report.config.paths.larp_exe, new_teq.join("tequila.exe"));
        assert_eq!(report.config.paths.data_dir, new_data);
        assert_eq!(report.config.theme.preset, "sunset");
        assert_eq!(report.config.paths.game_dir, old_game);
        assert_eq!(report.config.launch.console, "series-x");
        assert!(!report.config.launch.allow_dev_updates);
        // Mods & VISE copied!
        assert_eq!(fs::read(new_teq.join("mods").join("trainer.asi")).unwrap(), b"TRAINER");
        assert_eq!(fs::read(new_teq.join("native").join("mods").join("extra.dll")).unwrap(), b"EXTRA");
        assert_eq!(fs::read(new_teq.join("xinput1_4.dll")).unwrap(), b"VISE-PROXY");
        assert_eq!(fs::read(new_teq.join("vise_core.dll")).unwrap(), b"VISE-CORE");
        assert_eq!(fs::read(new_teq.join("plugins").join("cool.asi")).unwrap(), b"COOL");
        // Source completely untouched!
        assert_eq!(fs::read(old_teq.join("mods").join("trainer.asi")).unwrap(), b"TRAINER");
    }

    #[test]
    fn tequila_import_allows_mods_only_when_sharing_appdata_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let shared_profile = tmp.path().join("app.tequila.launcher");
        let shared_data = shared_profile.join("data");
        fs::create_dir_all(shared_data.join(DEFAULT_TITLE)).unwrap();
        fs::write(shared_data.join(DEFAULT_TITLE).join("settings.ini"), b"ok=1\n").unwrap();

        let old_inst = tmp.path().join("old-install");
        let new_inst = tmp.path().join("new-install");
        fs::create_dir_all(old_inst.join("mods")).unwrap();
        fs::write(old_inst.join("tequila.exe"), b"OLD").unwrap();
        fs::write(old_inst.join("mods").join("hud.asi"), b"HUD").unwrap();
        fs::create_dir_all(&new_inst).unwrap();
        fs::write(new_inst.join("tequila.exe"), b"NEW").unwrap();
        // Name the shared profile: without it the lookup falls back to this machine's own
        // %APPDATA% profile and opens every file of its shader cache.
        let shared_cache = shared_profile.join("cache");
        fs::create_dir_all(&shared_cache).unwrap();
        let mut old_cfg = Config::default();
        old_cfg.paths.data_dir = shared_data.clone();
        old_cfg.paths.cache_dir = shared_cache;
        old_cfg.save(&old_inst).unwrap();

        let preview = inspect_tequila_install(&shared_profile, &shared_data, Some(&new_inst), None, Some(&old_inst));
        assert!(preview.found);
        assert!(preview.same_data_dir);
        assert!(!preview.same_install_dir);
        assert_eq!(preview.mod_files, 1);

        let mut cfg = Config::initial(&shared_profile);
        cfg.paths.data_dir = shared_data.clone();
        cfg.paths.larp_exe = new_inst.join("tequila.exe");
        let report = import_from_tequila(
            &shared_profile,
            Some(&new_inst),
            cfg,
            &old_inst,
            &TequilaImportOptions {
                saves: false,
                mods: true,
                settings: false,
                bindings: false,
                launcher_options: false,
                shaders: false,
            },
        )
        .unwrap();
        assert_eq!(report.files_copied, 1);
        assert_eq!(fs::read(new_inst.join("mods").join("hud.asi")).unwrap(), b"HUD");
    }

    #[test]
    fn tequila_import_preserves_auto_workers_and_merges_only_classic_cache_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let old = tmp.path().join("old");
        let new = tmp.path().join("new");
        let bucket = old.join("cache/shaders/aa");
        fs::create_dir_all(&bucket).unwrap();
        fs::create_dir_all(new.join("cache/shaders/aa")).unwrap();
        let mut source = Config::default();
        source.paths.cache_dir = old.join("cache");
        source.save(&old).unwrap();
        let key = "b".repeat(62);
        let mut bytes = b"VSH5".to_vec();
        bytes.extend([1u8; 100]);
        fs::write(bucket.join(&key), &bytes).unwrap();
        fs::write(bucket.join("a".repeat(62)), [0; 100]).unwrap();
        fs::write(bucket.join("ready-foo.bin"), &bytes).unwrap();
        fs::write(bucket.join("c".repeat(62)), &bytes).unwrap();
        let target = new.join("cache/shaders/aa");
        fs::write(target.join("c".repeat(62)), b"keep").unwrap();
        let options = TequilaImportOptions { launcher_options: true, shaders: true, ..Default::default() };
        let report = import_from_tequila(&new, Some(&new), Config::default(), &old, &options).unwrap();
        assert_eq!(report.files_copied, 1);
        assert_eq!(report.config.launch.subrender_workers, 0);
        assert_eq!(fs::read(target.join(&key)).unwrap(), bytes);
        assert_eq!(fs::read(target.join("c".repeat(62))).unwrap(), b"keep");
        assert_eq!(fs::read_dir(target).unwrap().count(), 2);
        assert!(import_from_tequila(&new, Some(&new), report.config, &new, &options).is_err());
    }

    #[test]
    fn native_import_rejects_incomplete_pairs_and_incompatible_runtime_stamps() {
        let tmp = tempfile::tempdir().unwrap();
        let pc = crate::native::pipelines(tmp.path());
        fs::create_dir_all(&pc).unwrap();
        let [bin, list] = pipeline_pair(&pc);
        let mut data = [0; NATIVE_PIPELINE_HEAD_LEN + 1];
        data[..8].copy_from_slice(NATIVE_PIPELINE_CACHE_TAG);
        fs::write(&bin, data).unwrap();
        let compatible = || is_compatible_native_pipelines(tmp.path(), Some(tmp.path())).is_some();
        assert!(!compatible());
        fs::write(&list, &data[..NATIVE_PIPELINE_HEAD_LEN]).unwrap();
        assert!(!compatible());
        data[24] ^= 1;
        fs::write(&list, data).unwrap();
        assert!(!compatible());
        fs::write(&bin, data).unwrap();
        assert!(compatible());
        let mut dll = [0; 0x100];
        dll[..2].copy_from_slice(b"MZ");
        dll[0x3c] = 0x40;
        dll[0x40..0x44].copy_from_slice(b"PE\0\0");
        dll[0x48] = 1;
        dll[0x90] = 2;
        fs::create_dir_all(tmp.path().join("native/D3D12")).unwrap();
        fs::write(tmp.path().join("native/D3D12/D3D12Core.dll"), dll).unwrap();
        assert!(!compatible());
        data[32] = 1;
        data[36] = 2;
        fs::write(bin, data).unwrap();
        fs::write(list, data).unwrap();
        assert!(compatible());
    }

    #[test]
    fn shader_copy_stages_the_pair_before_replacing_anything() {
        let tmp = tempfile::tempdir().unwrap();
        let files = pipeline_pair(tmp.path());
        let dst = tmp.path().join("pc");
        let [bin, list] = pipeline_pair(&dst);
        fs::create_dir_all(&dst).unwrap();
        fs::write(&bin, b"old").unwrap();
        fs::write(&files[0], b"bin").unwrap();
        assert!(copy_shader_files(&files, &dst).is_err());
        assert_eq!(fs::read(&bin).unwrap(), b"old");
        assert_eq!(fs::read_dir(&dst).unwrap().count(), 1); // no partial file left
        fs::write(&files[1], b"list").unwrap();
        assert_eq!(copy_shader_files(&files, &dst).unwrap(), (2, 7));
        assert_eq!(fs::read(&bin).unwrap(), b"bin");
        assert_eq!(fs::read(&list).unwrap(), b"list");
    }

    #[cfg(windows)]
    #[test]
    fn a_backup_is_named_by_the_local_date_and_time() {
        assert_eq!(local_slug([2026, 12, 31, 23, 5, 9]), "2026-12-31_23-05-09");
        assert_eq!(local_slug([2027, 1, 1, 0, 0, 0]), "2027-01-01_00-00-00");
        let now = timestamp_slug();
        assert!(now.len() == 19 && now.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'_')), "{now}");
    }

    #[test]
    fn imports_and_backups_refuse_linked_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let outside = tmp.path().join("outside");
        fs::create_dir_all(outside.join("mods")).unwrap();
        fs::write(outside.join("mods/a.txt"), b"private").unwrap();
        let junction = |link: &Path, target: &Path| {
            fs::create_dir_all(link.parent().unwrap()).unwrap();
            #[cfg(windows)]
            {
                let made = std::process::Command::new("cmd")
                    .args(["/c", "mklink", "/J"]).arg(link).arg(target).output().unwrap();
                assert!(made.status.success(), "{made:?}");
            }
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(target, link).unwrap();
            }
        };
        let refused = |result: Result<u64>| {
            assert!(format!("{:#}", result.unwrap_err()).contains("linked entry"));
        };

        let to = tmp.path().join("to");
        let linked = tmp.path().join("linked");
        junction(&linked, &outside);
        refused(copy_tree_clean(&linked, &to));
        assert!(!to.exists());

        for (n, name) in ["mods", "native"].into_iter().enumerate() {
            let install = tmp.path().join(format!("install{n}"));
            junction(&install.join(name), &outside);
            refused(copy_tequila_mods(&install, &to));
        }

        // `title_dirs` skips links itself, except for its default title.
        let base = tmp.path().join("base");
        let mut cfg = Config::initial(&base);
        cfg.paths.data_dir = base.join("data");
        junction(&cfg.paths.data_dir.join(DEFAULT_TITLE), &outside);
        refused(backup_tequila_profile(&base, &cfg).map(|_| 0));
        assert_eq!(fs::read(outside.join("mods/a.txt")).unwrap(), b"private");
    }

    #[test]
    fn vk_backup_keeps_the_private_and_the_active_bindings() {
        let tmp = tempfile::tempdir().unwrap();
        let active = tmp.path().join("game/bindings.ini");
        fs::create_dir_all(active.parent().unwrap()).unwrap();
        fs::write(&active, b"A = Space\n").unwrap();
        let base = tmp.path().join("base");
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("bindings.ini"), b"A = Enter\n").unwrap();
        let mut cfg = Config::initial(&base);
        cfg.paths.bindings = active;
        let backup = backup_tequila_profile(&base, &cfg).unwrap();
        assert_eq!(fs::read(backup.join("bindings.ini")).unwrap(), b"A = Enter\n");
        assert_eq!(fs::read(backup.join("active-bindings.ini")).unwrap(), b"A = Space\n");
    }

    #[test]
    fn compatible_shaders_detected_without_ready_markers() {
        let tmp = tempfile::tempdir().unwrap();
        let old_inst = tmp.path().join("tequila-old");
        let new_inst = tmp.path().join("tequila-dev");
        let old_native = old_inst.join("native");
        let old_pc = old_inst.join("cache").join("pipelines").join("pc");
        fs::create_dir_all(&old_native).unwrap();
        fs::create_dir_all(&old_pc).unwrap();
        fs::write(old_inst.join("tequila.exe"), b"OLD").unwrap();
        fs::create_dir_all(&new_inst).unwrap();
        fs::write(new_inst.join("tequila.exe"), b"NEW").unwrap();

        let pack_bytes = b"HUSTLER2_VALID_PACK_DATA".to_vec();
        fs::write(old_native.join("render.pack"), &pack_bytes).unwrap();
        fs::write(
            old_native.join("render.pack.from"),
            format!("{} nvidia-32 1 {} abcdef\n", crate::native::BUILD, pack_bytes.len()),
        )
        .unwrap();
        fs::write(old_native.join("render.pipelines"), b"VICPSOS1_LIST").unwrap();
        fs::write(old_native.join("render.pipelines.from"), b"12").unwrap();

        let mut head = [0u8; NATIVE_PIPELINE_HEAD_LEN];
        head[..8].copy_from_slice(NATIVE_PIPELINE_CACHE_TAG);
        let mut bin = head.to_vec();
        bin.extend_from_slice(b"BLOB_DATA");
        let mut list = head.to_vec();
        list.extend_from_slice(b"LIST_DATA");
        fs::write(old_pc.join("pipelines.bin"), &bin).unwrap();
        fs::write(old_pc.join("pipelines.list"), &list).unwrap();
        fs::write(old_pc.join("ready-deadbeef.bin"), b"SKIP_ME").unwrap();
        fs::write(old_pc.join("finished-deadbeef.bin"), b"SKIP_ME").unwrap();

        // Wrong build hash is rejected.
        let bad_dir = tmp.path().join("bad-native");
        fs::create_dir_all(&bad_dir).unwrap();
        fs::write(bad_dir.join("render.pack"), &pack_bytes).unwrap();
        fs::write(bad_dir.join("render.pack.from"), format!("deadbeef nvidia-32 1 {}\n", pack_bytes.len())).unwrap();
        assert!(is_compatible_native_pack(&bad_dir).is_none());

        // Interactive preview detects compatible shaders.
        let new_data = new_inst.join("data");
        let new_cache = new_inst.join("cache");
        let preview = inspect_tequila_install(&new_inst, &new_data, Some(&new_inst), Some(&new_cache), Some(&old_inst));
        assert!(preview.has_compatible_shaders);
        assert_eq!(preview.shader_files, 6); // render.pack, .from, render.pipelines, .from, pipelines.bin, pipelines.list
        assert!(preview.shader_summary.contains("Native pack"));
        assert!(preview.shader_summary.contains("Native pipelines"));
    }
}
