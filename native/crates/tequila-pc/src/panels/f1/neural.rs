//! Darner's settings for the optional native NGX neural pass.
use crate::panels::f1::base::gpu::dlss::neural::{self as nr, DEFAULTS, Options};
use std::path::Path;
use std::sync::Mutex;

static CURRENT: Mutex<Options> = Mutex::new(DEFAULTS);
const ROWS: &[(&str, &str, &str)] = &[
    (
        "enabled",
        "Enable DLSS 5",
        "Turns on NVIDIA's DLSS 5 neural rendering. After the frame has been upscaled, an AI model works on the finished picture and adjusts its tone and fine detail; the rows below set how much. It costs extra GPU time, so expect fewer frames per second. It needs DLSS as the upscaler, or FSR or DittoSR with frame generation on. Force on skips VRAM pressure, over-budget, guardrail and backoff pauses (it can overfill VRAM and stutter). If NVIDIA's library refuses (card, driver or model too old), the picture stays as it is without it and the status line says why. Experimental. Default: Off.",
    ),
    (
        "preset",
        "NR Preset",
        "Which of NVIDIA's neural models does the work (DLSSNR.Hint.Render.Preset): Auto (0) leaves the choice to the DLL, A (1) is the first model, B (2) the newer, faster one, and 3 has no name yet. Unavailable presets fall back to the DLL's shipping default (the current DLL ships weights for HT and CC_SMALL_FP8). Changing it reloads the model, so expect a short hitch. Default: Auto.",
    ),
    (
        "style",
        "NR Style",
        "The look variant NVIDIA's model applies (DLSSNR.Style). Standard (0) is the baseline look, Natural (1) keeps lighting and skin closer to the game, Cinematic (2) applies stronger filmic contrast and tone, and Style 3 (3) has no official name in the DLL. Applies live and resets temporal history. Default: Standard.",
    ),
    (
        "intensity",
        "NR Intensity",
        "How strongly the neural result is blended into the picture, 0% to 100%. 100% is the full effect. Lower it if the picture looks over-processed or too different from normal DLSS. At 0% nothing visible changes but the pass still costs performance; to get rid of it, turn Enable DLSS 5 off. Default: 100%.",
    ),
    (
        "tone",
        "NR Local Tone",
        "How much the model may lighten or darken parts of the picture area by area to balance contrast, for example a face in shadow next to a bright window. Higher gives more even, punchier lighting; lower keeps the game's own lighting. At 0% no local tone changes are made. Default: 0%.",
    ),
    (
        "lights",
        "Keep Bright Lights",
        "DLSS 5 can turn bright lamps, signs and HDR highlights dimmer and greyer. On: what is bright keeps at least 95% of its own brightness and its color; the rest of the picture stays as DLSS 5 made it. Off: DLSS 5's result is shown as it is. Default: On.",
    ),
    (
        "structure",
        "NR Local Structure",
        "How much the model may restore and sharpen fine detail such as textures, edges, hair and fabric. Higher is crisper; too high can look crunchy or over-sharpened. Lower is softer and closer to plain DLSS. At 0% no detail changes are made. Skin has its own row below. Default: 100%.",
    ),
    (
        "skin",
        "NR Skin Structure",
        "The same detail control as Local Structure, but only for skin. Auto lets NVIDIA's model choose its own value, which suits most people. Pick a percentage if skin looks too smooth and waxy (raise it) or too grainy and overdone (lower it). Default: Auto.",
    ),
    (
        "mask",
        "NR Automatic Mask",
        "Asks the model to work out for itself where its effect belongs in the picture, instead of treating every pixel the same. Try it if parts of the picture look processed that should not be. If you see odd patches or edges that flicker, turn it off. Default: On.",
    ),
    (
        "ui",
        "NR UI Correction",
        "Tells the model the picture contains interface (HUD, menus, subtitles) so it tries to keep that from being altered. Without it text or icons may look warped, smeared or shimmering with DLSS 5 on. Default: On.",
    ),
];
pub(super) fn rows() -> impl Iterator<Item = &'static str> {
    ROWS.iter().map(|r| r.0)
}
fn idx(k: &str) -> usize {
    ROWS.iter().position(|r| r.0 == k).expect("known NR row")
}
pub(super) fn label(k: &str) -> String {
    ROWS[idx(k)].1.into()
}
fn choices(k: &str) -> Vec<String> {
    match k {
        "preset" => larp_game::settings::NR_PRESET_NAMES.iter().map(|name| (*name).into()).collect(),
        "style" => vec!["Standard".into(), "Natural".into(), "Cinematic".into(), "Style 3".into()],
        "enabled" => vec!["Off".into(), "On".into(), "Force on".into()],
        "lights" | "mask" | "ui" => vec!["Off".into(), "On".into()],
        _ => {
            let mut result = Vec::new();
            if k == "skin" {
                result.push("Auto".into())
            }
            result.extend((0..=20).map(|n| format!("{}%", n * 5)));
            result
        }
    }
}
/// Rows that are options of settings.ini, which F10 has too (and NR Passes and NR Color Tone). The others are in dlss5.ini.
const LEVELS: &[(&str, &str)] = &[
    ("preset", "nr_preset"),
    ("style", "nr_style"),
    ("intensity", "nr_intensity"),
    ("tone", "nr_tone"),
    ("structure", "nr_structure"),
    ("skin", "nr_skin"),
];
fn level(row: &str) -> Option<&'static str> {
    LEVELS.iter().find(|(of, _)| *of == row).map(|(_, key)| *key)
}
/// The choice of an option of settings.ini that counts now, none: its default.
fn chosen(key: &str) -> Option<usize> {
    let shown = crate::settings::shown();
    let o = shown.iter().find(|o| o.def.key == key)?;
    match &o.fixed {
        Some((value, _)) => o.def.choices.iter().position(|c| c.text == value.as_str()),
        None => o.pick,
    }
}
const ENABLED: &str = "neural_rendering";
fn enabled() -> usize {
    crate::settings::shown().iter().find(|o| o.def.key == ENABLED).map_or(0, |o| match &o.fixed {
        Some((value, _)) => o.def.choices.iter().position(|c| c.text.eq_ignore_ascii_case(value.as_str())).unwrap_or(0),
        None => o.pick.unwrap_or(0),
    })
}
fn get(o: Options, k: &str) -> usize {
    let level = |v: f32| (v * 20.).round() as usize;
    match k {
        "preset" => o.preset as usize,
        "style" => o.style as usize,
        "intensity" => level(o.intensity),
        "tone" => level(o.tone),
        "lights" => o.lights as usize,
        "structure" => level(o.structure),
        "skin" => {
            if o.skin < 0. {
                0
            } else {
                1 + level(o.skin)
            }
        }
        "mask" => o.mask as usize,
        "ui" => o.ui as usize,
        _ => 0,
    }
}
fn put(o: &mut Options, k: &str, i: usize) -> bool {
    if !rows().any(|r| r == k) || i >= choices(k).len() {
        return false;
    }
    let v = i as f32 / 20.;
    match k {
        "enabled" => {}
        "preset" => o.preset = i as u32,
        "style" => o.style = i as u32,
        "intensity" => o.intensity = v,
        "tone" => o.tone = v,
        "lights" => o.lights = i == 1,
        "structure" => o.structure = v,
        "skin" => o.skin = if i == 0 { -1. } else { (i - 1) as f32 / 20. },
        "mask" => o.mask = i == 1,
        "ui" => o.ui = i == 1,
        _ => return false,
    }
    true
}

pub(super) struct Row {
    pub values: Vec<String>,
    pub at: usize,
    pub help: String,
}
pub(super) fn default_index(key:&str)->usize {get(DEFAULTS,key)}
pub(super) fn row(key: &str) -> Row {
    let o = *CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    Row {
        values: choices(key),
        at: match level(key) {
            Some(setting) => chosen(setting).unwrap_or_else(|| default_index(key)),
            None if key == "enabled" => enabled(),
            None => get(o, key),
        },
        help: ROWS[idx(key)].2.into(),
    }
}
fn encode(o: Options) -> String {
    rows()
        .filter(|k| *k != "enabled" && level(k).is_none())
        .map(|k| format!("{k} = {}\n", choices(k)[get(o, k)]))
        .collect()
}
fn decode(s: &str) -> Options {
    let mut o = DEFAULTS;
    for line in s.lines() {
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            let v = v.trim();
            let pos = choices(k).iter().position(|item| item.eq_ignore_ascii_case(v)).or_else(|| {
                (k == "style" || k == "preset")
                    .then(|| v.parse::<usize>().ok())
                    .flatten()
                    .filter(|&i| i < choices(k).len())
            });
            if let Some(i) = pos {
                put(&mut o, k, i);
            }
        }
    }
    o
}
pub(super) fn load(path: &Path) {
    let file = path.with_file_name("dlss5.ini");
    let o = std::fs::read_to_string(&file)
        .map(|s| decode(&s))
        .unwrap_or(DEFAULTS);
    // The levels were in this file before they were options of settings.ini: what the player had goes over there, once.
    let mut moved = Vec::new();
    for &(row, key) in LEVELS {
        if get(o, row) != default_index(row) {
            moved.push(if chosen(key).is_none() { crate::settings::choose(key, Some(get(o, row))) } else { Ok(()) });
        }
    }
    if !moved.is_empty() {
        let all = moved.into_iter().collect::<Result<(), _>>();
        if let Err(e) = all.and_then(|()| super::save(&file, &encode(o)).map_err(|e| e.to_string())) {
            tracing::warn!("DLSS 5: its levels stay in dlss5.ini: {e}");
        }
    }
    *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = o;
    nr::configure(o);
}
pub(super) fn set(path: &Path, key: &str, index: Option<usize>) -> Result<(), String> {
    if key == "enabled" {
        return crate::settings::choose(ENABLED, index);
    }
    if let Some(setting) = level(key) {
        return crate::settings::choose(setting, index);
    }
    let mut guard = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    let mut o = *guard;
    if !put(&mut o, key, index.unwrap_or_else(|| get(DEFAULTS, key))) {
        return Err("Invalid neural option".into());
    }
    super::save(&path.with_file_name("dlss5.ini"), &encode(o))
        .map_err(|e| format!("Cannot save DLSS 5 settings: {e}"))?;
    *guard = o;
    nr::configure(o);
    Ok(())
}
#[test]
fn every_neural_choice_round_trips() {
    for k in rows().filter(|k| *k != "enabled") {
        for i in 0..choices(k).len() {
            let mut o = DEFAULTS;
            assert!(put(&mut o, k, i));
            assert_eq!(get(o, k), i);
            if let Some(setting) = level(k) {
                // (Its choices are the row's, in their order, and an older file's are still read.)
                let def = larp_game::settings::SETTINGS.iter().find(|s| s.key == setting).unwrap();
                assert_eq!(def.choices.len(), choices(k).len(), "{k}");
                if k == "style" || k == "preset" {
                    // (Shown by their names; the file has the style's word and the preset's number.)
                    assert_eq!(def.choices[i].value as usize, i);
                    assert_eq!(decode(&format!("{k} = {i}")), o);
                    assert_eq!(decode(&format!("{k} = {}", choices(k)[i])), o);
                    assert_eq!(def.target.layer_default(), Some(if k == "style" { "standard" } else { "0" }));
                } else {
                    assert!(def.choices[i].text.eq_ignore_ascii_case(&choices(k)[i]), "{k}[{i}]");
                    assert_eq!(decode(&format!("{k} = {}", choices(k)[i])), o);
                    assert_eq!(def.target.layer_default().map(str::to_ascii_lowercase), Some(choices(k)[default_index(k)].to_ascii_lowercase()));
                }
            } else {
                assert_eq!(decode(&encode(o)), o);
            }
        }
    }
    assert_eq!(choices("enabled"), vec!["Off", "On", "Force on"]);
    assert_eq!(
        decode("skin = nan\nintensity = 500%\npreset = 99"),
        DEFAULTS
    );
}
