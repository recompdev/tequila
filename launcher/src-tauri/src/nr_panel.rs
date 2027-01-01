//! Launcher and NR Control edit the same plugin INI. Native on Radeon reads the same
//! switch. Preserve the independent NVIDIA setting in settings.ini.
use super::super::{check_file, linked, present};
use super::{INI, config, first_layer, layer, section, startup};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{io::Write, path::Path};

const GLOBAL: &str = "renodx";
use super::common::{self, SWITCH, pair, replace};
const STALE: &str = "NR Control changed the settings. Reloaded the latest values. Please retry.";
const INVALID: &str = "Invalid DLSSNR-AMD setting";
const REPAIR: &str = "Cannot read dlssnr-amd.ini. Repair DLSSNR-AMD in Runtimes.";
// NR Control serializes its stage as [LayerN] Placement once layers exist.
// The old [RenoDX] NRHookPoint can still be present and disagree with it.
const PLACEMENTS: [&str; 3] = ["after", "before", "present"];

#[derive(Debug, Serialize)]
pub(crate) struct Panel {
    revision: String,
    model: String,
    section: String,
    controls: Vec<Control>,
}

#[derive(Debug, Serialize)]
struct Control {
    key: &'static str,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
}

fn section_name(ini: &str) -> String {
    let first = first_layer(ini);
    ini.lines()
        .filter_map(section)
        .find(|s| first.is_some() && layer(s) == first)
        .unwrap_or_else(|| GLOBAL.to_owned())
}

pub(super) fn parse(ini: &str) -> Panel {
    let target = section_name(ini);
    let mut fields = std::collections::HashMap::new();
    let mut in_section = String::new();
    for line in ini.lines() {
        if let Some(s) = section(line) {
            in_section = s;
            continue;
        }
        if let Some((key, v)) = pair(line) {
            let scope = if key.eq_ignore_ascii_case(SWITCH) {
                GLOBAL
            } else {
                &target
            };
            if in_section == scope {
                fields.insert(key.to_ascii_lowercase(), v.to_ascii_lowercase());
            }
        }
    }
    let read = |key: &str, default: f64| {
        if key == "NRHookPoint" && target != GLOBAL {
            return fields.get("placement")
                .and_then(|name| PLACEMENTS.iter().position(|&stage| stage == name.as_str()))
                .map_or(default, |i| i as f64);
        }
        let Some(v) = fields.get(&key.to_ascii_lowercase()) else {
            return default;
        };
        match v.as_str() {
            "true" | "on" | "yes" | "fast" => 1.0,
            "false" | "off" | "no" | "legacy" => 0.0,
            _ => v
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .unwrap_or(default),
        }
    };
    let mut controls = Vec::new();
    controls.push(Control { key: SWITCH, value: f64::from(u8::from(common::enabled(ini))), min: 0., max: 1., step: 1. });
    let mut add = |key: &'static str, default, min, max, step| {
        let value = read(key, default).clamp(min, max);
        controls.push(Control {
            key,
            value: if step == 1.0 { value.round() } else { value },
            min,
            max,
            step,
        });
    };
    // NeuralUplift is global even with LayerN sections. Layer settings
    // are distinct from the legacy [RenoDX] controls in a layered file.
    let renodx = if target == GLOBAL {
        read("Enabled", 1.) != 0.
    } else {
        !fields.get("processing").is_some_and(|p| p == "wilsjo2")
    };
    if renodx {
        add("NRHookPoint", 2., 0., 2., 1.);
        add("NRFollowInputRes", 0., 0., 1., 1.);
        add("NRResolutionScale", 1., 0.33, 1., 0.01);
        add("NRStyle", 0., 0., 2., 1.);
        add("NRIntensity", 1., 0., 2., 0.01);
        add("NRLocalStructure", 1., 0., 2., 0.01);
        add("NRLocalTone", 1., 0., 2., 0.01);
        add("NRColorStrength", 1., 0., 1., 0.01);
        add("NRAutoMask", 0., 0., 1., 1.);
        add("NRSkinStructure", -1., -1., 1., 0.01);
        add("NRPassesMode", 0., 0., 1., 1.);
        add(
            "NRPasses",
            1.,
            1.,
            if read("NRUnlockPasses", 0.) == 1. {
                30.
            } else {
                4.
            },
            1.,
        );
    }
    Panel {
        revision: hex::encode(Sha256::digest(ini.as_bytes())),
        model: startup(ini),
        section: if target == GLOBAL {
            "RenoDX".into()
        } else {
            format!("Layer{}", &target[5..])
        },
        controls,
    }
}

pub(crate) fn sync(root: &Path, change: Option<(&str, f64, &str)>) -> Result<Panel> {
    let native = root.join("native");
    let asi = native.join("OptiScaler/plugins/dlssnr-amd.asi");
    ensure!(
        native
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && !linked(&m))
            && present(&asi),
        "Install DLSSNR-AMD first"
    );
    let ini = config(&native).context(REPAIR)?;
    ensure!(!ini.trim().is_empty() && !ini.contains('\0'), REPAIR);
    let current = parse(&ini);
    let Some((key, value, revision)) = change else {
        return Ok(current);
    };
    ensure!(current.revision == revision, STALE);
    let c = current
        .controls
        .iter()
        .find(|c| c.key == key)
        .context(INVALID)?;
    ensure!(
        (c.min..=c.max).contains(&value) && (c.step != 1.0 || value.fract() == 0.0),
        INVALID
    );
    let text = match key {
        "NRPassesMode" => {
            if value == 1. {
                "fast".to_owned()
            } else {
                "legacy".to_owned()
            }
        }
        _ if c.step == 1. => format!("{value:.0}"),
        _ => format!("{value:.2}"),
    };
    let next = if key == SWITCH {
        common::set_enabled(&ini, value != 0.)
    } else if key == "NRHookPoint" && layer(&current.section.to_ascii_lowercase()).is_some() {
        replace(&ini, &current.section, "Placement", PLACEMENTS[value as usize])
    } else {
        replace(&ini, &current.section, key, &text)
    };
    if next == ini {
        return Ok(current);
    }
    let path = native.join(INI);
    let mut tmp = tempfile::NamedTempFile::new_in(&native)?;
    tmp.write_all(next.as_bytes())?;
    tmp.flush()?;
    check_file(&path)?;
    ensure!(config(&native)? == ini, STALE);
    tmp.persist(&path)
        .context("Could not save dlssnr-amd.ini")?;
    Ok(parse(&next))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn value(panel: &Panel, key: &str) -> f64 {
        panel.controls.iter().find(|c| c.key == key).unwrap().value
    }

    #[test]
    fn saved_changes_round_trip_without_game_settings() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let native = root.join("native");
        let file = native.join(INI);
        fs_fixture(&native)?;
        let game = root.join("settings.ini");
        std::fs::write(&game, "neural_rendering = on\nnr_intensity = 0.8")?;
        let initial = "\u{feff}[Network]\r\nModel=CC_SMALL_FP8\r\n[RenoDX]\r\nNeuralUplift = off\r\nNRIntensity = 1.25  ; custom\r\nNRToggleKey = F6\r\n[Preprocess]\r\nNRIntensity=4\r\n";
        std::fs::write(&file, initial)?;
        let first = sync(root, None)?;
        assert_eq!(value(&first, SWITCH), 0.);
        assert_eq!(value(&first, "NRIntensity"), 1.25);
        let saved = sync(root, Some(("NRIntensity", 0.55, &first.revision)))?;
        assert_eq!(value(&saved, "NRIntensity"), 0.55);
        let expected = initial.replace("1.25", "0.55");
        assert_eq!(std::fs::read_to_string(&file)?, expected);
        let external = expected.replace("0.55", "1.70").replace("off", "on");
        std::fs::write(&file, &external)?;
        assert_eq!(
            sync(root, Some((SWITCH, 0., &saved.revision)))
                .unwrap_err()
                .to_string(),
            STALE
        );
        let refreshed = sync(root, None)?;
        assert_eq!(value(&refreshed, "NRIntensity"), 1.7);
        assert_eq!(value(&refreshed, SWITCH), 1.);
        assert_eq!(std::fs::read_to_string(&file)?, external);
        assert_eq!(
            std::fs::read_to_string(game)?,
            "neural_rendering = on\nnr_intensity = 0.8"
        );
        Ok(())
    }
    fn fs_fixture(native: &Path) -> Result<()> {
        std::fs::create_dir_all(native.join("OptiScaler/plugins"))?;
        std::fs::write(native.join("OptiScaler/plugins/dlssnr-amd.asi"), "fixture")?;
        Ok(())
    }
    #[test]
    fn first_layer_and_global_toggle_are_independent() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let native = root.join("native");
        fs_fixture(&native)?;
        let file = native.join(INI);
        let text = "[Layer5]\nNRStyle=2\n[Layer1]\nNetwork=CC_SILVER_AARDWOLD\nNRPassesMode=fast\nNRStyle=1\n[RenoDX]\nNRStyle=0\n";
        std::fs::write(&file, text)?;
        let mut p = sync(root, None)?;
        assert_eq!(p.section, "Layer1");
        assert_eq!(p.model, super::super::SILVER);
        assert_eq!(value(&p, "NRStyle"), 1.);
        assert_eq!(value(&p, "NRPassesMode"), 1.);
        for (key, bad) in [
            ("NRStyle", 3.),
            ("NRStyle", 0.2),
            ("NRPasses", 5.),
            ("NRHookPoint", 3.),
            ("Placement", 1.),
            ("Model", 0.),
            ("NRToggleKey", 0.),
        ] {
            assert!(sync(root, Some((key, bad, &p.revision))).is_err());
        }
        p = sync(root, Some(("NRStyle", 2., &p.revision)))?;
        p = sync(root, Some((SWITCH, 0., &p.revision)))?;
        assert_eq!(value(&p, SWITCH), 0.);
        assert_eq!(
            std::fs::read_to_string(&file)?,
            text.replace("NRStyle=1", "NRStyle=2") + "NeuralUplift = 0\n"
        );
        Ok(())
    }

    #[test]
    fn layer_placement_wins_over_legacy_hook_point() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let native = root.join("native");
        fs_fixture(&native)?;
        let file = native.join(INI);
        let text = "\u{feff}[RenoDX]\r\nNeuralUplift = 1\r\nNRHookPoint = 0\r\n[Layer2]\r\nPlacement = after\r\n[Layer1]\r\nEnabled = 1\r\nProcessing = RenoDX\r\nPlacement = Present ; preserve\r\nNetwork = CC_SMALL_FP8_OPTIMIZED\r\n";
        std::fs::write(&file, text)?;
        let mut p = sync(root, None)?;
        assert_eq!(value(&p, "NRHookPoint"), 2.);
        for (index, name) in [(0., "after"), (1., "before"), (2., "present")] {
            p = sync(root, Some(("NRHookPoint", index, &p.revision)))?;
            assert_eq!(value(&p, "NRHookPoint"), index);
            assert_eq!(std::fs::read_to_string(&file)?, text.replace("Present ;", &format!("{name} ;")));
        }
        assert_eq!(value(&parse("[Layer1]\nEnabled=1\n"), "NRHookPoint"), 2.);
        let simple = "[RenoDX]\nNRHookPoint=2\n";
        std::fs::write(&file, simple)?;
        let p = sync(root, None)?;
        sync(root, Some(("NRHookPoint", 0., &p.revision)))?;
        assert_eq!(std::fs::read_to_string(&file)?, "[RenoDX]\nNRHookPoint=0\n");
        Ok(())
    }
}
