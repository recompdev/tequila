//! The flicker test: the native version plays the scene `native/docs/scenes/flicker-test.txt` (a fixed camera at
//! sunny noon, `native/docs/FLICKER_BENCHMARK.md`) on a copy of the player's data, and writes its pictures and
//! `summary.json` into a new folder for every run. It has nothing to do with the benchmark of `benchmark.rs`.
//!
//! Beside that scene there are others (`native/docs/scenes/suite/`) and the player's own in
//! `<data folder>/benchmark-scenes/`. Several chosen ones are composed into one scene file.

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use crate::{Reply, players, process, reply, saves};

const SCENE: &str = include_str!("../../../native/docs/scenes/flicker-test.txt");
const FOLDER: &str = "benchmark";
const RUNS: &str = "flicker-tests";
const SUMMARY: &str = "summary.json";
/// The game's autosave.
const AUTOSAVE: &str = "SARC0015";
/// Far more than a scene or a summary of one has.
const MOST_BYTES: u64 = 4 * 1024 * 1024;
/// The most runs the launcher lists.
const MOST_RUNS: usize = 12;
/// The player's own scenes, in the data folder.
const CUSTOM_FOLDER: &str = "benchmark-scenes";
const CUSTOM: &str = "custom:";
const MOST_CUSTOM: usize = 32;
const MOST_CUSTOM_BYTES: u64 = 64 * 1024;
/// The engine refuses a longer scene file.
const MOST_SCENE_BYTES: usize = 1024 * 1024;
const DEFAULT_ID: &str = "day-baseline";
/// How much longer or shorter the measures of the chosen scenes may be made.
const LENGTHS: [f32; 5] = [0.5, 1.0, 2.0, 3.0, 4.0];
/// The engine's longest `measure`, in seconds.
const MOST_MEASURE: u32 = 60;
/// Which scenes a run was made of, beside its `summary.json`.
const SUITE: &str = "suite.json";

struct BuiltIn {
    id: &'static str,
    name: &'static str,
    tag: &'static str,
    about: &'static str,
    text: &'static str,
}

macro_rules! suite {
    ($id:literal, $name:literal, $tag:literal, $about:literal) => {
        BuiltIn {
            id: $id,
            name: $name,
            tag: $tag,
            about: $about,
            text: include_str!(concat!("../../../native/docs/scenes/suite/", $id, ".txt")),
        }
    };
}

const BUILT_INS: [BuiltIn; 10] = [
    BuiltIn {
        id: DEFAULT_ID,
        name: "Daylight Baseline",
        tag: "GPU",
        about: "Sunny noon, two fixed views with a camera turn each.",
        text: SCENE,
    },
    suite!("night-lights", "Night Local Lights", "RT", "Night street flythrough: local lights, reflections, denoising."),
    suite!("rain-wet", "Rain & Wet Surfaces", "RT", "Rainy boulevard and bridge flythrough: wet reflections, ghosting."),
    suite!("fog-volumetrics", "Fog & Low Sun", "RT", "Slow flythrough in volumetric fog: long shadows, foliage."),
    suite!("golden-hour", "Golden Hour Horizon", "GPU", "Bridge and avenue flythrough in low sun, distant reflections."),
    suite!("spot-a-dense", "Spot A (Evening)", "GPU", "Flythrough of dense streets at dusk."),
    suite!("crowd-traffic", "Crowd & Traffic", "CPU", "Street flythrough with people and traffic: simulation and 1% lows."),
    suite!("streaming-glide", "Streaming Glide", "VRAM", "Moving camera loop: texture streaming and hitches."),
    suite!("city-flight", "City Flight (Day)", "VRAM", "Boulevard, overpass, river bridge and avenue flythrough."),
    suite!("city-flight-night", "City Flight (Night)", "RT", "Night flythrough: reflections, local lights and streaming."),
];

/// A scene the launcher can run.
#[derive(Debug, PartialEq, Serialize)]
pub struct SceneInfo {
    id: String,
    name: String,
    tag: String,
    description: String,
    /// A rough figure, without the start of the game.
    seconds: u32,
    /// The part of `seconds` in measures, which the chosen length scales.
    measured: u32,
    custom: bool,
    /// Why a scene of the player's own cannot be run.
    error: Option<String>,
}

/// What was asked for.
pub struct Request {
    /// A scene file of the player's own, run as it is; `None`: the scenes of `scene_ids`.
    pub scene: Option<PathBuf>,
    /// Which scenes; `None`: the daylight baseline.
    pub scene_ids: Option<Vec<String>>,
    /// One of `LENGTHS`; `None`: 1. A scene file of the player's own is run as it is.
    pub length_scale: Option<f32>,
}

/// One run, ready to start. All its paths lie in its own folder.
pub struct Run {
    pub data: PathBuf,
    pub scene: PathBuf,
    pub out: PathBuf,
}

fn runs_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("The launcher's own folder could not be located")?;
    let dir = exe.parent().context("The launcher's own folder could not be located")?;
    Ok(dir.join(FOLDER).join(RUNS))
}

/// Makes the folder of a new run, with its scene and its copy of `data_dir`.
pub fn prepare(request: &Request, data_dir: &Path) -> Result<Run> {
    prepare_in(&runs_dir()?, &stamp(), request, data_dir)
}

fn prepare_in(runs: &Path, stamp: &str, request: &Request, data_dir: &Path) -> Result<Run> {
    // All that can be refused is refused before a folder is made.
    let length = request.length_scale.unwrap_or(1.0);
    ensure!(LENGTHS.contains(&length), "Not a scene length: {length}");
    let (scene, ids) = match &request.scene {
        Some(path) => {
            let text = read_small(path).with_context(|| format!("Reading the scene file {}", path.display()))?;
            (text, None)
        }
        None => {
            let (text, ids) = compose(request.scene_ids.as_deref(), data_dir)?;
            let text = scaled(text, length)?;
            (text.into_bytes(), Some(ids))
        }
    };
    let title = data_dir.join(saves::TITLE);
    ensure!(
        title.join("saves").is_dir(),
        "Benchmark v2 needs a saved game, and there is none in {}: play once first",
        title.display()
    );
    fs::create_dir_all(runs).with_context(|| format!("Creating {}", runs.display()))?;
    let mut out = runs.join(stamp);
    let mut n = 1;
    loop {
        match fs::create_dir(&out) {
            Ok(()) => break,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && n < 100 => n += 1,
            Err(error) => return Err(error).with_context(|| format!("Creating {}", out.display())),
        }
        out = runs.join(format!("{stamp}-{n:02}"));
    }
    let run = Run {
        data: out.join("data"),
        scene: out.join("scene.txt"),
        out,
    };
    let filled = fs::write(&run.scene, scene)
        .context("Writing the scene file")
        .and_then(|()| match &ids {
            Some(ids) => fs::write(run.out.join(SUITE), serde_json::json!({ "scenes": ids, "length_scale": length }).to_string())
                .context("Writing the list of scenes"),
            None => Ok(()),
        })
        .and_then(|()| copy_data(&title, &run.data.join(saves::TITLE)));
    if let Err(error) = filled {
        // (The folder was made just now and holds nothing but copies.)
        let _ = fs::remove_dir_all(&run.out);
        return Err(error);
    }
    Ok(run)
}

fn read_small(path: &Path) -> Result<Vec<u8>> {
    let meta = fs::metadata(path)?;
    ensure!(meta.is_file() && meta.len() <= MOST_BYTES, "Not a scene file");
    Ok(fs::read(path)?)
}

/// The steps of a scene file as the engine splits them: comments dropped, a `view:` line cut at `|`.
fn statements(text: &str) -> Vec<Vec<&str>> {
    let mut found = Vec::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.split('#').next().unwrap_or_default().trim_start();
        for part in line.strip_prefix("view:").unwrap_or(line).split('|') {
            let words: Vec<&str> = part.split_whitespace().collect();
            if !words.is_empty() {
                found.push(words);
            }
        }
    }
    found
}

fn word_name(word: &str) -> bool {
    !word.is_empty() && !word.starts_with('.') && word.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// Refuses what the engine's scene grammar (`tequila-pc/src/scene/mod.rs`) would refuse: one bad line there and
/// nothing of the composed file is run.
fn check(statements: &[Vec<&str>]) -> Result<()> {
    let number = |word: &str| word.parse::<f32>().is_ok_and(f32::is_finite);
    let within = |word: &str, from: f32, to: f32| word.parse::<f32>().is_ok_and(|n| (from..=to).contains(&n));
    let pose = |words: &[&str]| (5..=6).contains(&words.len()) && words.iter().all(|word| number(word));
    let toggle = |words: &[&str]| matches!(words, [] | ["on"] | ["off"]);
    let mut shots = HashSet::new();
    let mut stops = HashSet::new();
    let mut camera = false;
    for (n, words) in statements.iter().enumerate() {
        let (verb, rest) = (words[0], &words[1..]);
        let good = match (verb, rest) {
            ("go", [name, x, y, z, heading @ ..]) => {
                camera = false;
                let air = z.strip_prefix("air").is_some_and(|h| h.is_empty() || number(h.trim_start_matches(':')));
                let turned = match heading {
                    [] | ["-"] => true,
                    [h] => number(h),
                    _ => false,
                };
                word_name(name) && stops.insert(*name) && number(x) && number(y) && (air || number(z)) && turned
            }
            ("clock", [time]) => {
                let (h, m) = time.split_once(':').unwrap_or((time, "0"));
                h.parse::<u32>().is_ok_and(|h| h < 24) && m.parse::<u32>().is_ok_and(|m| m < 60)
            }
            ("weather", [name]) => match name.to_ascii_lowercase().strip_prefix("0x") {
                Some(hex) => u32::from_str_radix(hex, 16).is_ok(),
                None => name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
            },
            ("benchmark", [name]) => n == 0 && word_name(name),
            ("wanted", [level]) => level.parse::<u32>().is_ok_and(|level| level <= 5),
            ("invincible" | "freeze" | "empty", rest) => toggle(rest),
            ("camera", ["off"]) => {
                camera = false;
                true
            }
            ("camera", rest) => {
                camera = true;
                pose(rest)
            }
            ("glide", rest) => camera && pose(rest),
            ("wait" | "ready", [seconds]) => within(seconds, 0.0, 3600.0),
            ("measure", [name, seconds]) => word_name(name) && within(seconds, 1.0, 60.0),
            ("shot", [name]) => word_name(name) && shots.insert(*name),
            ("player", ["hide" | "show"]) => true,
            ("key", [name, times @ ..]) => {
                const KEYS: [&str; 15] = [
                    "up", "down", "left", "right", "enter", "escape", "tab", "pageup", "pagedown", "delete", "f1", "f2",
                    "f3", "f9", "f10",
                ];
                KEYS.iter().any(|key| key.eq_ignore_ascii_case(name))
                    && match times {
                        [] => true,
                        [n] => n.parse::<u32>().is_ok_and(|n| (1..=100).contains(&n)),
                        _ => false,
                    }
            }
            ("set", [_, _, ..]) => true,
            _ => false,
        };
        ensure!(good, "Not a step of a scene: {}", words.join(" "));
    }
    ensure!(!stops.is_empty(), "A scene needs a `go` step");
    Ok(())
}

fn seconds(text: &str) -> u32 {
    let total: f32 = statements(text)
        .iter()
        .map(|words| match words.as_slice() {
            // (A place takes about so long to load, and a picture to be written.)
            ["go", ..] => 10.0,
            ["shot", ..] => 3.0,
            ["wait", s] | ["measure", _, s] => s.parse().unwrap_or(0.0),
            _ => 0.0,
        })
        .sum();
    total.round() as u32
}

/// The seconds of `seconds` that are measured.
fn measured(text: &str) -> u32 {
    let total: f32 = statements(text)
        .iter()
        .map(|words| match words.as_slice() {
            ["measure", _, s] => s.parse().unwrap_or(0.0),
            _ => 0.0,
        })
        .sum();
    total.round() as u32
}

/// The scene with every measure `length` times as long; at 1 it is returned unchanged. A measure that would be over
/// the engine's longest is made of several, and its glide of as many pieces of the same way, so the camera goes on.
fn scaled(text: String, length: f32) -> Result<String> {
    if length == 1.0 {
        return Ok(text);
    }
    // The words of the last `camera`, and of a `glide` not yet written: it is written with its measure.
    let mut camera: Option<Vec<&str>> = None;
    let mut glide: Option<Vec<&str>> = None;
    // The camera was last put somewhere along a glide, not where the scene put it.
    let mut moved = false;
    let mut lines: Vec<String> = Vec::new();
    for words in statements(&text) {
        match words.as_slice() {
            ["go", ..] => {
                (camera, glide, moved) = (None, None, false);
                lines.push(String::new());
            }
            ["camera", pose @ ..] => {
                camera = (pose != ["off"]).then(|| pose.to_vec());
                moved = false;
            }
            ["glide", pose @ ..] => {
                glide = Some(pose.to_vec());
                continue;
            }
            ["measure", name, seconds] => {
                let seconds: f32 = seconds.parse().context("Not the length of a measure")?;
                let total = (seconds * length).round().max(1.0) as u32;
                let parts = total.div_ceil(MOST_MEASURE);
                let way = glide.take().zip(camera.as_deref());
                if way.is_some() && std::mem::take(&mut moved) {
                    lines.push(format!("camera {}", way.as_ref().map(|(_, from)| from.join(" ")).unwrap_or_default()));
                }
                for n in 0..parts {
                    if let Some((to, from)) = &way {
                        if n > 0 {
                            lines.push(format!("camera {}", pose_between(from, to, n, parts)?));
                            moved = true;
                        }
                        let end = if n + 1 == parts { to.join(" ") } else { pose_between(from, to, n + 1, parts)? };
                        lines.push(format!("glide {end}"));
                    }
                    let long = total / parts + u32::from(n < total % parts);
                    let part = if parts > 1 { format!("-p{}", n + 1) } else { String::new() };
                    lines.push(format!("measure {name}{part} {long}"));
                }
                continue;
            }
            _ => {}
        }
        lines.push(words.join(" "));
    }
    lines.push(String::new());
    let text = lines.join("\n");
    ensure!(text.len() <= MOST_SCENE_BYTES, "The chosen scenes are too long together");
    Ok(text)
}

/// The pose `n` of `parts` along the way, mixed as the engine's glide does; a field of view left out is 50.
fn pose_between(from: &[&str], to: &[&str], n: u32, parts: u32) -> Result<String> {
    let value = |pose: &[&str], i: usize| pose.get(i).map_or(Ok(50.0), |word| word.parse::<f32>().context("Not a camera pose"));
    let along = n as f32 / parts as f32;
    let mut words = Vec::new();
    for i in 0..6 {
        let (a, b) = (value(from, i)?, value(to, i)?);
        words.push((a + (b - a) * along).to_string());
    }
    Ok(words.join(" "))
}

fn custom_name(name: &str) -> bool {
    plain_name(name) && name.to_ascii_lowercase().ends_with(".txt")
}

/// The folder of the player's own scenes, if it is a real one.
fn custom_dir(data_dir: &Path) -> Option<PathBuf> {
    let dir = data_dir.join(CUSTOM_FOLDER);
    let real = !data_dir.as_os_str().is_empty()
        && fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_dir() && !saves::linked(&meta));
    real.then_some(dir)
}

fn custom_text(data_dir: &Path, name: &str) -> Result<String> {
    ensure!(custom_name(name), "Not the name of a scene file");
    let path = custom_dir(data_dir).context("There is no folder of custom scenes")?.join(name);
    let meta = fs::symlink_metadata(&path).with_context(|| format!("Reading {}", path.display()))?;
    ensure!(meta.is_file() && !saves::linked(&meta), "Not a scene file: {name}");
    ensure!(meta.len() <= MOST_CUSTOM_BYTES, "The scene file {name} is over 64 KiB");
    let text = fs::read_to_string(&path).with_context(|| format!("Reading {}", path.display()))?;
    check(&statements(&text)).with_context(|| format!("The scene file {name}"))?;
    Ok(text)
}

fn scenes_in(data_dir: &Path) -> Vec<SceneInfo> {
    let mut found: Vec<SceneInfo> = BUILT_INS
        .iter()
        .map(|scene| SceneInfo {
            id: scene.id.into(),
            name: scene.name.into(),
            tag: scene.tag.into(),
            description: scene.about.into(),
            seconds: seconds(scene.text),
            measured: measured(scene.text),
            custom: false,
            error: None,
        })
        .collect();
    let mut names: Vec<String> = custom_dir(data_dir)
        .and_then(|dir| fs::read_dir(dir).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| custom_name(name))
        .collect();
    names.sort();
    found.extend(names.into_iter().take(MOST_CUSTOM).map(|name| {
        let text = custom_text(data_dir, &name);
        SceneInfo {
            id: format!("{CUSTOM}{name}"),
            name: name[..name.len() - 4].to_owned(),
            tag: "Custom".into(),
            description: name.clone(),
            seconds: text.as_deref().map(seconds).unwrap_or_default(),
            measured: text.as_deref().map(measured).unwrap_or_default(),
            custom: true,
            error: text.err().map(|error| format!("{error:#}")),
        }
    }));
    found
}

/// The built-in scenes and the player's own.
#[tauri::command]
pub fn flicker_test_scenes(data_dir: Option<PathBuf>) -> Vec<SceneInfo> {
    scenes_in(&data_dir.unwrap_or_default())
}

/// One scene of a composed file.
struct Part {
    empty: bool,
    custom: bool,
    /// The steps before the first `go`, and each stop from its `go` on.
    preamble: Vec<String>,
    stops: Vec<Vec<String>>,
}

/// Splits a scene into its stops. `prefix` goes before its names, so that those of the player's own collide with none.
fn part(text: &str, prefix: &str, custom: bool) -> Part {
    let mut part = Part { empty: false, custom, preamble: Vec::new(), stops: Vec::new() };
    let mut empty = None;
    for words in statements(text) {
        let mut words: Vec<String> = words.into_iter().map(str::to_owned).collect();
        match words[0].as_str() {
            "benchmark" => continue,
            // (Written by `compose`.)
            "empty" => {
                empty.get_or_insert(words.get(1).is_none_or(|word| word == "on"));
                continue;
            }
            "go" | "shot" | "measure" => words[1].insert_str(0, prefix),
            _ => {}
        }
        let line = words.join(" ");
        if words[0] == "go" {
            part.stops.push(vec![line]);
        } else if let Some(stop) = part.stops.last_mut() {
            stop.push(line);
        } else if !matches!(line.as_str(), "wanted 0" | "player hide") {
            part.preamble.push(line);
        }
    }
    part.empty = empty.unwrap_or(false);
    part
}

/// The scene file of the chosen scenes, and their ids. One built-in scene alone is its own file unchanged.
fn compose(ids: Option<&[String]>, data_dir: &Path) -> Result<(String, Vec<String>)> {
    let mut chosen: Vec<String> = Vec::new();
    match ids {
        None => chosen.push(DEFAULT_ID.into()),
        Some(ids) => {
            ensure!(ids.len() <= BUILT_INS.len() + MOST_CUSTOM, "Too many scenes");
            for id in ids {
                if !chosen.contains(id) {
                    chosen.push(id.clone());
                }
            }
        }
    }
    ensure!(!chosen.is_empty(), "Select at least one scene");
    if let [only] = chosen.as_slice()
        && let Some(scene) = BUILT_INS.iter().find(|scene| scene.id == only)
    {
        return Ok((scene.text.to_owned(), chosen));
    }
    let mut parts = Vec::new();
    for (n, id) in chosen.iter().enumerate() {
        parts.push(match id.strip_prefix(CUSTOM) {
            Some(name) => part(&custom_text(data_dir, name)?, &format!("custom{}-", n + 1), true),
            None => {
                let scene = BUILT_INS.iter().find(|scene| scene.id == id).with_context(|| format!("No scene is called {id}"))?;
                part(scene.text, "", false)
            }
        });
    }
    // Empty streets first: the engine is to turn them on at the beginning only (turning them off later is fine).
    parts.sort_by_key(|part| !part.empty);
    let empty = if parts[0].empty { "empty on" } else { "empty off" };
    let mut lines: Vec<String> = vec![
        format!("# scenes: {}", chosen.join(", ").replace(['\r', '\n'], " ")),
        "benchmark suite".into(),
        "wanted 0".into(),
        empty.into(),
        "player hide".into(),
    ];
    for part in parts {
        for (n, stop) in part.stops.iter().enumerate() {
            lines.push(String::new());
            lines.push(stop[0].clone());
            // (Said at every such stop: one that fails skips the rest of its steps.)
            if !part.empty {
                lines.push("empty off".into());
            }
            if n == 0 {
                lines.extend(part.preamble.iter().cloned());
            }
            lines.extend(stop[1..].iter().cloned());
        }
        // (A scene of the player's own may leave the world otherwise than the next one expects it.)
        if part.custom {
            lines.extend(["freeze off".into(), "wanted 0".into(), "player hide".into()]);
        }
    }
    lines.push(String::new());
    let text = lines.join("\n");
    ensure!(text.len() <= MOST_SCENE_BYTES, "The chosen scenes are too long together");
    Ok((text, chosen))
}

/// What of the title's data folder the game has no use for in a test: pictures, leftovers, the launcher's own backups
/// of saves, and the other player profiles.
fn left_out(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    matches!(name.as_str(), "screenshots" | "temp" | "logs" | "playing" | "profiles" | "profiles.txt")
        || name.starts_with("saves-backup-")
        || name.starts_with(".saves-import-staging-")
}

fn is_slot(name: &str, slot: &str) -> bool {
    name.split('~').next().is_some_and(|n| n.eq_ignore_ascii_case(slot))
}

/// Copies `from` to `to`, only reading `from`. Where a folder of save containers has the autosave, its other story
/// slots are not copied, so that the autosave is what the game loads.
fn copy_data(from: &Path, to: &Path) -> Result<()> {
    let mut pending = vec![(from.to_owned(), to.to_owned(), true)];
    while let Some((from, to, top)) = pending.pop() {
        fs::create_dir_all(&to).with_context(|| format!("Creating {}", to.display()))?;
        let entries = fs::read_dir(&from)
            .and_then(Iterator::collect::<io::Result<Vec<_>>>)
            .with_context(|| format!("Reading {}", from.display()))?;
        let autosave = entries.iter().any(|e| is_slot(&e.file_name().to_string_lossy(), AUTOSAVE));
        for entry in entries {
            let name = entry.file_name();
            let text = name.to_string_lossy();
            let story = text.get(..4).is_some_and(|start| start.eq_ignore_ascii_case("SARC"));
            if (top && left_out(&text)) || (autosave && story && !is_slot(&text, AUTOSAVE)) {
                continue;
            }
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            // A link could lead the game back into the real saves.
            ensure!(!saves::linked(&meta), "Cannot copy a linked entry at {}", path.display());
            if meta.is_dir() {
                pending.push((path, to.join(&name), false));
            } else {
                fs::copy(&path, to.join(&name)).with_context(|| format!("Copying {}", path.display()))?;
            }
        }
    }
    Ok(())
}

/// Makes `child` this run, whatever the launcher's surroundings or the Debug tab say.
pub fn apply(child: &mut Command, run: &Run) {
    child
        .env("LARP_DATA_DIR", &run.data)
        .env("LARP_SCENE", &run.scene)
        .env("LARP_SCENE_SHOTS", &run.out)
        .env("LARP_SCENE_END", "quit")
        // The copy has the first profile only, and nobody is to be asked who plays.
        .env(players::VARIABLE, players::FIRST)
        .env_remove("LARP_BENCHMARK")
        .env_remove("LARP_BENCHMARK_BACK");
}

fn stamp() -> String {
    #[cfg(windows)]
    {
        // SAFETY: GetLocalTime returns the current time by value.
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        )
    }
    #[cfg(not(windows))]
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .to_string()
}

/// The frames of one `measure`, as `summary.json` has them.
#[derive(Debug, PartialEq, Serialize)]
pub struct Measure {
    name: String,
    frames: u64,
    duration_ms: f64,
    fps: f64,
    p99_ms: f64,
    worst_ms: f64,
    unfocused: bool,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Stop {
    name: String,
    /// `passed`, `failed`, `cancelled`, `running` or `not_run`.
    status: String,
    error: Option<String>,
    unfocused: bool,
    measures: Vec<Measure>,
    /// The names of those pictures that are in the run's folder.
    shots: Vec<String>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Summary {
    /// The run's folder name, which is its time.
    run: String,
    path: PathBuf,
    benchmark: Option<String>,
    /// `completed`, `failed`, `cancelled`, `incomplete`, or `missing` where there is no readable `summary.json`.
    outcome: String,
    error: Option<String>,
    stops: Vec<Stop>,
    /// The ids of the scenes it was made of; none for older runs and for a picked scene file.
    scenes: Vec<String>,
}

/// A run's or a picture's name: one plain part of a path, which cannot lead out of its folder.
fn plain_name(name: &str) -> bool {
    !name.is_empty() && !matches!(name, "." | "..") && !name.contains(['/', '\\', ':', '\0'])
}

/// The names of run folders are stamps.
fn run_name(name: &str) -> bool {
    name.len() <= 64 && !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn shot_in(out: &Path, name: &str) -> Option<PathBuf> {
    let path = out.join(name);
    let png = name.to_ascii_lowercase().ends_with(".png");
    (plain_name(name) && png && fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file())).then_some(path)
}

fn summary(out: &Path) -> Summary {
    let run = out.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let path = out.to_owned();
    let json: Option<serde_json::Value> = read_small(&out.join(SUMMARY))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let scenes: Vec<String> = read_small(&out.join(SUITE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|suite| serde_json::from_value(suite["scenes"].clone()).ok())
        .unwrap_or_default();
    let Some(json) = json else {
        return Summary { run, path, benchmark: None, outcome: "missing".into(), error: None, stops: Vec::new(), scenes };
    };
    let text = |value: &serde_json::Value| value.as_str().map(str::to_owned);
    let list = |value: &serde_json::Value| value.as_array().cloned().unwrap_or_default();
    let number = |value: &serde_json::Value| value.as_f64().unwrap_or_default();
    let stops = list(&json["stops"])
        .iter()
        .map(|stop| {
            let measures: Vec<Measure> = list(&stop["measures"])
                .iter()
                .map(|m| Measure {
                    name: text(&m["name"]).unwrap_or_default(),
                    frames: m["frames"].as_u64().unwrap_or_default(),
                    duration_ms: number(&m["duration_ms"]),
                    fps: number(&m["fps"]),
                    p99_ms: number(&m["p99_ms"]),
                    worst_ms: number(&m["worst_ms"]),
                    unfocused: m["unfocused"] == true,
                })
                .collect();
            Stop {
                name: text(&stop["name"]).unwrap_or_default(),
                status: text(&stop["status"]).unwrap_or_default(),
                error: text(&stop["error"]),
                unfocused: measures.iter().any(|m| m.unfocused),
                measures,
                shots: list(&stop["shots"])
                    .iter()
                    .filter_map(text)
                    .filter(|shot| shot_in(out, shot).is_some())
                    .collect(),
            }
        })
        .collect();
    Summary {
        run,
        path,
        benchmark: text(&json["benchmark"]),
        // Only a run that says it was completed is a good one.
        outcome: text(&json["outcome"]).unwrap_or_else(|| "incomplete".into()),
        error: text(&json["error"]),
        stops,
        scenes,
    }
}

/// The run folders, the newest first: their names are their times.
fn run_dirs(runs: &Path) -> Vec<PathBuf> {
    let mut found: Vec<_> = fs::read_dir(runs)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| entry.file_name().to_str().is_some_and(run_name))
        .map(|entry| entry.path())
        .collect();
    found.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
    found
}

fn history_in(runs: &Path, limit: usize) -> Vec<Summary> {
    run_dirs(runs).iter().take(limit).map(|out| summary(out)).collect()
}

/// The newest runs, the newest first.
#[tauri::command]
pub fn flicker_test_history(limit: Option<usize>) -> Vec<Summary> {
    let limit = limit.unwrap_or(MOST_RUNS).min(MOST_RUNS);
    runs_dir().map(|runs| history_in(&runs, limit)).unwrap_or_default()
}

/// What to open: the folder of `run` (without one, of the newest), or a picture in it.
fn open_target(runs: &Path, run: Option<&str>, shot: Option<&str>) -> Result<PathBuf> {
    let dir = match run {
        Some(run) => {
            ensure!(run_name(run), "Not the name of a run");
            let dir = runs.join(run);
            ensure!(fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_dir()), "That run's folder is gone");
            dir
        }
        None => match run_dirs(runs).into_iter().next() {
            Some(latest) => latest,
            None => {
                fs::create_dir_all(runs).with_context(|| format!("Creating {}", runs.display()))?;
                runs.to_owned()
            }
        },
    };
    match shot {
        Some(shot) => shot_in(&dir, shot).context("That picture is not in the run's folder"),
        None => Ok(dir),
    }
}

#[tauri::command]
pub fn open_flicker_test_folder(run: Option<String>, shot: Option<String>) -> Reply<()> {
    reply((|| {
        let target = open_target(&runs_dir()?, run.as_deref(), shot.as_deref())?;
        let explorer = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .context("The Windows folder could not be located")?
            .join("explorer.exe");
        process::command(explorer)
            .arg(target)
            .spawn()
            .context("Opening the Benchmark v2 folder")?;
        Ok(())
    })())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeMap, ffi::OsStr};

    const BUILT_IN: Request = Request { scene: None, scene_ids: None, length_scale: None };

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Every file below `root` with its text.
    fn files(root: &Path) -> BTreeMap<String, String> {
        let mut found = BTreeMap::new();
        let mut pending = vec![root.to_owned()];
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    let name = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                    found.insert(name, fs::read_to_string(path).unwrap());
                }
            }
        }
        found
    }

    fn data_with(slots: &[&str]) -> tempfile::TempDir {
        let data = tempfile::tempdir().unwrap();
        let title = data.path().join(saves::TITLE);
        write(&title.join("settings.ini"), "a=1");
        write(&title.join("screenshots/one.png"), "picture");
        write(&title.join("saves-backup-1/x"), "backup");
        write(&title.join("profiles.txt"), "main\t0\tMe\np2\t1\tYou\n");
        for slot in slots {
            write(&title.join(format!("saves/1/s/{slot}~ab/v1/blob")), slot);
        }
        write(&title.join("saves/1/s/Player~cd/v1/blob"), "player");
        data
    }

    #[test]
    fn the_copy_takes_the_autosave_and_leaves_the_source_as_it_was() {
        let data = data_with(&["SARC0000", "SARC0015"]);
        let before = files(data.path());
        let runs = tempfile::tempdir().unwrap();
        let run = prepare_in(runs.path(), "20250101-120000", &BUILT_IN, data.path()).unwrap();
        assert_eq!(files(data.path()), before);
        let copied: Vec<String> = files(&run.data).into_keys().collect();
        let t = saves::TITLE;
        assert_eq!(
            copied,
            [
                format!("{t}/saves/1/s/Player~cd/v1/blob"),
                format!("{t}/saves/1/s/SARC0015~ab/v1/blob"),
                format!("{t}/settings.ini"),
            ]
        );
        // Writing into the copy changes nothing of the player's.
        fs::write(run.data.join(t).join("settings.ini"), "a=2").unwrap();
        assert_eq!(files(data.path()), before);
        assert_eq!(fs::read_to_string(&run.scene).unwrap(), SCENE);
        assert_eq!(run.out, runs.path().join("20250101-120000"));

        let second = prepare_in(runs.path(), "20250101-120000", &BUILT_IN, data.path()).unwrap();
        assert_eq!(second.out, runs.path().join("20250101-120000-02"));
        assert_eq!(run_dirs(runs.path()), [second.out, run.out]);
    }

    #[test]
    fn without_an_autosave_all_saves_are_copied_and_without_saves_nothing_is_made() {
        let data = data_with(&["SARC0000", "SARC0001"]);
        let runs = tempfile::tempdir().unwrap();
        let run = prepare_in(runs.path(), "a", &BUILT_IN, data.path()).unwrap();
        let saved = |root: &Path| files(&root.join(saves::TITLE).join("saves"));
        assert_eq!(saved(&run.data), saved(data.path()));

        let empty = tempfile::tempdir().unwrap();
        let none = runs.path().join("none");
        assert!(prepare_in(&none, "a", &BUILT_IN, empty.path()).is_err());
        let missing = Request { scene: Some(empty.path().join("no.txt")), scene_ids: None, length_scale: None };
        assert!(prepare_in(&none, "a", &missing, data.path()).is_err());
        assert!(!none.exists());
    }

    #[test]
    fn a_scene_file_of_ones_own_is_the_one_run() {
        let data = data_with(&["SARC0015"]);
        let runs = tempfile::tempdir().unwrap();
        let own = runs.path().join("own.txt");
        fs::write(&own, "benchmark mine\n").unwrap();
        let run = prepare_in(&runs.path().join("r"), "a", &Request { scene: Some(own), scene_ids: None, length_scale: Some(2.0) }, data.path()).unwrap();
        assert_eq!(fs::read_to_string(run.scene).unwrap(), "benchmark mine\n");
    }

    #[test]
    fn the_start_runs_the_scene_and_never_the_benchmark() {
        let run = Run { data: "d".into(), scene: "s".into(), out: "o".into() };
        let mut child = Command::new("tequila.exe");
        child
            .env("LARP_BENCHMARK", "ready")
            .env("LARP_DATA_DIR", "real")
            .env("LARP_SCENE_END", "stay");
        apply(&mut child, &run);
        let env: BTreeMap<_, _> = child.get_envs().collect();
        let get = |key: &str| env.get(OsStr::new(key)).copied();
        assert_eq!(get("LARP_BENCHMARK"), Some(None), "removed, inherited or not");
        assert_eq!(get("LARP_BENCHMARK_BACK"), Some(None));
        for (key, value) in [
            ("LARP_DATA_DIR", "d"),
            ("LARP_SCENE", "s"),
            ("LARP_SCENE_SHOTS", "o"),
            ("LARP_SCENE_END", "quit"),
            ("LARP_PROFILE", "main"),
        ] {
            assert_eq!(get(key), Some(Some(OsStr::new(value))), "{key}");
        }
    }

    fn summary_of(text: Option<&str>, files: &[&str]) -> Summary {
        let out = tempfile::tempdir().unwrap();
        if let Some(text) = text {
            fs::write(out.path().join(SUMMARY), text).unwrap();
        }
        for file in files {
            write(&out.path().join(file), "picture");
        }
        summary(out.path())
    }

    #[test]
    fn a_passed_summary_is_read() {
        // As `scene/report.rs` of the native version writes it.
        let read = summary_of(
            Some(
                r#"{"schema_version":1,"benchmark":"flicker-test","tequila_version":"1.0.1","outcome":"completed",
                "error":null,"stops":[{"name":"north","status":"passed","error":null,"clock":"12:00",
                "weather":"am_sunny","wanted":0,"invincible":true,"shots":["north-a.png","north-b.png"],
                "measures":[{"name":"north-turn","frames":1200,"duration_ms":20000.0,"fps":60.0,"p99_ms":18.5,
                "worst_ms":33.25,"unfocused":false}],"player_took_over":false}],"settings_ini":[],"scene":""}"#,
            ),
            &["north-a.png"],
        );
        assert_eq!((read.outcome.as_str(), read.benchmark.as_deref()), ("completed", Some("flicker-test")));
        assert_eq!(
            read.stops,
            [Stop {
                name: "north".into(),
                status: "passed".into(),
                error: None,
                unfocused: false,
                measures: vec![Measure {
                    name: "north-turn".into(),
                    frames: 1200,
                    duration_ms: 20000.0,
                    fps: 60.0,
                    p99_ms: 18.5,
                    worst_ms: 33.25,
                    unfocused: false,
                }],
                // The other picture is not on the disk.
                shots: vec!["north-a.png".into()],
            }]
        );
    }

    #[test]
    fn a_failed_summary_names_the_reason_and_the_lost_focus() {
        let read = summary_of(
            Some(
                r#"{"outcome":"failed","stops":[{"name":"north","status":"failed","error":"no present progress",
                "shots":[],"measures":[{"unfocused":false},{"unfocused":true}]}]}"#,
            ),
            &[],
        );
        assert_eq!(read.outcome, "failed");
        assert_eq!(read.stops[0].error.as_deref(), Some("no present progress"));
        assert!(read.stops[0].unfocused);
    }

    #[test]
    fn an_unfinished_or_missing_summary_is_never_a_good_one() {
        let read = summary_of(Some(r#"{"outcome":"incomplete","stops":[{"name":"south","status":"not_run"}]}"#), &[]);
        assert_eq!((read.outcome.as_str(), read.stops[0].status.as_str()), ("incomplete", "not_run"));
        assert_eq!(summary_of(Some(r#"{"outcome":"cancelled"}"#), &[]).outcome, "cancelled");
        assert_eq!(summary_of(Some("{}"), &[]).outcome, "incomplete");
        assert_eq!(summary_of(Some("{\"outcome\":"), &[]).outcome, "missing");
        assert_eq!(summary_of(None, &[]).outcome, "missing");
    }

    #[test]
    fn the_history_is_the_newest_runs_first() {
        let runs = tempfile::tempdir().unwrap();
        for run in ["20250101-120000", "20250102-120000", "20250102-120000-02", "not a run"] {
            write(&runs.path().join(run).join(SUMMARY), "{}");
        }
        write(&runs.path().join("zz.txt"), "");
        let names: Vec<_> = history_in(runs.path(), 2).into_iter().map(|run| run.run).collect();
        assert_eq!(names, ["20250102-120000-02", "20250102-120000"]);
        assert!(history_in(&runs.path().join("none"), 2).is_empty());
    }

    #[test]
    fn only_a_run_and_its_pictures_can_be_opened() {
        let base = tempfile::tempdir().unwrap();
        let runs = base.path().join("runs");
        write(&runs.join("a/north-a.png"), "picture");
        write(&base.path().join("out.png"), "picture");
        assert_eq!(open_target(&runs, None, None).unwrap(), runs.join("a"));
        assert_eq!(open_target(&runs, Some("a"), None).unwrap(), runs.join("a"));
        assert_eq!(open_target(&runs, Some("a"), Some("north-a.png")).unwrap(), runs.join("a/north-a.png"));
        for run in ["", ".", "..", "../a", "..\\a", "a/..", "C:", "C:\\Windows", "gone"] {
            assert!(open_target(&runs, Some(run), None).is_err(), "{run}");
        }
        for shot in ["..", "../../out.png", "..\\..\\out.png", "C:\\out.png", "scene.txt", "gone.png"] {
            assert!(open_target(&runs, Some("a"), Some(shot)).is_err(), "{shot}");
        }
    }

    fn ids(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    fn of(chosen: &[&str]) -> Request {
        Request { scene: None, scene_ids: Some(ids(chosen)), length_scale: None }
    }

    fn lines_starting<'a>(text: &'a str, verb: &str) -> Vec<&'a str> {
        text.lines().filter(|line| line.split_whitespace().next() == Some(verb)).collect()
    }

    #[test]
    fn every_built_in_scene_is_a_benchmark_the_grammar_takes() {
        for scene in &BUILT_INS {
            let steps = statements(scene.text);
            check(&steps).unwrap_or_else(|error| panic!("{}: {error}", scene.id));
            assert_eq!(steps[0][0], "benchmark", "{}", scene.id);
            assert!(seconds(scene.text) > 0);
        }
    }

    #[test]
    fn a_single_scene_is_its_own_file() {
        let data = data_with(&["SARC0015"]);
        let runs = tempfile::tempdir().unwrap();
        let run = prepare_in(runs.path(), "a", &of(&["night-lights"]), data.path()).unwrap();
        assert_eq!(fs::read_to_string(&run.scene).unwrap(), BUILT_INS[1].text);
        assert_eq!(summary(&run.out).scenes, ["night-lights"]);
        assert_eq!(compose(None, data.path()).unwrap(), (SCENE.to_owned(), ids(&["day-baseline"])));
    }

    #[test]
    fn several_scenes_make_one_benchmark_with_empty_streets_first() {
        let chosen = ids(&["crowd-traffic", "day-baseline", "rain-wet", "streaming-glide", "rain-wet"]);
        let (text, kept) = compose(Some(&chosen), Path::new("")).unwrap();
        check(&statements(&text)).unwrap();
        assert_eq!(kept, ids(&["crowd-traffic", "day-baseline", "rain-wet", "streaming-glide"]));
        assert_eq!(lines_starting(&text, "benchmark"), ["benchmark suite"]);
        let stops: Vec<_> = lines_starting(&text, "go").iter().map(|line| line.split(' ').nth(1).unwrap()).collect();
        let wanted = "north south rain-north rain-mid rain-ramp rain-bridge crowd-first crowd-second crowd-third stream-out stream-far stream-back";
        assert_eq!(stops.join(" "), wanted);
        let mut empty = vec!["empty on"];
        empty.extend(["empty off"; 6]);
        assert_eq!(lines_starting(&text, "empty"), empty);
        assert!(text.find("empty off").unwrap() > text.find("go crowd").unwrap());
        for stop in text.split("\ngo ").skip(1) {
            assert!(stop.contains("\nclock ") && stop.contains("\nweather "), "{stop}");
        }

        let all: Vec<String> = BUILT_INS.iter().map(|scene| scene.id.to_owned()).collect();
        let (full, _) = compose(Some(&all), Path::new("")).unwrap();
        check(&statements(&full)).unwrap();
        let measures = lines_starting(&full, "measure");
        assert_eq!(measures.iter().collect::<HashSet<_>>().len(), measures.len());
    }

    #[test]
    fn no_scene_or_an_unknown_one_is_refused_before_a_folder_is_made() {
        let data = data_with(&["SARC0015"]);
        let runs = tempfile::tempdir().unwrap();
        let none = runs.path().join("none");
        for chosen in [&[][..], &["nope"], &["day-baseline", "nope"], &[""], &["custom:"], &["custom:gone.txt"]] {
            assert!(prepare_in(&none, "a", &of(chosen), data.path()).is_err(), "{chosen:?}");
        }
        assert!(!none.exists());
    }

    #[test]
    fn scenes_of_ones_own_are_found_and_nothing_outside_their_folder() {
        let data = data_with(&["SARC0015"]);
        let folder = data.path().join(CUSTOM_FOLDER);
        let own = "benchmark mine\nempty on\ngo north 1 2 3 -\nshot north-a\n";
        write(&folder.join("My spot.txt"), own);
        write(&folder.join("broken.txt"), "go a 1 2\n");
        write(&folder.join("notes.md"), own);
        write(&folder.join("sub/deep.txt"), own);
        write(&folder.join("huge.txt"), &format!("{own}{}", "#".repeat(MOST_CUSTOM_BYTES as usize)));
        write(&data.path().join("outside.txt"), own);
        let found: Vec<_> = scenes_in(data.path()).into_iter().filter(|scene| scene.custom).collect();
        let listed: Vec<_> = found.iter().map(|scene| (scene.id.as_str(), scene.error.is_none())).collect();
        assert_eq!(listed, [("custom:My spot.txt", true), ("custom:broken.txt", false), ("custom:huge.txt", false)]);
        for name in ["../outside.txt", "..\\outside.txt", "sub/deep.txt", "C:\\outside.txt", "..", "notes.md", "broken.txt", "huge.txt"] {
            let id = format!("custom:{name}");
            assert!(compose(Some(&[id]), data.path()).is_err(), "{name}");
        }
        let (text, _) = compose(Some(&ids(&["day-baseline", "custom:My spot.txt"])), data.path()).unwrap();
        check(&statements(&text)).unwrap();
        assert!(text.contains("\ngo custom2-north 1 2 3 -\n") && text.contains("\nshot custom2-north-a\n"));
    }

    fn measures(text: &str) -> Vec<(String, u32)> {
        statements(text)
            .iter()
            .filter(|words| words[0] == "measure")
            .map(|words| (words[1].to_owned(), words[2].parse().unwrap()))
            .collect()
    }

    fn all_ids() -> Vec<String> {
        BUILT_INS.iter().map(|scene| scene.id.to_owned()).collect()
    }

    fn unique(text: &str, verb: &str) {
        let names: Vec<_> = statements(text).into_iter().filter(|words| words[0] == verb).map(|words| words[1]).collect();
        assert_eq!(names.iter().collect::<HashSet<_>>().len(), names.len(), "{verb}");
    }

    #[test]
    fn every_scene_at_every_length_keeps_the_grammar_and_unique_names() {
        assert_eq!(BUILT_INS.len(), 10);
        let all = all_ids();
        let mut chosen: Vec<Vec<String>> = all.iter().map(|id| vec![id.clone()]).collect();
        chosen.push(all);
        for chosen in chosen {
            let (text, _) = compose(Some(&chosen), Path::new("")).unwrap();
            let before: u32 = measures(&text).iter().map(|m| m.1).sum();
            for length in LENGTHS {
                let long = scaled(text.clone(), length).unwrap();
                check(&statements(&long)).unwrap_or_else(|error| panic!("{chosen:?} {length}: {error}"));
                for verb in ["go", "shot", "measure"] {
                    unique(&long, verb);
                }
                let after: u32 = measures(&long).iter().map(|m| m.1).sum();
                assert!((after as f32 - before as f32 * length).abs() <= measures(&text).len() as f32 * 0.5, "{chosen:?} {length}");
                assert!(measures(&long).iter().all(|m| (1..=MOST_MEASURE).contains(&m.1)));
            }
        }
    }

    #[test]
    fn at_one_the_scene_is_byte_for_byte_the_same() {
        let data = data_with(&["SARC0015"]);
        let runs = tempfile::tempdir().unwrap();
        let request = Request { length_scale: Some(1.0), ..of(&["day-baseline"]) };
        let run = prepare_in(runs.path(), "a", &request, data.path()).unwrap();
        assert_eq!(fs::read(&run.scene).unwrap(), SCENE.as_bytes());
    }

    #[test]
    fn a_length_makes_the_measures_shorter_or_longer() {
        let lengths = |length| measures(&scaled(SCENE.to_owned(), length).unwrap()).iter().map(|m| m.1).collect::<Vec<_>>();
        assert_eq!(lengths(0.5), [10, 10]);
        assert_eq!(lengths(2.0), [40, 40]);
        assert_eq!(lengths(3.0), [60, 60]);
        assert_eq!(lengths(4.0), [40, 40, 40, 40]);
        assert_eq!(measures(&scaled("measure a 1".into(), 0.5).unwrap()), [("a".to_owned(), 1)]);
    }

    #[test]
    fn a_long_measure_is_split_and_the_camera_goes_on() {
        let text = "go a 0 0 0 -\ncamera 0 0 4 -5 90\nglide 90 180 10 -5 90\nmeasure m 45\nglide 0 10 4 -5 90\nmeasure n 2\n";
        let long = scaled(text.into(), 4.0).unwrap();
        let wanted = "\ngo a 0 0 0 -\ncamera 0 0 4 -5 90\n\
            glide 30 60 6 -5 90 50\nmeasure m-p1 60\ncamera 30 60 6 -5 90 50\n\
            glide 60 120 8 -5 90 50\nmeasure m-p2 60\ncamera 60 120 8 -5 90 50\n\
            glide 90 180 10 -5 90\nmeasure m-p3 60\n\
            camera 0 0 4 -5 90\nglide 0 10 4 -5 90\nmeasure n 8\n";
        assert_eq!(long, wanted);
        check(&statements(&long)).unwrap();
        // 61 seconds are two parts.
        assert_eq!(measures(&scaled("measure a 30.5".into(), 2.0).unwrap()), [("a-p1".to_owned(), 31), ("a-p2".to_owned(), 30)]);
    }

    #[test]
    fn a_length_of_the_list_is_saved_and_any_other_refused() {
        let data = data_with(&["SARC0015"]);
        let runs = tempfile::tempdir().unwrap();
        let none = runs.path().join("none");
        for length in [0.0, -1.0, 0.25, 1.5, 5.0, f32::NAN, f32::INFINITY] {
            let request = Request { length_scale: Some(length), ..of(&["night-lights"]) };
            assert!(prepare_in(&none, "a", &request, data.path()).is_err(), "{length}");
        }
        assert!(!none.exists());
        for (stamp, length, saved) in [("a", None, 1.0), ("b", Some(0.5), 0.5), ("c", Some(4.0), 4.0)] {
            let request = Request { length_scale: length, ..of(&["night-lights"]) };
            let run = prepare_in(runs.path(), stamp, &request, data.path()).unwrap();
            let suite: serde_json::Value = serde_json::from_slice(&fs::read(run.out.join(SUITE)).unwrap()).unwrap();
            assert_eq!(suite, serde_json::json!({ "scenes": ["night-lights"], "length_scale": saved }));
            assert_eq!(summary(&run.out).scenes, ["night-lights"]);
        }
    }

    #[test]
    fn the_built_in_scene_is_the_flicker_test() {
        assert!(SCENE.lines().any(|line| line.trim() == "benchmark flicker-test"));
    }
}
