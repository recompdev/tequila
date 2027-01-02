//! Settings of the two tools of the launch modes, OptiScaler and MFG-Unlocker, on the launcher's own page. They stay
//! where the tools keep them, `OptiScaler.ini` and `RTXMFG-Universal.json` beside the program of the chosen engine, so
//! what the tool's own menu changes is what the page shows next. One key is changed at a time, and all else in the file
//! stays as it is: comments, order, and whatever this launcher does not know.
//!
//! Only keys whose meaning is known are here. The rest is for the tools' menus.

use std::{collections::BTreeMap, path::Path};

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;

use crate::{config::Config, native, optiscaler_xefg, process, xemfg};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    OptiScaler,
    Unlocker,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Switch,
    /// From, to. Whole numbers only for the unlocker.
    Number(f64, f64),
    /// One of these, in the tool's own words.
    Choice(&'static [&'static str]),
    /// `true` or `false` in the unlocker's file. With a number there it passes over all of the file.
    Flag,
    /// The unlocker's `mode`: `dynamic`, or following the game.
    Dynamic,
}

struct Entry {
    /// The page's name: `opti.<section>.<key>` or `mfg.<key>`.
    id: &'static str,
    tool: Tool,
    kind: Kind,
}

const fn opti(id: &'static str, kind: Kind) -> Entry {
    Entry { id, tool: Tool::OptiScaler, kind }
}

const fn mfg(id: &'static str, kind: Kind) -> Entry {
    Entry { id, tool: Tool::Unlocker, kind }
}

const ENTRIES: &[Entry] = &[
    opti("opti.DLSSG.OverrideForceDMFG", Kind::Switch),
    opti("opti.DLSSG.ForceDMFG", Kind::Switch),
    opti("opti.DLSSG.FramerateTargetDMFG", Kind::Number(30.0, 1000.0)),
    opti("opti.Framerate.FramerateLimit", Kind::Number(0.0, 1000.0)),
    opti("opti.FrameGen.Overlap", Kind::Choice(&["off", "afterfirstframe", "aftercapture"])),
    // (Its section goes by the plugin's folder: optiscaler_plugin.h, "Settings".)
    opti("opti.Plugin.dlssg-to-xefg.UiInterpolation", Kind::Switch),
    opti("opti.Plugin.dlssg-to-xefg.CleanUiStrength", Kind::Number(0.0, 200.0)),
    opti("opti.Plugin.dlssg-to-xefg.SharperEdge", Kind::Switch),
    opti("opti.Sharpness.OverrideSharpness", Kind::Switch),
    opti("opti.Sharpness.Sharpness", Kind::Number(0.0, 1.0)),
    opti("opti.Sharpness.Shader", Kind::Choice(&["rcas", "da", "das", "baba", "opti"])),
    opti("opti.OutputScaling.Enabled", Kind::Switch),
    opti("opti.OutputScaling.Multiplier", Kind::Number(0.5, 3.0)),
    opti("opti.OutputScaling.Downscaler", Kind::Choice(&["0", "1", "4", "7"])),
    opti("opti.DLSS.RenderPresetOverride", Kind::Switch),
    opti("opti.Menu.OverlayMenu", Kind::Switch),
    opti("opti.Menu.ShowFps", Kind::Switch),
    opti("opti.Menu.FpsOverlayType", Kind::Choice(&["0", "1", "2", "3", "4", "5", "6", "7"])),
    opti("opti.Menu.FpsOverlayPos", Kind::Choice(&["0", "1", "2", "3", "4", "5", "6"])),
    opti("opti.Menu.FpsScale", Kind::Number(0.5, 3.0)),
    opti("opti.Menu.Scale", Kind::Number(0.5, 2.0)),
    opti("opti.Menu.DisableSplash", Kind::Switch),
    mfg("mfg.mode", Kind::Dynamic),
    mfg("mfg.dynamicTargetFrameRate", Kind::Number(30.0, 1000.0)),
    mfg("mfg.dynamicMaxMultiplier", Kind::Number(2.0, 6.0)),
    mfg("mfg.dlssgPreset", Kind::Choice(&["1", "2", "3"])),
    mfg("mfg.xemfgFrames", Kind::Number(2.0, 6.0)),
    // (0 and 1 are both what it does by itself; the same with 1 below.)
    mfg("mfg.xemfgStreamline", Kind::Choice(&["2"])),
    mfg("mfg.xemfgDynamic", Kind::Switch),
    mfg("mfg.xemfgTargetFps", Kind::Number(30.0, 1000.0)),
    mfg("mfg.xemfgRounding", Kind::Choice(&["0", "1", "2"])),
    mfg("mfg.xemfgAllow1x", Kind::Switch),
    mfg("mfg.xemfgTargetAsCap", Kind::Switch),
    mfg("mfg.latencyPacing", Kind::Choice(&["2"])),
    mfg("mfg.xemfgBlockHudless", Kind::Flag),
    mfg("mfg.reflexFrameLimitFps", Kind::Number(0.0, 1000.0)),
];

/// What the page gets. A key that is not in the file, or has OptiScaler's `auto`, is not in `values`.
#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct External {
    pub values: BTreeMap<&'static str, String>,
    pub optiscaler_file: String,
    pub unlocker_file: String,
}

/// `raw` as the page says it, whatever way the file has: `on`, `off` or a number. None: nothing the row could show.
fn shown(kind: Kind, raw: &str) -> Option<String> {
    match kind {
        Kind::Switch | Kind::Flag => match raw.to_ascii_lowercase().as_str() {
            "true" | "1" => Some("on".into()),
            "false" | "0" => Some("off".into()),
            _ => None,
        },
        // (A 0 below what the row has is how both tools write their own default.)
        Kind::Number(from, _) => raw.parse::<f64>().ok().filter(|n| n.is_finite() && (*n != 0.0 || from <= 0.0)).map(|n| n.to_string()),
        Kind::Choice(of) => of.iter().find(|word| word.eq_ignore_ascii_case(raw)).map(ToString::to_string),
        Kind::Dynamic => None,
    }
}

/// The page's `value` as `tool` writes it. None: the tool's own default.
fn written(entry: &Entry, value: &str) -> Result<Option<String>> {
    if value == "default" {
        return Ok(None);
    }
    let whole = entry.tool == Tool::Unlocker;
    Ok(Some(match entry.kind {
        Kind::Switch => match (value, whole) {
            ("on", false) => "true".into(),
            ("off", false) => "false".into(),
            ("on", true) => "1".into(),
            ("off", true) => "0".into(),
            _ => bail!("{} is on or off, not {value:?}", entry.id),
        },
        Kind::Flag | Kind::Dynamic => match value {
            "on" => "true".into(),
            "off" => "false".into(),
            _ => bail!("{} is on or off, not {value:?}", entry.id),
        },
        Kind::Choice(of) => {
            ensure!(of.contains(&value), "{} is one of {of:?}, not {value:?}", entry.id);
            value.into()
        }
        Kind::Number(from, to) => {
            let number = value.parse::<f64>().ok().filter(|n| (from..=to).contains(n));
            let number = number.filter(|n| !whole || n.fract() == 0.0);
            number.with_context(|| format!("{} is a number from {from} to {to}, not {value:?}", entry.id))?.to_string()
        }
    }))
}

fn folder(config: &Config) -> Result<std::path::PathBuf> {
    let root = process::runtime_dir(&config.paths.larp_exe)?;
    Ok(native::folder(&config.paths.larp_exe).filter(|dir| dir.is_dir()).unwrap_or(root))
}

pub fn load(config: &Config) -> External {
    folder(config).map(|dir| load_from(&dir)).unwrap_or_default()
}

fn load_from(dir: &Path) -> External {
    let (optiscaler, ini) = optiscaler_xefg::settings_file(dir);
    let (unlocker, map) = xemfg::settings_file(dir);
    let mut values = BTreeMap::new();
    for entry in ENTRIES {
        let raw = match entry.tool {
            Tool::OptiScaler => {
                let (section, key) = place(entry);
                ini.as_deref().and_then(|text| optiscaler_xefg::value(text, section, key))
            }
            Tool::Unlocker => map.get(place(entry).1).filter(|v| v.is_number() || v.is_boolean()).map(ToString::to_string),
        };
        if let Some(value) = raw.and_then(|raw| shown(entry.kind, &raw)) {
            values.insert(entry.id, value);
        }
    }
    match xemfg::own_mode(&map) {
        Some(xemfg::OwnMode::Dynamic) => drop(values.insert("mfg.mode", "on".into())),
        // Not to be set here, but it goes before the multiplier that is.
        Some(xemfg::OwnMode::Fixed(times)) => drop(values.insert("mfg.fixed", times.to_string())),
        None => {}
    }
    External { values, optiscaler_file: optiscaler.display().to_string(), unlocker_file: unlocker.display().to_string() }
}

fn place(entry: &Entry) -> (&'static str, &'static str) {
    let name = entry.id.split_once('.').map_or(entry.id, |(_, name)| name);
    name.rsplit_once('.').unwrap_or(("", name))
}

pub fn save(config: &Config, id: &str, value: &str) -> Result<External> {
    let dir = folder(config)?;
    save_to(&dir, id, value)?;
    Ok(load_from(&dir))
}

fn save_to(dir: &Path, id: &str, value: &str) -> Result<()> {
    let entry = ENTRIES.iter().find(|entry| entry.id == id).with_context(|| format!("There is no setting {id:?}"))?;
    let value = written(entry, value)?;
    ensure!(dir.is_dir(), "{} is not there", dir.display());
    let (section, key) = place(entry);
    match entry.tool {
        Tool::OptiScaler => optiscaler_xefg::set_value(dir, section, key, value.as_deref().unwrap_or("auto")),
        Tool::Unlocker if entry.kind == Kind::Dynamic => xemfg::set_dynamic(dir, value.as_deref() == Some("true")),
        // (A number or a word of JSON's.)
        Tool::Unlocker => xemfg::set_value(dir, key, value.map(|v| serde_json::from_str(&v)).transpose()?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_change_is_read_back_and_everything_else_stays() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        // OptiScaler's own way to write, with a comment, an unknown key and a path in the PC's code page.
        let before = b"; mine\r\n[Menu]\r\nShortcutKey = 0x2D\r\nScale = auto\r\n\r\n[Custom]\r\nPath = C:\\J\xfcrg\r\nUnknown = 7\r\n";
        fs::write(dir.join("OptiScaler.saved.ini"), before).unwrap();
        fs::create_dir(dir.join("MFG-Unlocker")).unwrap();
        let json = dir.join("MFG-Unlocker").join("RTXMFG-Universal.json");
        fs::write(&json, r#"{"multiplier":2, "madeUp":[1,2],"xemfgFrames":3,"xemfgBlockHudless":false}"#).unwrap();

        // (Without `followGame` the unlocker holds its own multiplier.)
        let there = [("mfg.fixed", "2"), ("mfg.xemfgBlockHudless", "off"), ("mfg.xemfgFrames", "3")];
        assert_eq!(load_from(dir).values, BTreeMap::from(there.map(|(id, value)| (id, value.to_owned()))));
        save_to(dir, "opti.Menu.Scale", "1.5").unwrap();
        save_to(dir, "opti.DLSSG.OverrideForceDMFG", "on").unwrap();
        save_to(dir, "mfg.xemfgFrames", "5").unwrap();
        save_to(dir, "mfg.xemfgDynamic", "on").unwrap();
        let now = load_from(dir).values;
        assert_eq!((now["opti.Menu.Scale"].as_str(), now["opti.DLSSG.OverrideForceDMFG"].as_str()), ("1.5", "on"));
        assert_eq!((now["mfg.xemfgFrames"].as_str(), now["mfg.xemfgDynamic"].as_str()), ("5", "on"));
        let ini = fs::read(dir.join("OptiScaler.saved.ini")).unwrap();
        let start = b"; mine\r\n[Menu]\r\nShortcutKey = 0x2D\r\nScale = 1.5\r\n\r\n[Custom]\r\nPath = C:\\J\xfcrg\r\nUnknown = 7\r\n";
        assert!(ini.starts_with(start), "{}", String::from_utf8_lossy(&ini));
        assert_eq!(
            fs::read_to_string(&json).unwrap(),
            r#"{"multiplier":2, "madeUp":[1,2],"xemfgFrames":5,"xemfgBlockHudless":false,"xemfgDynamic":1}"#
        );

        // Back to the tool's own default.
        save_to(dir, "opti.Menu.Scale", "default").unwrap();
        save_to(dir, "mfg.xemfgDynamic", "default").unwrap();
        let now = load_from(dir).values;
        assert!(!now.contains_key("opti.Menu.Scale") && !now.contains_key("mfg.xemfgDynamic"));
    }

    #[test]
    fn both_files_are_begun_where_a_start_looks_for_them() {
        let temp = tempfile::tempdir().unwrap();
        save_to(temp.path(), "opti.Menu.ShowFps", "on").unwrap();
        save_to(temp.path(), "mfg.xemfgFrames", "4").unwrap();
        assert!(temp.path().join("OptiScaler.saved.ini").is_file() && !temp.path().join("OptiScaler.ini").exists());
        assert_eq!(load_from(temp.path()).values["mfg.xemfgFrames"], "4");
        let (_, map) = xemfg::settings_file(temp.path());
        assert!(map.contains_key("multiplier"), "the unlocker passes over a file without it");
    }

    #[test]
    fn only_known_keys_and_values_are_written() {
        let temp = tempfile::tempdir().unwrap();
        for (id, value) in [
            ("opti.FrameGen.FGOutput", "off"), ("mfg.madeUp", "1"), ("mfg.xemfgFrames", "7"), ("mfg.xemfgFrames", "2.5"),
            ("opti.Menu.Scale", "NaN"), ("opti.Menu.ShowFps", "true\r\n[Libraries]"), ("opti.Menu.Scale", "-1"),
            ("opti.Sharpness.Shader", "cas"), ("mfg.dlssgPreset", "4"), ("mfg.xemfgStreamline", "1"), ("mfg.mode", "dynamic"),
        ] {
            assert!(save_to(temp.path(), id, value).is_err(), "{id} {value}");
        }
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
        // A player's own OptiScaler is theirs.
        fs::write(temp.path().join("OptiScaler.ini"), "[Menu]\r\n").unwrap();
        assert!(save_to(temp.path(), "opti.Menu.ShowFps", "on").is_err());
    }

    #[test]
    fn the_unlocker_gets_each_kind_as_its_reader_wants_it() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let text = || fs::read_to_string(xemfg::settings_file(dir).0).unwrap();
        // TryParseControl (patcher.cpp, 1.8.2): a flag is a word, a number there and the whole file is passed over.
        save_to(dir, "mfg.xemfgBlockHudless", "on").unwrap();
        assert!(text().contains(r#""xemfgBlockHudless":true"#), "{}", text());
        // Preset B without `dlssgDefaults` counts as an old default, not as a choice.
        let (path, _) = xemfg::settings_file(dir);
        fs::write(&path, r#"{"multiplier":3,"followGame":false,"mode":"fixed"}"#).unwrap();
        save_to(dir, "mfg.dlssgPreset", "2").unwrap();
        assert!(text().contains(r#""dlssgPreset":2"#) && text().contains(r#""dlssgDefaults":1"#), "{}", text());
        assert_eq!(load_from(dir).values["mfg.fixed"], "3");
        // Dynamic is two keys, and off is following the game.
        save_to(dir, "mfg.mode", "on").unwrap();
        assert!(text().contains(r#""followGame":false,"mode":"dynamic""#), "{}", text());
        let now = load_from(dir).values;
        assert!(now["mfg.mode"] == "on" && !now.contains_key("mfg.fixed"));
        save_to(dir, "mfg.mode", "default").unwrap();
        assert!(text().contains(r#""followGame":true,"mode":"follow""#), "{}", text());
        assert!(!load_from(dir).values.contains_key("mfg.mode"));
        // A line from a guide alone: the unlocker reads no file without `multiplier`.
        fs::write(&path, r#"{"xemfgRounding":1}"#).unwrap();
        save_to(dir, "mfg.xemfgRounding", "2").unwrap();
        assert!(text().contains(r#""multiplier":2"#) && load_from(dir).values["mfg.xemfgRounding"] == "2");
    }

    #[test]
    fn choices_are_written_in_optiscalers_words_and_read_in_any_case() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("OptiScaler.saved.ini"), "[Sharpness]\r\nShader=DAS\r\n").unwrap();
        assert_eq!(load_from(temp.path()).values["opti.Sharpness.Shader"], "das");
        save_to(temp.path(), "opti.FrameGen.Overlap", "aftercapture").unwrap();
        assert_eq!(load_from(temp.path()).values["opti.FrameGen.Overlap"], "aftercapture");
        save_to(temp.path(), "opti.Plugin.dlssg-to-xefg.UiInterpolation", "off").unwrap();
        let text = fs::read_to_string(temp.path().join("OptiScaler.saved.ini")).unwrap();
        assert!(text.contains("[Plugin.dlssg-to-xefg]\r\nUiInterpolation=false"), "{text}");
        save_to(temp.path(), "opti.FrameGen.Overlap", "default").unwrap();
        assert!(!load_from(temp.path()).values.contains_key("opti.FrameGen.Overlap"));
    }

    /// Every value a row can have is written, read back as it was chosen, and gone again, in both files.
    #[test]
    fn every_value_of_every_setting_comes_back() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        for entry in ENTRIES {
            let values: Vec<String> = match entry.kind {
                Kind::Switch | Kind::Flag => vec!["on".into(), "off".into()],
                Kind::Dynamic => vec!["on".into()],
                Kind::Number(from, to) => vec![from.to_string(), to.to_string()],
                Kind::Choice(of) => of.iter().map(ToString::to_string).collect(),
            };
            for value in values {
                save_to(dir, entry.id, &value).unwrap();
                assert_eq!(load_from(dir).values.get(entry.id), Some(&value), "{}", entry.id);
            }
            save_to(dir, entry.id, "default").unwrap();
            assert_eq!(load_from(dir).values.get(entry.id), None, "{}", entry.id);
        }
    }

    #[test]
    fn a_zero_that_means_the_tools_default_is_no_choice() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        fs::write(dir.join("OptiScaler.saved.ini"), "[DLSSG]\nFramerateTargetDMFG = 0.000000\n[Framerate]\nFramerateLimit = 60.000000\n").unwrap();
        fs::create_dir(dir.join("MFG-Unlocker")).unwrap();
        fs::write(dir.join("MFG-Unlocker").join("RTXMFG-Universal.json"), r#"{"multiplier":2,"followGame":true,"dynamicTargetFrameRate":0,"dynamicMaxMultiplier":0,"reflexFrameLimitFps":0}"#).unwrap();
        assert_eq!(load_from(dir).values, BTreeMap::from([("opti.Framerate.FramerateLimit", "60".to_owned()), ("mfg.reflexFrameLimitFps", "0".to_owned())]));
    }

    #[test]
    fn no_setting_is_one_that_a_start_writes_itself() {
        let nvidia = optiscaler_xefg::Pair::all().map(|pair| (optiscaler_xefg::Route::NvidiaNative, pair));
        for (route, pair) in nvidia.chain([(optiscaler_xefg::Route::CrossVendor, optiscaler_xefg::Pair::default())]) {
            let ours = optiscaler_xefg::render_ini(3, ".\\dlss", route, pair);
            for entry in ENTRIES.iter().filter(|entry| entry.tool == Tool::OptiScaler) {
                let (section, key) = place(entry);
                assert_eq!(optiscaler_xefg::value(&ours, section, key), None, "{}", entry.id);
            }
        }
    }
}
