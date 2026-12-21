use std::{
    env, fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::{bindings, config::Config};

const DEFAULT_TITLE: &str = "7952987A";

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VodkaImportOptions {
    pub saves: bool,
    pub settings: bool,
    pub bindings: bool,
    pub launcher_options: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VodkaProfilePreview {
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
pub struct VodkaImportReport {
    pub files_copied: u64,
    pub backup_path: PathBuf,
    pub imported_sections: Vec<String>,
    pub config: Config,
}

/// Default `%APPDATA%\app.skuza.vodka` profile folder (or `F:\UserData\vodka-launcher` if present).
pub fn default_vodka_dir() -> Option<PathBuf> {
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

/// Resolves the VODKA profile root and its `data` folder from either a profile root
/// (containing `launcher-config.json` / `data\`) or a direct `data\` folder.
fn resolve_vodka_layout(input: &Path) -> (PathBuf, PathBuf, Option<Config>) {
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
    vodka_cfg: Option<&Config>,
) -> Option<PathBuf> {
    if let Some(cfg) = vodka_cfg {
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
    parts.push(format!("{} workers", l.subrender_workers));
    parts.join(" · ")
}

/// Inspects a VODKA profile folder (read-only) and returns a preview of everything available to import.
pub fn inspect_vodka_profile(
    tequila_base: &Path,
    tequila_data_dir: &Path,
    custom_dir: Option<&Path>,
) -> VodkaProfilePreview {
    let auto_detected = custom_dir.is_none();
    let candidate = custom_dir
        .map(Path::to_owned)
        .or_else(default_vodka_dir)
        .unwrap_or_default();

    if candidate.as_os_str().is_empty() || !candidate.is_dir() {
        return VodkaProfilePreview {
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

    let (source_dir, data_dir, vodka_cfg) = resolve_vodka_layout(&candidate);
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

    let bindings_path = locate_bindings_ini(&source_dir, &data_dir, vodka_cfg.as_ref());
    let has_bindings_ini = bindings_path.is_some();
    let has_launcher_config = vodka_cfg.is_some();
    let detected_game_dir = vodka_cfg
        .as_ref()
        .filter(|c| !c.paths.game_dir.as_os_str().is_empty())
        .map(|c| c.paths.game_dir.to_string_lossy().into_owned());
    let detected_cache_dir = vodka_cfg
        .as_ref()
        .filter(|c| !c.paths.cache_dir.as_os_str().is_empty())
        .map(|c| c.paths.cache_dir.to_string_lossy().into_owned());
    let detected_options_summary = vodka_cfg
        .as_ref()
        .map(summarize_launch_options)
        .unwrap_or_default();

    let found = !same_as_current
        && (save_files > 0 || has_settings_ini || has_bindings_ini || has_launcher_config);

    VodkaProfilePreview {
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

fn copy_tree_clean(from: &Path, to: &Path) -> Result<u64> {
    fs::create_dir_all(to)
        .with_context(|| format!("Creating directory {}", to.display()))?;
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
        if entry.file_type()?.is_dir() {
            copied += copy_tree_clean(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target).with_context(|| {
                format!("Copying {} to {}", entry.path().display(), target.display())
            })?;
            copied += 1;
        }
    }
    Ok(copied)
}

fn timestamp_slug() -> String {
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
    format!("{y:04}{m:02}{d:02}-{hh:02}{mm:02}{ss:02}")
}

fn backup_tequila_profile(tequila_base: &Path, current_config: &Config) -> Result<PathBuf> {
    let stamp = timestamp_slug();
    let mut backup_dir = tequila_base.join(format!("backup-before-vodka-import-{stamp}"));
    let mut n = 1u32;
    while backup_dir.exists() {
        backup_dir = tequila_base.join(format!("backup-before-vodka-import-{stamp}-{n}"));
        n += 1;
    }
    fs::create_dir_all(&backup_dir)
        .with_context(|| format!("Creating backup folder {}", backup_dir.display()))?;

    let cfg_file = tequila_base.join("launcher-config.json");
    if cfg_file.is_file() {
        fs::copy(&cfg_file, backup_dir.join("launcher-config.json"))?;
    }

    let existing_bindings = bindings::resolve_path(
        &current_config.paths.bindings,
        &current_config.paths.game_dir,
        tequila_base,
    );
    if existing_bindings.is_file() {
        fs::copy(&existing_bindings, backup_dir.join("bindings.ini"))?;
    }

    let teq_data = if current_config.paths.data_dir.as_os_str().is_empty() {
        tequila_base.join("data")
    } else {
        current_config.paths.data_dir.clone()
    };
    if teq_data.is_dir() {
        for title in title_dirs(&teq_data) {
            let src_title = teq_data.join(&title);
            let dst_title = backup_dir.join("data").join(&title);
            let settings_file = src_title.join("settings.ini");
            if settings_file.is_file() {
                fs::create_dir_all(&dst_title)?;
                fs::copy(&settings_file, dst_title.join("settings.ini"))?;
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

/// Selectively imports data from a VODKA profile into TEQUILA.
///
/// Guarantees:
/// - **Copy-only**: never writes to, renames, or deletes any file in `source_dir`.
/// - **Automatic backup**: backs up existing TEQUILA profile files into
///   `<tequila_base>/backup-before-vodka-import-<timestamp>` before writing anything.
/// - **Identity preserved**: never overwrites TEQUILA's `larpExe` (`tequila.exe`),
///   isolated `dataDir`, `shaderReplace`, or launcher `theme`.
pub fn import_from_vodka(
    tequila_base: &Path,
    mut current_config: Config,
    source_dir: &Path,
    options: &VodkaImportOptions,
) -> Result<VodkaImportReport> {
    ensure!(
        options.saves || options.settings || options.bindings || options.launcher_options,
        "Select at least one item to import from VODKA"
    );
    ensure!(
        source_dir.is_dir(),
        "VODKA folder does not exist: {}",
        source_dir.display()
    );

    let teq_data_dir = if current_config.paths.data_dir.as_os_str().is_empty() {
        tequila_base.join("data")
    } else {
        current_config.paths.data_dir.clone()
    };

    let (resolved_root, vodka_data_dir, vodka_cfg) = resolve_vodka_layout(source_dir);
    let teq_base_c = canonical_or_owned(tequila_base);
    let teq_data_c = canonical_or_owned(&teq_data_dir);
    let src_root_c = canonical_or_owned(&resolved_root);
    let src_data_c = canonical_or_owned(&vodka_data_dir);

    ensure!(
        src_root_c != teq_base_c && src_data_c != teq_data_c,
        "The selected folder is already TEQUILA's own profile folder"
    );

    let backup_path = backup_tequila_profile(tequila_base, &current_config)?;

    let mut files_copied = 0u64;
    let mut imported_sections = Vec::new();
    let titles = title_dirs(&vodka_data_dir);

    // 1. Game saves (`saves/` + `storage/` under each TitleID)
    if options.saves {
        let mut save_copied = 0u64;
        for title in &titles {
            let src_title = vodka_data_dir.join(title);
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
            let src_ini = vodka_data_dir.join(title).join("settings.ini");
            if src_ini.is_file() {
                let dst_title = teq_data_dir.join(title);
                fs::create_dir_all(&dst_title)?;
                fs::copy(&src_ini, dst_title.join("settings.ini")).with_context(|| {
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
    // so TEQUILA never mutates VODKA's original bindings file.
    if options.bindings
        && let Some(src_bindings) = locate_bindings_ini(&resolved_root, &vodka_data_dir, vodka_cfg.as_ref())
    {
        fs::create_dir_all(tequila_base)?;
        let dst_bindings = tequila_base.join("bindings.ini");
        if canonical_or_owned(&src_bindings) != canonical_or_owned(&dst_bindings) {
            fs::copy(&src_bindings, &dst_bindings).with_context(|| {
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
        && let Some(vcfg) = vodka_cfg
    {
        if !vcfg.paths.game_dir.as_os_str().is_empty() && vcfg.paths.game_dir.is_dir() {
            current_config.paths.game_dir = vcfg.paths.game_dir;
        }
        // The shader cache stays Tequila's own: adopting VODKA's cache folder
        // made Tequila write into VODKA's profile, and clearing one cleared both.
        if current_config.paths.cache_dir.as_os_str().is_empty() {
            current_config.paths.cache_dir = tequila_base.join("cache");
        }

        // Preserve TEQUILA's isolated dataDir (ensure non-empty)
        if current_config.paths.data_dir.as_os_str().is_empty() {
            current_config.paths.data_dir = teq_data_dir.clone();
        }

        // Merge launch options with TEQUILA's safety invariants
        let mut launch = vcfg.launch;
        launch.subrender_workers = launch.subrender_workers.clamp(5, 8);
        if launch.rt != "hardware" {
            launch.rt = "hardware".into();
        }
        current_config.launch = launch;
        // Note: current_config.paths.larp_exe, current_config.paths.shader_replace,
        // current_config.paths.data_dir, current_config.paths.cache_dir and
        // current_config.theme are intentionally untouched!

        imported_sections.push("Game paths & launch options".to_owned());
    }

    if imported_sections.is_empty() {
        bail!("None of the selected items were found in {}", source_dir.display());
    }

    current_config.save(tequila_base)?;

    Ok(VodkaImportReport {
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
        let vodka_root = tmp.path().join("app.skuza.vodka");
        let vodka_data = vodka_root.join("data");
        let vodka_game = tmp.path().join("GameDir");
        let vodka_cache = tmp.path().join("SharedCache");
        fs::create_dir_all(&vodka_game).unwrap();
        fs::create_dir_all(&vodka_cache).unwrap();

        let save_slot = vodka_data
            .join(DEFAULT_TITLE)
            .join("saves")
            .join("0009000000000001")
            .join("t")
            .join("SARC0001~slot");
        let storage_dir = vodka_data.join(DEFAULT_TITLE).join("storage").join("slot0");
        fs::create_dir_all(&save_slot).unwrap();
        fs::create_dir_all(&storage_dir).unwrap();
        fs::write(save_slot.join("save.dat"), b"STORY_SAVE_BYTES").unwrap();
        fs::write(storage_dir.join("profile.bin"), b"STORAGE_BYTES").unwrap();
        fs::write(
            vodka_data.join(DEFAULT_TITLE).join("settings.ini"),
            b"[picture]\nhdr = on\n",
        )
        .unwrap();
        fs::write(vodka_root.join("bindings.ini"), b"[mouse]\nsensitivity = 1.5\n").unwrap();

        let vodka_cfg = Config {
            paths: Paths {
                game_dir: vodka_game.clone(),
                larp_exe: tmp.path().join("vodka.exe"),
                data_dir: vodka_data.clone(),
                cache_dir: vodka_cache.clone(),
                bindings: vodka_root.join("bindings.ini"),
                shader_replace: tmp.path().join("vodka-shaders"),
            },
            launch: LaunchOptions {
                console: "series-x".into(),
                ultrawide: true,
                mip_bias: Some(-0.6),
                kept_mips_mb: Some(2048),
                subrender_workers: 8,
                ..LaunchOptions::default()
            },
            theme: Theme {
                preset: "obsidian".into(),
                colors: Default::default(),
            },
            ..Config::default()
        };
        vodka_cfg.save(&vodka_root).unwrap();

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
            launch: LaunchOptions::default(),
            theme: Theme::default(), // sunset (default theme)
            ..Config::default()
        };
        teq_cfg.save(&teq_base).unwrap();

        // 1. Inspect (read-only)
        let preview = inspect_vodka_profile(&teq_base, &teq_data, Some(&vodka_root));
        assert!(preview.found);
        assert!(!preview.same_as_current);
        assert_eq!(preview.save_slots, 1);
        assert_eq!(preview.save_files, 2);
        assert!(preview.has_settings_ini);
        assert!(preview.has_bindings_ini);
        assert!(preview.has_launcher_config);
        assert!(preview.detected_options_summary.contains("Series X"));

        // 2. Import all 4 sections
        let report = import_from_vodka(
            &teq_base,
            teq_cfg,
            &vodka_root,
            &VodkaImportOptions {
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

        // Verify VODKA paths & options were imported
        assert_eq!(report.config.paths.game_dir, vodka_game);
        assert_eq!(report.config.paths.cache_dir, teq_base.join("cache"));
        assert_eq!(report.config.launch.console, "series-x");
        assert!(report.config.launch.ultrawide);
        assert_eq!(report.config.launch.mip_bias, Some(-0.6));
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

        // Verify VODKA source files are completely untouched (copy-only!)
        assert_eq!(
            fs::read(save_slot.join("save.dat")).unwrap(),
            b"STORY_SAVE_BYTES"
        );
        assert_eq!(
            fs::read(vodka_root.join("bindings.ini")).unwrap(),
            b"[mouse]\nsensitivity = 1.5\n"
        );
        assert_eq!(
            fs::read(vodka_data.join(DEFAULT_TITLE).join("settings.ini")).unwrap(),
            b"[picture]\nhdr = on\n"
        );
    }

    #[test]
    fn import_refuses_tequila_own_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let teq_base = tmp.path().join("app.tequila.launcher");
        let teq_data = teq_base.join("data");
        fs::create_dir_all(&teq_data).unwrap();
        let teq_cfg = Config::initial(&teq_base);
        let err = import_from_vodka(
            &teq_base,
            teq_cfg,
            &teq_base,
            &VodkaImportOptions {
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
        let vodka_root = tmp.path().join("app.skuza.vodka");
        let vodka_data = vodka_root.join("data");
        fs::create_dir_all(vodka_data.join(DEFAULT_TITLE).join("saves")).unwrap();
        fs::write(vodka_data.join(DEFAULT_TITLE).join("saves").join("s1.bin"), b"S1").unwrap();
        fs::write(vodka_data.join(DEFAULT_TITLE).join("settings.ini"), b"[picture]\ngamma = 10\n").unwrap();

        let teq_base = tmp.path().join("app.tequila.launcher");
        let teq_data = teq_base.join("data");
        fs::create_dir_all(&teq_data).unwrap();
        let mut teq_cfg = Config::initial(&teq_base);
        teq_cfg.paths.data_dir = teq_data.clone();
        teq_cfg.save(&teq_base).unwrap();

        let report = import_from_vodka(
            &teq_base,
            teq_cfg,
            &vodka_root,
            &VodkaImportOptions {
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
}
