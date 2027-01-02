//! Profile exchange never saves game files. Only selecting the result applies it.
use crate::{
    bindings,
    config::{Config, LaunchOptions},
    process, report,
    settings::{self, Values},
    share,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{fs, io::Read, path::Path};

const FORMAT: &str = "tequila-profile";
const MAX_BYTES: u64 = 1 << 20;

#[derive(Deserialize, Serialize)]
pub struct Profile {
    name: String,
    launch: Map<String, Value>,
    game: Values,
    keys: Map<String, Value>,
}

#[derive(Deserialize, Serialize)]
struct File {
    format: String,
    version: u32,
    profile: Profile,
}

// No comments, command lines, paths or arbitrary environment variables.
fn portable_debug(text: &str) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    let catalog: Vec<Value> =
        serde_json::from_str(include_str!("../../src/debug-variables.json")).unwrap_or_default();
    let known: std::collections::HashSet<_> = catalog
        .iter()
        .filter_map(|row| row["name"].as_str())
        .collect();
    process::debug_vars(text)
        .active
        .into_iter()
        .filter(|(k, v)| {
            known.contains(k.as_str())
                && !k.split('_').any(|part| {
                    matches!(
                        part,
                        "PATH"
                            | "FILE"
                            | "DIR"
                            | "TOKEN"
                            | "SECRET"
                            | "KEY"
                            | "DUMP"
                            | "EXE"
                            | "URL"
                    )
                })
                && v.len() <= 32
                && (v.parse::<f64>().is_ok_and(f64::is_finite)
                    || matches!(v.as_str(), "on" | "off" | "true" | "false" | "auto"))
        })
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn verified_launch(input: &Map<String, Value>) -> Result<LaunchOptions> {
    let launch = serde_json::from_value(Value::Object(input.clone()))
        .context("Invalid profile launch options")?;
    let config = Config {
        launch,
        ..Config::default()
    };
    config.validate()?;
    Ok(config.launch)
}

fn clean(mut p: Profile) -> Result<Profile> {
    p.name = p.name.trim().to_owned();
    ensure!(
        !p.name.is_empty()
            && p.name.encode_utf16().count() <= 40
            && !p.name.chars().any(char::is_control),
        "Invalid profile name"
    );
    p.launch.retain(|k, _| {
        !matches!(
            k.as_str(),
            "mfgUnlocker" | "ultimateEdition" | "viceCityPack" | "allowDevUpdates" | "prepareMode"
        ) && !k.ends_with("Reviewed")
    });
    if let Some(Value::String(text)) = p.launch.get_mut("debugVars") {
        *text = portable_debug(text);
    }
    let launch = verified_launch(&p.launch)?;
    let checked = serde_json::to_value(launch)?;
    p.launch.retain(|k, _| checked.get(k).is_some());
    for (key, value) in &mut p.launch {
        *value = checked[key.as_str()].clone();
    }
    p.game = settings::shareable_keys()
        .filter_map(|k| {
            let v = p.game.get(k)?;
            settings::valid_choice(k, v).then(|| (k.to_owned(), v.clone()))
        })
        .collect();
    p.keys.retain(|k, _| {
        !matches!(
            k.as_str(),
            "others" | "extraLines" | "extraKeys" | "warnings"
        )
    });
    let keys =
        bindings::validate_and_normalize(serde_json::from_value(Value::Object(p.keys.clone()))?)?;
    let checked = serde_json::to_value(keys)?;
    p.keys.retain(|k, _| checked.get(k).is_some());
    for (key, value) in &mut p.keys {
        *value = checked[key.as_str()].clone();
    }
    ensure!(
        !p.launch.is_empty() || !p.game.is_empty() || !p.keys.is_empty(),
        "No compatible profile settings found"
    );
    Ok(p)
}

pub fn copy(base: &Path, profile: Profile) -> Result<()> {
    let file = File {
        format: FORMAT.into(),
        version: 1,
        profile: clean(profile)?,
    };
    let bytes = serde_json::to_vec_pretty(&file)?;
    ensure!(bytes.len() as u64 <= MAX_BYTES, "Profile exceeds 1 MiB");
    // A file drop needs a stable path after closing the dialog or launcher.
    let path = base
        .join("cache")
        .join("profile-share")
        .join("Tequila-profile.json");
    settings::atomic_write(&path, &bytes)?;
    report::copy_file_to_clipboard(&path)
}

pub fn read(path: &Path, mut current: Profile) -> Result<Profile> {
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json")),
        "Choose a Tequila JSON file"
    );
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_BYTES, "Profile exceeds 1 MiB");
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    let doc: Value = serde_json::from_slice(bytes).context("Invalid JSON file")?;
    match doc["format"].as_str() {
        Some(FORMAT) => {
            let file: File = serde_json::from_value(doc).context("Invalid Tequila profile")?;
            ensure!(file.version == 1, "Unsupported profile version");
            let p = clean(file.profile)?;
            current.name = p.name;
            for (key, value) in p.launch {
                if let Some(slot) = current.launch.get_mut(&key) {
                    *slot = value;
                }
            }
            current.game.extend(p.game);
            current.keys.extend(p.keys);
        }
        Some("tequila-settings") => {
            let old = share::parse(bytes)?;
            ensure!(
                old.launch.keys().any(|k| current.launch.contains_key(k))
                    || settings::shareable_keys().any(|k| old.settings.contains_key(k)),
                "No compatible settings found"
            );
            let (options, _) =
                share::merge_launch(&verified_launch(&current.launch)?, &old.launch)?;
            let merged = serde_json::to_value(options)?;
            for (key, value) in &mut current.launch {
                if let Some(v) = merged.get(key.as_str()) {
                    *value = v.clone();
                }
            }
            current.game.extend(share::settings_changes(&old.settings));
            current.name = path
                .file_stem()
                .and_then(|n| n.to_str())
                .unwrap_or("Imported")
                .trim()
                .chars()
                .take(40)
                .collect();
        }
        _ => anyhow::bail!("Choose a Tequila profile or settings export (.json)"),
    }
    verified_launch(&current.launch)?;
    Ok(current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    pub(super) fn active() -> Profile {
        serde_json::from_value(json!({
            "name":"Default",
            "launch":{"engine":"native","resolution":"2560x1440","amdFoliageFix":true,
                "frameCap":"off","console":"series-x","mipBias":"stable","debugVars":"LARP_PC_TURN_SMOOTH=0\n# note\nLARP_PRIVATE_FILE=C:\\private"},
            "game":{"upscaler":"fsr","darkening_strength":"99%","screenshot_folder":"private"},
            "keys":{"invertY":true,"extraLines":["private"]}
        })).unwrap()
    }

    #[test]
    fn portable_file_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("profile.json");
        let p = clean(active()).unwrap();
        let data = serde_json::to_string(&File {
            format: FORMAT.into(),
            version: 1,
            profile: p,
        })
        .unwrap();
        assert!(!data.contains("private") && !data.contains("note"));
        fs::write(&path, data).unwrap();
        let mut current = active();
        current.game.clear();
        current.launch.insert("amdFoliageFix".into(), json!(false));
        current.keys.insert("invertY".into(), json!(false));
        let other = read(&path, current).unwrap();
        assert_eq!(other.launch["amdFoliageFix"], true);
        assert_eq!(other.game["darkening_strength"], "99%");
        assert_eq!(other.keys["invertY"], true);
        assert_eq!(other.launch["debugVars"], "LARP_PC_TURN_SMOOTH=0");
        for bad in [
            r#"{"format":"tequila-profile","version":2}"#,
            r#"{"format":"tequila-settings","version":1}"#,
            "[]",
        ] {
            fs::write(&path, bad).unwrap();
            assert!(read(&path, active()).is_err());
        }
    }

    #[test]
    fn legacy_settings_keep_local_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("optimized.json");
        fs::write(&path,serde_json::to_vec(&json!({
            "format":"tequila-settings","version":1,"tequila":"1.1.0",
            "launch":{"console":"series-s","frameCap":"60","resolution":"1920x1080","amdFoliageFix":false},
            "settings":{"upscaler":"dlss","upscaler_mode":"balanced"}
        })).unwrap()).unwrap();
        let other = read(&path, active()).unwrap();
        assert_eq!(other.launch["console"], "series-s");
        assert_eq!(other.launch["frameCap"], "60");
        assert_eq!(other.launch["resolution"], "2560x1440");
        assert_eq!(other.launch["amdFoliageFix"], true);
        assert_eq!(other.game["upscaler"], "dlss");
        assert_eq!(other.keys["invertY"], true);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
