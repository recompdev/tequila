//! Settings files players can pass to each other: the title's graphics
//! settings (`settings.ini`) and the launcher's launch options, in one JSON
//! file. Paths, the display (resolution, HDR calibration, gamma), owned
//! content and one-time review flags stay on each PC.

use std::{fs, path::Path};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::config::{Config, LaunchOptions};
use crate::settings::{self, Values};

const FORMAT: &str = "tequila-settings";
const VERSION: u32 = 1;
const MAX_FILE_BYTES: u64 = 1 << 20;
const MAX_SETTINGS: usize = 1000;

/// Launch options that describe this PC rather than a taste: the display,
/// what the player owns, a local path, where updates come from and one-time
/// migration flags.
const LOCAL_LAUNCH: &[&str] = &[
    "engine",
    "prepareMode",
    "texturePolicy",
    "quadPrewarm",
    "rainBarriers",
    "lazyPipelines",
    "resolution",
    "display",
    "ultrawide",
    "amdFoliageFix",
    "rdna2ShadowFix",
    "fsrFgMotion",
    "waterSparkles",
    "memoryGovernor",
    "ultimateEdition",
    "viceCityPack",
    "mfgUnlocker",
    "xemfgStandalone",
    "fgBeforeXemfg",
    "fgWithOptiscaler",
    "dlssInt8FgEngine",
    "allowDevUpdates",
    "journal",
    "debugVars",
    "prewarmReviewed",
    "workersReviewed",
    "weatherFixReviewed",
    "consoleReviewed",
    "devUpdatesReviewed",
    "leftClassic",
    "gdeflateCacheMode",
    "amdAgs",
];

/// `settings.ini` keys tied to the monitor.
const LOCAL_SETTINGS: &[&str] = &[
    "resolution",
    "display_mode",
    "hdr",
    "hdr_peak_brightness",
    "hdr_black_level",
    "hdr_brightness",
    "hdr_paper_white",
    "gamma",
];

#[derive(Debug, Deserialize, Serialize)]
pub struct SettingsFile {
    pub format: String,
    pub version: u32,
    /// The Tequila version that wrote the file, for the reader's information.
    #[serde(default)]
    pub tequila: String,
    #[serde(default)]
    pub launch: Map<String, Value>,
    #[serde(default)]
    pub settings: Values,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Imported {
    pub config: Config,
    pub values: Values,
    pub launch_count: usize,
    pub settings_count: usize,
    pub tequila: String,
}

fn launch_map(launch: &LaunchOptions) -> Result<Map<String, Value>> {
    match serde_json::to_value(launch)? {
        Value::Object(map) => Ok(map),
        _ => bail!("Launch options are not an object"),
    }
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 96
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

fn valid_value(value: &str) -> bool {
    value.len() <= 256 && !value.chars().any(|c| c.is_control() || c == ';' || c == '#')
}

pub fn build(launch: &LaunchOptions, values: &Values) -> Result<SettingsFile> {
    let mut map = launch_map(launch)?;
    for key in LOCAL_LAUNCH {
        map.remove(*key);
    }
    let shareable: Vec<_> = settings::shareable_keys().collect();
    let settings = values
        .iter()
        .filter(|(key, value)| {
            shareable.contains(&key.as_str())
                && !LOCAL_SETTINGS.contains(&key.as_str())
                && value.as_str() != settings::DEFAULT
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    Ok(SettingsFile {
        format: FORMAT.into(),
        version: VERSION,
        tequila: env!("CARGO_PKG_VERSION").into(),
        launch: map,
        settings,
    })
}

pub fn export(path: &Path, data_dir: &Path, launch: &LaunchOptions) -> Result<()> {
    let file = build(launch, &settings::load(data_dir)?)?;
    let mut bytes = serde_json::to_vec_pretty(&file)?;
    bytes.push(b'\n');
    settings::atomic_write(path, &bytes)
}

pub fn read(path: &Path) -> Result<SettingsFile> {
    let size = fs::metadata(path)
        .with_context(|| format!("Reading {}", path.display()))?
        .len();
    ensure!(size <= MAX_FILE_BYTES, "This file is too large to be a Tequila settings file");
    let bytes = fs::read(path).with_context(|| format!("Reading {}", path.display()))?;
    parse(&bytes)
}

pub fn parse(bytes: &[u8]) -> Result<SettingsFile> {
    let file: SettingsFile = serde_json::from_slice(bytes)
        .context("This is not a Tequila settings file")?;
    ensure!(file.format == FORMAT, "This is not a Tequila settings file");
    ensure!(
        file.version <= VERSION,
        "This settings file comes from a newer Tequila. Update Tequila to import it"
    );
    ensure!(file.settings.len() <= MAX_SETTINGS, "This settings file has too many entries");
    for (key, value) in &file.settings {
        ensure!(
            valid_key(key) && valid_value(value),
            "This settings file has an invalid entry: {key}"
        );
    }
    Ok(file)
}

/// The launch options after an import: only keys this launcher knows, of the
/// same kind, and never [`LOCAL_LAUNCH`]. Returns the options and how many
/// were taken.
pub fn merge_launch(current: &LaunchOptions, incoming: &Map<String, Value>) -> Result<(LaunchOptions, usize)> {
    let mut map = launch_map(current)?;
    let mut taken = 0;
    for (key, value) in incoming {
        if LOCAL_LAUNCH.contains(&key.as_str()) {
            continue;
        }
        let Some(slot) = map.get_mut(key) else { continue };
        let same_kind = matches!(
            (&*slot, value),
            (Value::Bool(_), Value::Bool(_))
                | (Value::String(_), Value::String(_))
                | (Value::Number(_), Value::Number(_))
                | (Value::Null, Value::Number(_) | Value::String(_) | Value::Null)
                | (Value::Number(_) | Value::String(_), Value::Null)
        );
        if same_kind && *slot != *value {
            *slot = value.clone();
            taken += 1;
        }
    }
    let options: LaunchOptions =
        serde_json::from_value(Value::Object(map)).context("This settings file has invalid launch options")?;
    Ok((options, taken))
}

/// The `settings.ini` changes of an import: every shareable key takes the
/// file's value, or `default` when the file leaves it out (it was at its
/// default on the PC that wrote it). Display keys and values this launcher
/// does not know are left as they are.
pub fn settings_changes(incoming: &Values) -> Values {
    settings::shareable_keys()
        .filter(|key| !LOCAL_SETTINGS.contains(key))
        .filter_map(|key| match incoming.get(key) {
            // (A file of v1.1.0 or before has the side alone.)
            None if key == "panel_corner" && incoming.contains_key("panel_side") => {
                settings::corner_of_side(&incoming["panel_side"]).map(|corner| (key.to_owned(), corner.to_owned()))
            }
            Some(value) if settings::valid_choice(key, value) => Some((key.to_owned(), value.clone())),
            Some(_) => None,
            None => Some((key.to_owned(), settings::DEFAULT.to_owned())),
        })
        .collect()
}

/// Imports `path`: backs up the launcher config to
/// `launcher-config-before-import.json` and `settings.ini` to
/// `settings-old.ini`, then writes both.
pub fn import(base: &Path, path: &Path, data_dir: &Path, config: Config) -> Result<Imported> {
    let file = read(path)?;
    let (launch, launch_count) = merge_launch(&config.launch, &file.launch)?;
    let mut next = config.clone();
    next.launch = launch;
    next.validate()?;

    let current = settings::load(data_dir)?;
    let changes = settings_changes(&file.settings);
    let settings_count = changes
        .iter()
        .filter(|(key, value)| current.get(*key).map_or(value.as_str() != settings::DEFAULT, |now| now != *value))
        .count();

    let mut backup = serde_json::to_vec_pretty(&config)?;
    backup.push(b'\n');
    settings::atomic_write(&base.join("launcher-config-before-import.json"), &backup)?;
    let mut values = settings::save_with_backup(data_dir, &changes)?;
    if settings::take_over_rr_force(data_dir, &mut next.launch)? {
        values = settings::load(data_dir)?;
    }
    next.save(base)?;
    Ok(Imported {
        config: next,
        values,
        launch_count,
        settings_count,
        tequila: file.tequila,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(pairs: &[(&str, &str)]) -> Values {
        pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect()
    }

    #[test]
    fn export_leaves_out_this_pc() {
        let mut launch = LaunchOptions::default();
        launch.resolution = "3840x2160".into();
        launch.rt = "software".into();
        launch.mfg_unlocker = "C:\\Users\\me\\mfg.dll".into();
        let file = build(
            &launch,
            &values(&[("upscaler", "dlss"), ("hdr", "on"), ("frame_generation", "2x"), ("reflex", "default")]),
        )
        .unwrap();
        assert_eq!(file.format, FORMAT);
        assert_eq!(file.launch["rt"], "software");
        for key in LOCAL_LAUNCH {
            assert!(!file.launch.contains_key(*key), "{key}");
        }
        assert_eq!(file.settings, values(&[("frame_generation", "2x"), ("upscaler", "dlss")]));
    }

    #[test]
    fn round_trip_keeps_local_values() {
        let mut theirs = LaunchOptions::default();
        theirs.rt = "software".into();
        theirs.subrender_workers = 8;
        theirs.async_compute = false;
        theirs.resolution = "1920x1080".into();
        let file = build(&theirs, &values(&[("upscaler", "fsr"), ("hdr", "off"), ("reflex", "boost")])).unwrap();
        let bytes = serde_json::to_vec(&file).unwrap();
        let parsed = parse(&bytes).unwrap();

        let mut mine = LaunchOptions::default();
        mine.resolution = "3840x2160".into();
        let (merged, taken) = merge_launch(&mine, &parsed.launch).unwrap();
        assert_eq!(merged.rt, "software");
        assert_eq!(merged.subrender_workers, 8);
        assert!(!merged.async_compute);
        assert_eq!(merged.resolution, "3840x2160");
        assert_eq!(taken, 3);

        let changes = settings_changes(&parsed.settings);
        assert_eq!(changes["upscaler"], "fsr");
        assert_eq!(changes["reflex"], "boost");
        assert_eq!(changes["frame_generation"], settings::DEFAULT);
        for key in LOCAL_SETTINGS {
            assert!(!changes.contains_key(*key), "{key}");
        }
        for key in changes.keys() {
            assert!(settings::shareable_keys().any(|k| k == key), "{key}");
        }
    }

    #[test]
    fn an_older_files_side_of_the_overlay_is_its_corner() {
        assert_eq!(settings_changes(&values(&[("panel_side", "right")]))["panel_corner"], "top-right");
        assert!(!settings_changes(&values(&[("panel_side", "up")])).contains_key("panel_corner"));
        let both = values(&[("panel_side", "right"), ("panel_corner", "bottom-left")]);
        assert_eq!(settings_changes(&both)["panel_corner"], "bottom-left");
        assert_eq!(settings_changes(&values(&[]))["panel_corner"], settings::DEFAULT);
    }

    #[test]
    fn skips_values_this_launcher_does_not_know() {
        let changes = settings_changes(&values(&[("upscaler", "magic"), ("not_a_key", "1")]));
        assert!(!changes.contains_key("upscaler"));
        assert!(!changes.contains_key("not_a_key"));
    }

    #[test]
    fn rejects_foreign_and_unsafe_files() {
        assert!(parse(b"{}").is_err());
        assert!(parse(br#"{"format":"other","version":1}"#).is_err());
        assert!(parse(br#"{"format":"tequila-settings","version":99}"#).is_err());
        assert!(parse(br#"{"format":"tequila-settings","version":1,"settings":{"a\nb":"1"}}"#).is_err());
        assert!(parse(br#"{"format":"tequila-settings","version":1,"settings":{"hdr":"on\n[x]"}}"#).is_err());
        assert!(parse(br#"{"format":"tequila-settings","version":1,"settings":{"upscaler":"dlss"}}"#).is_ok());
    }

    #[test]
    fn ignores_unknown_and_mismatched_launch_keys() {
        let mine = LaunchOptions::default();
        let mut incoming = Map::new();
        incoming.insert("nope".into(), Value::Bool(true));
        incoming.insert("vsync".into(), Value::String("yes".into()));
        incoming.insert("mfgUnlocker".into(), Value::String("C:\\evil.dll".into()));
        let (merged, taken) = merge_launch(&mine, &incoming).unwrap();
        assert_eq!(taken, 0);
        assert_eq!(merged, mine);
    }

    #[test]
    fn a_shared_file_never_changes_where_updates_come_from() {
        for allow in [false, true] {
            let mine = LaunchOptions { allow_dev_updates: allow, ..LaunchOptions::default() };
            let incoming = Map::from_iter([("allowDevUpdates".to_owned(), Value::Bool(!allow))]);
            assert_eq!(merge_launch(&mine, &incoming).unwrap(), (mine, 0));
        }
    }

    #[test]
    fn import_backs_up_and_keeps_this_pcs_display() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("base");
        let data = dir.path().join("data");
        fs::create_dir_all(data.join("7952987A")).unwrap();
        fs::create_dir_all(&base).unwrap();
        let before = "hdr=on\r\nupscaler=dlss\r\nframe_generation=2x\r\n";
        fs::write(settings::path(&data), before).unwrap();

        let mut theirs = LaunchOptions::default();
        theirs.rt = "off".into();
        let file = build(&theirs, &values(&[("upscaler", "fsr"), ("reflex", "boost"), ("hdr", "off")])).unwrap();
        let shared = dir.path().join("friend.json");
        fs::write(&shared, serde_json::to_vec(&file).unwrap()).unwrap();

        let imported = import(&base, &shared, &data, Config::default()).unwrap();
        assert_eq!(imported.config.launch.rt, "off");
        assert_eq!(imported.values.get("upscaler").map(String::as_str), Some("fsr"));
        assert_eq!(imported.values.get("reflex").map(String::as_str), Some("boost"));
        assert_eq!(imported.values.get("hdr").map(String::as_str), Some("on"));
        assert_ne!(imported.values.get("frame_generation").map(String::as_str), Some("2x"));
        assert_eq!(
            fs::read_to_string(settings::path(&data).with_file_name("settings-old.ini")).unwrap(),
            before
        );
        assert!(base.join("launcher-config-before-import.json").is_file());
        let saved: Config = serde_json::from_slice(&fs::read(base.join("launcher-config.json")).unwrap()).unwrap();
        assert_eq!(saved.launch.rt, "off");
    }

    #[test]
    fn export_and_import_keep_display_monitor_local() {
        let mut theirs = LaunchOptions::default();
        theirs.display = "3".into();
        let file = build(&theirs, &Values::new()).unwrap();
        assert!(!file.launch.contains_key("display"));

        let mut mine = LaunchOptions::default();
        mine.display = "2".into();
        let incoming = Map::from_iter([("display".to_owned(), Value::String("4".into()))]);
        let (merged, taken) = merge_launch(&mine, &incoming).unwrap();
        assert_eq!(taken, 0);
        assert_eq!(merged.display, "2");
    }
}
