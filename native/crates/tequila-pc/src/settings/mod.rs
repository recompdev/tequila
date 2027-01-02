//! What the player set (`docs/PC_SYSTEM.md`, "Settings"): `settings.ini` beside the saves, and what comes of it.
//!
//! An option is one of three kinds. Most are the engine's: fields of its own settings, for which the console's version has no menu. They go into
//! every block of settings the engine is about to make current ([`applying`]), so that already the first one has them. Some are ours, and who hears
//! of those stands in [`tell`]. The rest are options of the program that ran this game before: there is nothing for them here yet. They stay in the
//! file as they are, and the log names those that would change something.
//!
//! The file is the player's: a key is only ever replaced in its line, when the player changes it here. An environment variable that says the same
//! wins over it.
mod controller;
mod file;
mod foreign;
mod held;
mod late;
pub(crate) mod pad_menu;
mod shape;
pub(crate) mod sound;
pub(crate) mod trials;

pub use controller::{bind_pad, keep_macro};
#[allow(unused_imports)]
pub(crate) use held::{begins_async, trees_mended};

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use larp_core::patience::Patience;
use larp_game::hooks::SettingsManager;
use larp_game::settings::{BLOCK_SIZE, Kind, Light, Ours, SETTINGS, ScreenEffect, Setting, Target, When, anothers_key, anothers_value, size, size_of, title_lists};

use crate::engine;

/// An option, and what the player wants of it.
struct Opt {
    def: &'static Setting,
    /// Which of its choices stands in the file; none: as the engine has it, or we.
    pick: Option<usize>,
    /// The choice given to this run, as in larp-hle's settings. A later apply must not see a pending restart choice.
    running: Option<usize>,
    /// What an environment variable says.
    env: Option<f64>,
    /// A texture distance, an upscaler's render scale or a frame rate between the menu's steps, until the player picks a step or resets it.
    between: Option<f64>,
    /// The engine's own value, as its first settings have it.
    own: Option<f64>,
}

impl Opt {
    fn value(&self) -> Option<f64> {
        self.env.or(self.between).or_else(|| self.running.map(|i| self.def.choices[i].value))
    }

    fn select(&mut self, pick: Option<usize>) -> bool {
        self.between = None;
        self.pick = pick;
        if matches!(when_of(self.def), When::Start(_)) {
            return false;
        }
        self.running = pick;
        true
    }

    /// A value as the file would have it.
    fn text(&self, v: f64) -> String {
        if sound::is(self.def) {
            return (v as usize).checked_sub(1).and_then(sound::label).map_or_else(|| "default".into(), |(name, _)| name);
        }
        if self.def.target == Target::MipBias && v == larp_game::settings::MIP_ZERO {
            return "0".into();
        }
        match (self.def.choices.iter().find(|c| (c.value - v).abs() < 1e-4), self.def.target) {
            (Some(c), _) => c.text.into(),
            (None, Target::OutputSize { .. }) => {
                let (w, h) = size_of(v);
                format!("{w}x{h}")
            }
            _ => format!("{}", (v * 1000.0).round() / 1000.0),
        }
    }
}

/// Tequila's F10 special case: a frame reset does not rebuild all the lighting.
pub(crate) fn when_of(def: &Setting) -> When {
    match def.key {
        "global_illumination_quality" => When::Start("changing GI during play can cause moving lights"),
        key => held_until_start(key).map_or(def.when, When::Start),
    }
}

/// Why a change of a setting that counts at once otherwise waits for the next start in this run.
pub(crate) fn held_until_start(key: &str) -> Option<&'static str> {
    match key {
        "async_compute_enabled" => held::async_waits(),
        // (An interface as wide as the picture is laid out by it. One of 16:9 has only its radar moved, at once.)
        "hud_placement" if engine::wide::plane().is_some() => Some("the interface is laid out for one place, before the game begins"),
        _ => None,
    }
}

struct State {
    path: PathBuf,
    /// Why nothing of what stands in the file counts.
    unread: Option<String>,
    /// What was turned off because the card was lost with it, and what to say of that.
    turned_off: Option<(&'static str, String)>,
    opts: Vec<Opt>,
    /// The size of the pictures the engine makes, once its first settings are current.
    output: Option<(u32, u32)>,
    /// What of the engine's own the player changed, and the engine has not heard of.
    changed: Vec<&'static str>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static TRIALS: Mutex<Option<trials::Trials>> = Mutex::new(None);

fn trials_lock() -> MutexGuard<'static, Option<trials::Trials>> {
    TRIALS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Applies startup trial recoveries before `without_what_lost_the_card` runs.
fn apply_trial_recoveries(path: &Path, opts: &mut [Opt], recoveries: Vec<trials::Recovery>) {
    for recovery in recoveries {
        let pairs: Vec<(&str, String)> = match &recovery.fallback {
            trials::Fallback::Proven(sig) => sig.pairs().map(|(k, v)| (k, v.to_owned())).collect(),
            trials::Fallback::Default => recovery.group.keys().iter().map(|&k| (k, "default".to_owned())).collect(),
            trials::Fallback::BuiltIn => {
                let key = match recovery.group {
                    trials::Group::Upscaler => "upscaler",
                    trials::Group::FrameGen => "frame_generation",
                };
                vec![(key, "off".to_owned())]
            }
        };
        let mut reverted = Vec::new();
        for (key, word) in pairs {
            let Some(o) = opts.iter_mut().find(|o| o.def.key == key) else { continue };
            if o.env.is_some() {
                continue;
            }
            if let Some(pick) = choice(o.def, &word) {
                o.pick = pick;
                o.running = pick;
                o.between = if pick.is_none() { meant(o.def, &word) } else { None };
                let _ = keep(path, o.def, &word);
                reverted.push(format!("{key}={word}"));
            }
        }
        if !reverted.is_empty() {
            let label = match recovery.group {
                trials::Group::Upscaler => "upscaler",
                trials::Group::FrameGen => "frame generation",
            };
            tracing::warn!("settings: previous {label} trial ended before 30 presents; reverted to {}", reverted.join(", "));
            crate::panels::notice(
                format!("Previous {label} setting reverted"),
                format!("The previous run ended before it was proven. Restored: {}.", reverted.join(", ")),
            );
        }
    }
}

/// Marks the active settings for `group` as on trial right before creating or recreating its feature.
pub(crate) fn trial_begin(group: trials::Group) {
    let origin = if group.overridden(|name| std::env::var(name).ok()) {
        trials::Origin::Override
    } else {
        trials::Origin::Player
    };
    let sig = {
        let guard = state();
        let Some(s) = guard.as_ref() else { return };
        trials::Signature::new(group, |key| {
            let o = s.opts.iter().find(|o| o.def.key == key)?;
            Some(o.text(o.value()?).to_owned())
        })
    };
    if let Ok(mut guard) = TRIALS.try_lock()
        && let Some(t) = guard.as_mut()
    {
        let _ = t.begin_attempt(group, sig, origin);
    }
}

/// Records one real present for `group`, promoting after 30 active presents or lifting after 30 idle presents.
pub(crate) fn trial_tick_present(group: trials::Group, active: bool) {
    if let Ok(mut guard) = TRIALS.try_lock()
        && let Some(t) = guard.as_mut()
    {
        t.tick_present(group, active);
    }
}

/// Clears active trial marks on clean exit, relaunch, or OS shutdown.
pub(crate) fn trial_clean_exit() {
    if let Ok(mut guard) = TRIALS.try_lock()
        && let Some(t) = guard.as_mut()
    {
        t.clean_exit();
    }
}

/// Allows a previously failed setting to be retried after the player explicitly selects it in the menu.
pub(crate) fn trial_forget(group: trials::Group) {
    let mut guard = trials_lock();
    if let Some(t) = guard.as_mut() {
        t.forget_failure(group);
    }
}

fn state() -> MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- The file and the environment ---------------------------------------------------------------------------------------------------------

/// The value of `hdr` that a word means, in the file and in `LARP_HDR` alike.
fn hdr_mode(text: &str) -> Option<f64> {
    match text.trim().to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" => Some(0.0),
        "1" | "on" | "true" | "yes" | "hdr10" => Some(1.0),
        "2" | "renodx" => Some(2.0),
        _ => None,
    }
}

/// The choice of `of` with this text, or with this number; `Some(None)`: `default`; none: it has no such choice.
fn choice(of: &Setting, text: &str) -> Option<Option<usize>> {
    if of.is_default_value(text) {
        return Some(None);
    }
    if sound::is(of) {
        return sound::place(of, text).map(Some);
    }
    if of.target == Target::Ours(Ours::PadFirstPerson) {
        return tequila_input::pad_camera::Bind::parse(text).map(|bind| Some(usize::from(bind.choice())));
    }
    if of.target == Target::Hdr {
        return hdr_mode(text).map(|n| Some(n as usize));
    }
    if of.target == Target::HdrUiNits {
        let n = text.parse::<f64>().ok().filter(|v| v.is_finite())?.clamp(48.0, 500.0);
        return of.choices.iter().enumerate().min_by(|(_, a), (_, b)| (a.value - n).abs().total_cmp(&(b.value - n).abs())).map(|(i, _)| Some(i));
    }
    let text = if of.target == Target::NrStyle && text.trim().eq_ignore_ascii_case("style 3") { "3" } else { text };
    let text = if of.target == Target::NrPreset { larp_game::settings::nr_preset_number(text) } else { text };
    let by_text = of.choices.iter().position(|c| c.text.eq_ignore_ascii_case(text));
    let by_number = || {
        let n = match of.target {
            Target::Warmth => part(text, -1.0, 1.0)?,
            Target::Darkening if text.parse() == Ok(-1.0) => -1.0,
            Target::Darkening | Target::NrColorTone | Target::NrLevel(_) => part(text, 0.0, 1.0)?,
            _ => text.parse::<f64>().ok()?,
        };
        of.choices.iter().position(|c| (c.value - n).abs() < 1e-4)
    };
    by_text.or_else(by_number).map(Some)
}

/// A part of the whole: "75%", "0.75".
fn part(text: &str, from: f64, to: f64) -> Option<f64> {
    let part = match text.strip_suffix('%') {
        Some(percent) => percent.trim().parse::<f64>().ok()? / 100.0,
        None => text.parse().ok()?,
    };
    (from..=to).contains(&part).then_some(part)
}

/// What the text of an option's environment variable means.
fn meant(of: &Setting, text: &str) -> Option<f64> {
    let text = text.trim();
    let word = text.to_ascii_lowercase();
    match of.target {
        // LMB v0.9.0 hooks::aim_vignette_enabled (GPL-3.0-or-later).
        // An empty override falls through to the saved choice.
        Target::ScreenEffect(ScreenEffect::AimVignette) => match word.as_str() {
            "" => None,
            "0" | "off" | "false" | "no" => Some(0.0),
            "1" | "on" | "true" | "yes" => Some(1.0),
            _ => {
                tracing::warn!("LARP_AIM_VIGNETTE={text:?} is not a switch word, treating it as on");
                Some(1.0)
            }
        },
        // Legacy zero restores the stock budget. The menu uses zero internally for Auto.
        Target::Ours(Ours::ViptBounces | Ours::ViptCells) => match word.as_str() {
            "auto" => Some(0.0),
            "0" | "stock" | "default" | "off" => Some(255.0),
            n if of.target == Target::Ours(Ours::ViptCells) => {
                n.strip_suffix('k').unwrap_or(n).parse::<u8>().ok().filter(|v| (8..=128).contains(v)).map(f64::from)
            }
            n => n.parse::<u8>().ok().filter(|v| (1..=8).contains(v)).map(f64::from),
        },
        Target::Ours(Ours::ViptHalfPaths) => match word.as_str() {
            "auto" => Some(0.0),
            "0" | "off" | "false" | "no" | "stock" => Some(1.0),
            "1" | "on" | "true" | "yes" => Some(2.0),
            _ => None,
        },
        Target::Ours(Ours::RtHighDetail) => engine::high_detail_radius(text).map(f64::from),
        Target::Ours(Ours::ViptLocalShadowCap) => engine::csm_tuning::parse_local_cap(Some(text)).map(f64::from),
        Target::Ours(Ours::ViptLocalShadows) if word == "stock" => Some(0.0),
        Target::Ours(Ours::PadFirstPerson) => tequila_input::pad_camera::Bind::parse(text).map(|bind| f64::from(bind.choice())),
        // larp-gpu's mip_bias::configured: the launcher can send offsets between menu steps.
        Target::MipBias => match word.as_str() {
            "" => None,
            "auto" | "auto-soft" | "stable" => of.choices.iter().find(|c| c.text == word).map(|c| c.value),
            _ => Some(match text.parse::<f32>() {
                Ok(0.0) => larp_game::settings::MIP_ZERO,
                Ok(n) if n.is_finite() => f64::from(n.clamp(-16.0, 16.0)),
                _ => 0.0,
            }),
        },
        Target::Hdr => hdr_mode(text),
        // (Any rate, not only those of the menus.)
        Target::UpscalerScale => text.parse().ok().filter(|n| (0.33..=1.0).contains(n)),
        // (A percentage may stand there without its sign.)
        Target::PanelScale => match text.parse::<f64>() {
            Ok(percent) if (75.0..=200.0).contains(&percent) => Some(percent / 100.0),
            _ => part(text, 0.75, 2.0),
        },
        Target::PanelOpacity => part(text, 0.2, 1.0),
        Target::PanelCorner => tequila_overlay::overlay::corner_named(text).map(f64::from),
        Target::ColorFilter => part(text, 0.0, 1.0),
        Target::Warmth => part(text, -1.0, 1.0),
        Target::Darkening if word == "custom" || text.parse() == Ok(-1.0) => Some(-1.0),
        Target::Darkening if text.ends_with('%') || text.parse::<f64>().is_ok() => part(text, 0.0, 1.0),
        Target::Reno4(field) => larp_game::settings::reno4_env(field, text),
        Target::HdrUiNits => text.parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| n.clamp(48.0, 500.0)),
        Target::HdrPaperWhite => text.parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| n.clamp(80.0, 500.0)),
        Target::Sharpening if word != "off" => text.parse().ok().filter(|v| (0.0..=1.0).contains(v)),
        Target::RayReconstruction | Target::NeuralRendering if matches!(word.as_str(), "2" | "force" | "force on") => Some(2.0),
        // (Only its own words: `raw` names another mode, which is not here.)
        Target::BeerRr => match word.as_str() {
            "0" | "off" => Some(0.0),
            "beer" => Some(1.0),
            _ => None,
        },
        Target::Field { .. } => text.parse::<u32>().ok().filter(|n| (1..=1000).contains(n)).map(f64::from),
        Target::DrawScale => part(text, 0.2, 1.5),
        Target::CrowdDensity | Target::TrafficDensity => part(text, 0.0, 1.5),
        // (Darner's variables take any number of these.)
        Target::Ours(Ours::Adapter) => text.trim_start_matches('#').parse().ok().filter(|n| (1.0..=16.0).contains(n)),
        Target::Ours(Ours::Pace) if text.parse::<u32>().is_ok() => text.parse().ok().filter(|n| (0.0..=64.0).contains(n)),
        Target::Ours(Ours::PreloadWorkers) if text.parse::<u32>().is_ok() => text.parse().ok().filter(|n| (0.0..=64.0).contains(n)),
        Target::Ours(Ours::PauseIdle) if text.parse::<u32>().is_ok() => text.parse().ok(),
        Target::Light(Light::Estimate | Light::Neutral | Light::Reflections | Light::Air | Light::Mirror) if text.parse::<f64>().is_ok() => {
            text.parse().ok().filter(|n| (0.0..=16.0).contains(n))
        }
        Target::Ours(Ours::SpeakerVolume) => part(text, 0.0, 8.0),
        Target::Ours(Ours::HdrBrightness) if text.parse::<f64>().is_ok_and(f64::is_finite) => text.parse().ok().map(|n: f64| n.clamp(0.25, 4.0)),
        // (The least the title is told of is 100.)
        Target::Ours(Ours::HdrPeak) if text.parse::<f64>().is_ok_and(f64::is_finite) => text.parse().ok().map(|n: f64| if n > 0.0 { n.clamp(100.0, 10_000.0) } else { 0.0 }),
        Target::Exposure if word != "off" => text.parse().ok().filter(|v| (-2.0..=2.0).contains(v)),
        Target::HudScale => part(text, 0.5, 1.5),
        // (Any whole percent, also without the sign.)
        Target::Ours(Ours::AudioVolume) => text.trim_end_matches('%').trim_end().parse::<u8>().ok().filter(|&v| v <= 100).map(f64::from),
        Target::Ours(Ours::AudioCores) if word == "auto" => Some(0.0),
        // larp-gpu's framewarp::parse_reach_env, shared by the panel and renderer.
        Target::FrameWarpReach => text.parse::<f32>().ok().filter(|v| v.is_finite()).map(|v| f64::from(v.clamp(0.5, 15.0))),
        // Tequila's larp-hle::settings::env_value: these names are not boolean switches.
        Target::FrameGenerator | Target::Upscaler | Target::FrameGeneration | Target::Reflex => match (of.target, text) {
            (Target::FrameGeneration, "0") | (Target::Upscaler, "0") => Some(0.0),
            (Target::FrameGeneration, "1" | "2") => Some(1.0),
            (Target::FrameGeneration, "3") => Some(2.0),
            (Target::FrameGeneration, "4") => Some(3.0),
            (Target::FrameGeneration, "5") => Some(4.0),
            (Target::FrameGeneration, "6") => Some(5.0),
            (Target::FrameGenerator | Target::Upscaler, "1" | "2" | "3" | "4") => text.parse().ok(),
            _ => of.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text)).map(|c| c.value),
        },
        // (A letter or its number, also of models the menu does not have; 0: the library's own choice.)
        Target::DlssPreset | Target::RrPreset => match (text.parse::<u32>(), word.as_bytes()) {
            // larp-gpu/src/dlss.rs::parse_preset accepts any u32 for SR. RR has its own range.
            (Ok(n), _) if of.target == Target::DlssPreset || n <= 15 => Some(f64::from(n)),
            (_, b"auto") if of.target == Target::RrPreset => Some(0.0),
            (_, [letter @ b'a'..=b'o']) => Some(f64::from(letter - b'a' + 1)),
            _ => None,
        },
        // (As the overlay itself reads it: what is no other word is all of it.)
        Target::OverlayMode => match word.as_str() {
            "off" | "false" | "no" => Some(0.0),
            "mini" => Some(1.0),
            "small" | "simple" => Some(2.0),
            _ => Some(3.0),
        },
        _ if of.key.ends_with("_key") => match word.as_str() {
            "0" | "none" => Some(0.0),
            _ => choice(of, text).flatten().map(|i| of.choices[i].value),
        },
        Target::OutputSize { .. } => larp_game::settings::output_choice(text).map(|(w, h)| size(w, h)),
        Target::DisplayMode => match word.as_str() {
            "windowed" | "window" | "0" => Some(0.0),
            "borderless" | "borderless-fullscreen" | "borderless_fullscreen" | "fullscreen" | "exclusive" | "1" => Some(1.0),
            _ => None,
        },
        _ => match (choice(of, text).flatten(), word.as_str()) {
            (Some(i), _) => Some(of.choices[i].value),
            (None, "off" | "false" | "no") => Some(0.0),
            (None, "on" | "true" | "yes") => Some(1.0),
            _ => None,
        },
    }
}

/// Use the same environment name at startup and when F1 shows what fixed a row.
fn variable_for(name: &'static str, set: impl Fn(&str) -> bool) -> &'static str {
    let fallback = match name {
        "LARP_DLSS_RR_PRESET" => "LARP_RR_PRESET",
        "LARP_FOG_FILTER" => "DARNER_FOG_FILTER",
        "LARP_PANEL_CORNER" => "LARP_HUD_SIDE",
        _ => return name,
    };
    if !set(name) && set(fallback) { fallback } else { name }
}

pub(crate) fn variable(name: &'static str) -> &'static str {
    variable_for(name, |key| std::env::var_os(key).is_some_and(|v| !v.is_empty()))
}

fn environment(of: &Setting) -> Option<f64> {
    let name = variable(of.env?);
    let text = std::env::var(name).ok()?;
    if of.target == Target::PathTracing {
        let mode = crate::render::pt::boot_override();
        if mode.is_none() {
            tracing::warn!("settings: {name}={text} is neither 1 nor 0; the file counts");
        }
        return mode.map(|mode| f64::from(mode as u8));
    }
    // (The launcher's switch, which it always says: only what the overlay starts with until the player has chosen something in the game.)
    if of.target == Target::OverlayMode && matches!(text.trim(), "" | "0" | "1") {
        return None;
    }
    // (The launcher's switch too. It keeps the choice in the file, and what was chosen there in the game counts: `render::renewed`.)
    if of.target == Target::Ours(Ours::SteadyLight) {
        return None;
    }
    let value = meant(of, &text);
    if value.is_none() {
        tracing::warn!("settings: {name}={text} is nothing {} can be; the file counts", of.key);
    }
    value
}

/// The last valid choice wins. A generated default for a texture scale yields to an explicit value.
fn options(path: &Path, file: &file::File) -> Vec<Opt> {
    options_with(path, file, foreign::count())
}

/// `legacy`: other programs' keys may count as ours ([`foreign`]).
fn options_with(path: &Path, file: &file::File, legacy: bool) -> Vec<Opt> {
    let mut brought = Vec::new();
    let mut opts: Vec<_> = SETTINGS.iter().map(|def| Opt { def, pick: None, running: None, env: environment(def), between: None, own: None }).collect();
    for line in file.strays() {
        tracing::warn!("settings: {} line {line}: no `key = value`", path.display());
    }
    for e in file.entries() {
        let at = format!("{} line {}", path.display(), e.line);
        let Some(o) = opts.iter_mut().find(|o| o.def.key == e.key) else {
            if e.key == sound::NAME || pad_menu::is(e.key) {
                continue;
            }
            if anothers_key(e.key) {
                tracing::debug!("settings: {at}: {} is another program's, and stays as it is", e.key);
            } else if let Some(line) = foreign::line(e.key, e.value) {
                match line {
                    foreign::Line::Ours(key, value) if legacy && !file.entries().any(|e| e.key == key) => {
                        tracing::info!("settings: {at}: {} = {} counts as {key} = {value} (LARP_LEGACY_SETTINGS=0: not)", e.key, e.value);
                        if let Some(o) = opts.iter_mut().find(|o| o.def.key == key) {
                            o.pick = choice(o.def, value).flatten();
                        }
                    }
                    _ => brought.push(e.key),
                }
            } else {
                tracing::warn!("settings: {at}: nobody knows `{}`", e.key);
            }
            continue;
        };
        // (As in Tequila: the size is given at the start, not in this file.)
        if o.def.at_launch() {
            if !e.value.eq_ignore_ascii_case("default") {
                let by = o.def.env.unwrap_or_default();
                tracing::warn!("settings: {at}: {} is given at the start ({by}), not in this file; it does not count", e.key);
            }
            continue;
        }
        let pick = choice(o.def, e.value);
        if pick.is_none() && let Some((min, max)) = texture_distance(e.key).or_else(|| render_scale(o.def)).or_else(|| frame_rate(o.def))
            && let Ok(n) = e.value.parse::<f64>() && (min..=max).contains(&n) && (frame_rate(o.def).is_none() || n.fract() == 0.0)
        {
            o.pick = None;
            o.between = Some(n);
            continue;
        }
        match pick {
            // An edit in [picture] may precede the generated 'default' in [untested].
            Some(None) if (o.pick.is_some() || o.between.is_some()) && texture_distance(e.key).is_some() => {
                tracing::info!("settings: {at}: keeping the explicit {} above this duplicate default", e.key);
            }
            Some(pick) => {
                o.pick = pick;
                o.between = None;
            }
            // (`#` begins a comment here, so `adapter = #2` reads as nothing, too: the start reads that key by itself, `start::card_options`.)
            None if e.key == "adapter" && e.value.trim().is_empty() => o.pick = None,
            None if anothers_value(e.key, e.value) => {
                o.pick = None;
                tracing::info!("settings: {at}: {} = {} is another program's; here it is the default", e.key, e.value);
            }
            None => tracing::warn!("settings: {at}: {} is one of {}, not `{}`", e.key, file::values(o.def), e.value),
        }
    }
    if !brought.is_empty() {
        tracing::info!("settings: {}: another program's, and they do nothing here: {}", path.display(), brought.join(", "));
    }
    let last = |key| file.entries().filter(|e| e.key == key).last().map(|e| e.value);
    if let (Some(o), Some(id), Some(name)) = (opts.iter().find(|o| sound::is(o.def)), last(sound::DEVICE), last(sound::NAME)) {
        sound::named(o.def, id, name);
    }
    for o in &mut opts {
        o.running = o.pick;
    }
    opts
}

/// Not in a new file, which has the same options as Tequila's own: it stands there from the first choice in the menu on. (The launcher's presets take it
/// out again: `NATIVE_QUALITY` in its settings.rs.)
fn once_chosen(of: &Setting) -> bool {
    of.target == Target::RrPreset
}

/// How long somebody else may have the file for himself.
const PATIENCE: Duration = Duration::from_secs(3);

fn read(path: &Path) -> std::io::Result<Option<String>> {
    match Patience::of(PATIENCE).with(|| larp_core::text::read(path)) {
        Ok(text) if text.contains('\0') => Err(std::io::Error::other("it has bytes that are no text")),
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Puts `text` in the place of the file, which still has to say `before` (nothing: there is none). Either all of it is there afterwards or nothing
/// has changed.
fn write(path: &Path, before: Option<&str>, text: &str) -> std::io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let new = path.with_extension(format!("ini.{}.{}.new", std::process::id(), NEXT.fetch_add(1, Relaxed)));
    let mut file = std::fs::File::create_new(&new)?;
    let done = (|| {
        std::io::Write::write_all(&mut file, text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        Patience::of(PATIENCE).with(|| {
            if read(path)?.as_deref() != before {
                return Err(std::io::Error::other("somebody else changed it meanwhile"));
            }
            std::fs::rename(&new, path)
        })
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

/// Writes what is chosen for one option into the file. One after the other, and each what is chosen by then: of two changes in quick succession the last
/// one stands there.
fn keep_chosen(path: &Path, of: &'static Setting) -> Result<(), String> {
    let _one = one_writes();
    let pick = state().as_ref().and_then(|s| s.opts.iter().find(|o| o.def.key == of.key)?.pick);
    if sound::is(of) {
        let output = pick.and_then(sound::output);
        let [id, name] = output.map_or([const { String::new() }; 2], |output| [output.id, output.name]);
        let lines = [(of.key, if id.is_empty() { "default" } else { &id }), (sound::NAME, &name)];
        let kept = keep_lines(path, &lines, file::section(of.page));
        return kept.map_err(|e| format!("it counts until the game ends; it is not kept: {e}"));
    }
    let kept = keep(path, of, pick.map_or("default", |i| of.choices[i].text));
    kept.map_err(|e| format!("it counts until the game ends; it is not kept: {e}"))
}

/// Changes of the file go one after the other.
fn one_writes() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The settings are there once in a program: tests that put others in their place go one after the other.
#[cfg(test)]
pub(crate) fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    ALONE.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
pub(crate) fn hold_writes() -> MutexGuard<'static, ()> {
    one_writes()
}

/// Writes a value for one option into the file, as it is by now.
fn keep(path: &Path, of: &Setting, value: &str) -> std::io::Result<()> {
    keep_line(path, of.key, value, file::section(of.page))
}

fn keep_line(path: &Path, key: &str, value: &str, section: &str) -> std::io::Result<()> {
    keep_lines(path, &[(key, value)], section)
}

fn keep_lines(path: &Path, lines: &[(&str, &str)], section: &str) -> std::io::Result<()> {
    let before = read(path)?;
    let mut file = file::File::parse(&before.clone().unwrap_or_else(file::default_text));
    for (key, value) in lines {
        file.set(key, value, section);
        if *value == "default" && texture_distance(key).is_some() {
            // File::set replaces only the last occurrence. Preserve earlier overrides as comments
            // so a menu reset still counts when the file is read again.
            let mut duplicates: Vec<_> = file.entries().filter(|e| e.key == *key).map(|e| e.line).collect();
            duplicates.pop();
            if !duplicates.is_empty() {
                let text = file.text();
                let mut reset = String::with_capacity(text.len());
                for (i, line) in text.trim_start_matches('\u{feff}').split_inclusive('\n').enumerate() {
                    if i == 0 && text.starts_with('\u{feff}') {
                        reset.push('\u{feff}');
                    }
                    if duplicates.contains(&(i + 1)) {
                        reset.push_str("; ");
                    }
                    reset.push_str(line);
                }
                file = file::File::parse(&reset);
            }
        }
    }
    write(path, before.as_deref(), &file.text())
}

/// Reads the player's settings (a file with every option at its default is written if there is none) and tells everybody of ours. Once, before the
/// engine is changed.
pub fn load(path: PathBuf) {
    let mut unread = None;
    let text = match read(&path) {
        Ok(Some(text)) => text,
        Ok(None) => {
            let text = file::default_text();
            if let Err(e) = write(&path, None, &text) {
                tracing::warn!("settings: {} is not written: {e}", path.display());
            }
            text
        }
        Err(e) => {
            tracing::warn!("settings: {} is not read, everything is as if nothing were set: {e}", path.display());
            unread = Some(format!("settings.ini was not read, and nothing in it counts until the next start: {e}"));
            crate::panels::notice("settings.ini was not read", "Nothing in it counts until the next start. The log says why.");
            String::new()
        }
    };
    let file = file::File::parse(&text);
    tequila_input::pad_bindings::load(file.entries().map(|e| (e.key, e.value)));
    pad_menu::load(file.entries().map(|e| (e.key, e.value)));
    let mut opts = options(&path, &file);
    let (loaded_trials, recoveries) = trials::Trials::load(&path);
    apply_trial_recoveries(&path, &mut opts, recoveries);
    *trials_lock() = Some(loaded_trials);
    let turned_off = without_what_lost_the_card(&path, &mut opts);
    path_tracing_brings_its_denoiser(&mut opts);
    let set = opts.iter().filter(|o| o.value().is_some());
    let (later, now): (Vec<_>, Vec<_>) = set.partition(|o| idle(o.def));
    let [now, later] = [now, later].map(|some| some.into_iter().filter_map(|o| Some((o.def.key, o.text(o.value()?)))).collect::<Vec<_>>());
    crate::session::settings(&path, &now, &later, opts.len());
    opts.iter().for_each(tell);
    crate::render::generate::at_start();
    *state() = Some(State { path, unread, turned_off, opts, output: None, changed: Vec::new() });
}

/// The player's own folder: where the settings are, and beside them the saves. (Tequila has no other one: `LARP_DATA_DIR`, which its launcher names,
/// else a folder `data` beside the program, else `%LOCALAPPDATA%\larp\data`; `larp-core` finds it.)
pub(crate) fn home() -> Option<PathBuf> {
    state().as_ref().and_then(|s| Some(s.path.parent()?.to_owned()))
}

/// What the player should know of the file.
// (For a menu to show: a notice and the log say it so far.)
#[allow(dead_code)]
pub(crate) fn trouble() -> Option<String> {
    let guard = state();
    let s = guard.as_ref()?;
    s.unread.clone().or_else(|| s.turned_off.as_ref().map(|(_, said)| said.clone()))
}

/// Beside the settings: the option the card was lost with, for the next start.
fn loss(path: &Path) -> PathBuf {
    path.with_file_name("lost-with.txt")
}

/// The card's device is gone, or a library crashed, and this option, which is on, may be why: the next start turns it off. (The program ends now.)
pub(crate) fn off_after_loss(key: &str) {
    // (Whoever has the settings now may never give them back.)
    let Some(path) = STATE.try_lock().ok().and_then(|s| s.as_ref().map(|s| loss(&s.path))) else { return };
    match std::fs::write(&path, key) {
        Ok(()) => tracing::warn!("settings: the run ends with {key} on, which may be why: the next start turns it off"),
        Err(e) => tracing::warn!("settings: the run ends with {key} on, which the next start does not know: {e}"),
    }
}

/// Turns off what the last run lost the card with, in the file too: which, and what to say of it.
fn without_what_lost_the_card(path: &Path, opts: &mut [Opt]) -> Option<(&'static str, String)> {
    let key = std::fs::read_to_string(loss(path)).ok()?;
    if let Err(e) = std::fs::remove_file(loss(path)) {
        tracing::warn!("settings: {} stays: {e}", loss(path).display());
    }
    let o = opts.iter_mut().find(|o| o.def.key == key.trim() && o.value() != Some(0.0) && o.value().is_some())?;
    o.pick = choice(o.def, "off")?;
    o.running = o.pick;
    let said = format!("{} is off: with it on the graphics card stopped, or its library crashed, in the last run. You can turn it on again here.", o.def.label);
    tracing::warn!("settings: {said}");
    // (Seen as soon as there is a picture: nobody looks into the log for a row that went off by itself.)
    crate::panels::notice(format!("{} is off now", o.def.label), "The last run ended because of it. F10 has the switch.");
    if let Err(e) = keep(path, o.def, "off") {
        tracing::warn!("settings: {} = off is not kept: {e}", o.def.key);
    }
    Some((o.def.key, said))
}

/// Path Tracing works only with DLSS and Ray Reconstruction, whose default is off. Whoever chose the one and said nothing of the other gets both;
/// what he did choose stays (`render::start` says that Path Tracing does not run then).
fn path_tracing_brings_its_denoiser(opts: &mut [Opt]) {
    if path_tracing_lacks(opts) != [("ray_reconstruction", "on")] {
        return;
    }
    if let Some(o) = opts.iter_mut().find(|o| o.def.target == Target::RayReconstruction && o.value().is_none()) {
        o.pick = choice(o.def, "on").flatten();
        o.running = o.pick;
        tracing::info!("settings: ray_reconstruction = on, which path_tracing needs");
    }
}

/// What has to be chosen beside Path Tracing for it to run, as far as it is on.
fn path_tracing_lacks(opts: &[Opt]) -> Vec<(&'static str, &'static str)> {
    let value = |target| opts.iter().find(|o| o.def.target == target).and_then(Opt::value);
    if value(Target::PathTracing).is_none_or(|v| v == 0.0) {
        return Vec::new();
    }
    let lacks = [
        (value(Target::Upscaler).is_some_and(|v| v != 1.0), ("upscaler", "dlss")),
        (value(Target::RayReconstruction).is_none_or(|v| v == 0.0), ("ray_reconstruction", "on")),
    ];
    lacks.into_iter().filter_map(|(lacks, what)| lacks.then_some(what)).collect()
}

/// The player turned Path Tracing on in a menu: what it needs goes on with it, as in the launcher, and he hears why it does not start yet.
fn path_tracing_chosen(path: &Path) {
    let lacks = state().as_ref().map_or_else(Vec::new, |s| path_tracing_lacks(&s.opts));
    if crate::render::pt::rr_offered() {
        for (key, value) in lacks {
            let done = named(key, value).and_then(|pick| take(key, pick)).and_then(|(_, def)| keep_chosen(path, def));
            if let Err(why) = done {
                tracing::warn!("settings: path_tracing needs {key} = {value}: {why}");
            }
        }
    }
    if wanted(Target::PathTracing).is_some_and(|v| v != 0.0)
        && let Some(why) = crate::render::pt::why_not_now()
    {
        crate::panels::notice("Path Tracing", why);
    }
}

// ---- What is ours -------------------------------------------------------------------------------------------------------------------------

/// Tells who has to know of an option that is not only a field of the engine's settings.
fn tell(o: &Opt) {
    let value = o.value();
    match o.def.target {
        // (The engine counts its time by the field; how long a frame really takes is the renderer's.)
        Target::Field { .. } if o.def.key == "frame_rate" => crate::render::frames::limit(value.map(|v| v.round() as u32)),
        Target::DisplayMode => crate::system::window::covers(value != Some(0.0)),
        Target::HudPlacement => crate::render::laid::set_radar_at_edge(value == Some(1.0)),
        Target::HudScale => crate::render::laid::set_radar_scale(value.unwrap_or(1.0) as f32),
        Target::Warmth => crate::render::laid::set_warmth(value.unwrap_or(0.0) as f32),
        Target::SharperTextures => engine::texture_distance::sharper(value),
        Target::NrPasses => crate::render::neural::ask_passes(value.unwrap_or(1.0) as u32),
        Target::NrColorTone => crate::render::neural::ask_color(value.unwrap_or(1.0) as f32),
        Target::Exposure => crate::render::laid::set_exposure(value.unwrap_or(0.0) as f32),
        Target::NeuralRendering => {
            crate::render::neural::ask_force(value == Some(2.0));
            crate::render::neural::ask(value.is_some_and(|v| v != 0.0));
        }
        Target::NeuralRenderingScale => crate::render::neural::ask_part(value.map_or(crate::render::neural::USUAL_PART, |part| part as f32)),
        Target::NrLevel(of) => crate::render::neural::ask_level(of, value.map(|v| v as f32)),
        Target::NrPreset => crate::render::neural::ask_preset(value.map(|v| v as u32)),
        Target::NrStyle => crate::render::neural::ask_style(value.map(|v| v as u32)),
        Target::FrameGeneration => crate::render::generate::ask(value.unwrap_or(0.0) as u32),
        Target::FrameGenerator => crate::render::generate::ask_generator(value.map(|v| v as u32)),
        Target::TextureDetail => engine::leave_out_levels(value.unwrap_or(0.0) as u32),
        Target::FirstPerson => engine::first_person::set(value == Some(1.0)),
        Target::FirstPersonPrompt => engine::first_person::offer(value == Some(1.0)),
        Target::FirstPersonFov => engine::view_angle::set(value.map(|v| v as f32).filter(|&v| v > 0.0)),
        Target::ThirdPersonFov => engine::view_angle::set_third_person(value.map(|v| v as f32).filter(|&v| v > 0.0)),
        Target::CrowdDensity => engine::crowds::set_people(value.map(|v| v as f32)),
        Target::TrafficDensity => engine::crowds::set_cars(value.map(|v| v as f32)),
        Target::ColorFilter => engine::color_filter::set(value.map(|v| v as f32)),
        Target::Hdr => crate::render::hdr::set(crate::render::hdr::Mode::of(value)),
        Target::Reno4(field) => crate::reno4::set(field, value.map(|v| v as f32)),
        Target::HdrUiNits => crate::render::hdr::set_ui_nits(value.unwrap_or(203.0) as f32),
        Target::HdrPaperWhite => crate::render::hdr::set_white(value.map(|v| v as f32)),
        Target::RainFix | Target::WeatherLook => tell_rain(o.def.target, value),
        Target::Reflex => crate::render::reflex::set(value),
        Target::MenuKey => crate::panels::tequila::settings_are(Target::MenuKey, value),
        Target::FrameWarp => crate::render::warp::ask(value == Some(1.0)),
        Target::FrameWarpReach => crate::render::warp::ask_reach(value),
        Target::NvapiCvv => crate::render::cvv::ask(value == Some(1.0)),
        Target::ScreenEffect(effect) => {
            if effect == ScreenEffect::Vignette {
                crate::reno4::master_vignette(value != Some(0.0));
            }
            engine::effects::keep(effect, value != Some(0.0));
            if effect == ScreenEffect::DepthOfField {
                engine::effects::focus_in_cutscenes_only(value == Some(2.0));
            }
        }
        Target::Darkening => engine::effects::darken(value.map(|v| v as f32)),
        Target::Light(of) => crate::render::light::set(of, value),
        Target::MipBias => {
            crate::render::samplers::set_bias(value);
            engine::texture_distance::bias(value);
        }
        Target::Upscaler => crate::render::upscaler::ask(value.map(|v| v as u32)),
        Target::UpscalerScale => crate::render::upscaler::ask_part(value),
        Target::DlssPreset => crate::render::dlss::ask_model(value.map(|v| v as u32)),
        Target::RrPreset => crate::render::rr::ask_model(value.map_or(0, |v| v as u32)),
        Target::Fsr4Int8 => crate::render::fsr::ask_own(value == Some(1.0)),
        Target::FsrVersion => crate::render::fsr::ask_3_1(value == Some(3.1)),
        Target::PathTracing => {
            // VIPT 0.4.2 by noasden replaces legacy Native Path Tracing unless LARP_LEGACY_PT=1.
            let legacy = std::env::var("LARP_LEGACY_PT").ok().as_deref() == Some("1");
            let mode = if legacy {
                crate::render::pt::ProfileMode::from_u8(value.unwrap_or_default() as u8)
            } else {
                crate::render::pt::ProfileMode::Off
            };
            if let Err(why) = crate::render::pt::ask_mode(mode as u8) {
                tracing::warn!(why, ?mode, "Path Tracing unavailable");
            }
        }
        Target::StandaloneRtao => {
            if let Err(why) = crate::render::pt::ask_rtao(value == Some(1.0)) {
                tracing::warn!(why, "Standalone RTAO unavailable");
            }
        }
        Target::Vipt => crate::render::vipt::ask(value == Some(1.0)),
        Target::ViptProfile => crate::render::vipt::ask_profile(["normal", "light", "high", "max"][value.map_or(0, |v| v as usize).min(3)]),
        Target::ViptSplit => crate::render::vipt::ask_split(value == Some(1.0)),
        Target::RayReconstruction => {
            crate::render::rr::ask_force(value == Some(2.0));
            crate::render::rr::ask(value.is_some_and(|v| v != 0.0));
        }
        Target::Sharpening => crate::render::sharpen::ask(value),
        Target::Sharpener => crate::render::sharpen::ask_kind(value.map_or(0, |v| v as u32)),
        Target::Ours(what) => tell_ours(what, value),
        of @ (Target::PanelScale | Target::PanelOpacity | Target::PanelCorner | Target::PerfAlerts | Target::F10Style | Target::OverlayMode | Target::OverlayKey | Target::FirstPersonKey) => crate::panels::tequila::settings_are(of, value),
        Target::BeerRr => crate::render::raw::ask(value == Some(1.0)),
        // Fields of the engine's settings go to it with them ([`applying`], [`changing`]); so does how far things are drawn.
        // (Full-detail reflections are asked for once, before the engine runs: `engine::ultra`.)
        Target::Field { .. } | Target::OutputSize { .. } | Target::DrawScale | Target::FullReflections => {}
    }
}

/// Rain that falls: by the row `weather`, else by `rain_fix`, else as the launcher says, which has it on unless `LARP_RAIN_FIX` is off, as Tequila
/// does. (Every weather in turn is a change of the engine's code: `engine::weathers`.)
fn tell_rain(of: Target, value: Option<f64>) {
    static SAID: Mutex<[Option<f64>; 2]> = Mutex::new([None; 2]);
    let [weather, rain] = {
        let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
        said[usize::from(of == Target::RainFix)] = value;
        *said
    };
    let usual = || !std::env::var("LARP_RAIN_FIX").is_ok_and(|v| ["0", "off", "false"].contains(&v.trim().to_ascii_lowercase().as_str()));
    engine::rain::set(Some(weather.is_some_and(|v| v > 0.0) || rain.map_or_else(usual, |v| v != 0.0)));
}

/// (What is only asked for, [`wanted`], needs no word: the threads' and the pictures' folder.)
fn tell_ours(what: Ours, value: Option<f64>) {
    match what {
        Ours::ViptVanillaSun => crate::render::vipt::ask_vanilla_sun(value != Some(0.0)),
        Ours::ViptBounces => crate::render::vipt::ask_bounces(value.unwrap_or(0.0) as u8),
        Ours::ViptHalfPaths => crate::render::vipt::ask_half_paths(value.unwrap_or(0.0) as u8),
        Ours::ViptCells => crate::render::vipt::ask_cells(value.unwrap_or(0.0) as u8),
        Ours::ViptFusedGuides => crate::render::vipt::ask_fused_guides(value != Some(0.0)),
        Ours::RtHighDetail => engine::ask_high_detail(value.unwrap_or(24.0) as f32),
        Ours::ViptLocalShadows => engine::csm_tuning::ask_vipt_local_shadows(value != Some(0.0)),
        Ours::ViptLocalShadowCap => engine::csm_tuning::ask_vipt_local_shadow_cap(value.unwrap_or(10.0) as u8),
        Ours::PadFirstPerson => tequila_input::pad_camera::set_binding(value.unwrap_or(0.0) as u8),
        Ours::Adapter => crate::render::choose_card(value.map(|v| v as usize)),
        Ours::Pace => crate::render::refresh::set_pace(value.unwrap_or(0.0) as i32),
        Ours::DarkTitle => crate::system::comfort::dark_title(value.filter(|&v| v < 2.0).map(|v| v != 0.0)),
        Ours::AntiLag2 => crate::render::antilag::request(value == Some(1.0)),
        Ours::KeepAwake => crate::system::comfort::keep_awake(value != Some(0.0)),
        Ours::PauseIdle => crate::render::idle::set(Duration::from_secs(value.unwrap_or(0.0) as u64)),
        Ours::RecordSide => crate::system::hold_render_threads(value != Some(0.0)),
        Ours::SkipIntro => crate::system::skip_films(value.unwrap_or(0.0) as u8),
        Ours::SkipStart => tequila_input::answer_start_screen(value == Some(1.0)),
        Ours::SpeakerVolume => tequila_sound::set_echo(value.unwrap_or(1.0) as f32),
        Ours::AudioDevice | Ours::AudioVolume | Ours::AudioMuteBackground | Ours::AudioSpeakers | Ours::AudioLatency | Ours::AudioRealtime => sound::tell(what, value),
        Ours::PreloadWorkers => crate::render::set_compile_threads(value.unwrap_or(0.0) as u32),
        Ours::Stretch => crate::render::canvas::set_stretch(value == Some(1.0)),
        Ours::PauseBars => crate::render::canvas::set_pause_bars(value != Some(0.0)),
        Ours::CutsceneBars => {
            // (Before the engine is there its code is not known yet: `install` asks again.)
            crate::engine::cutscene_bars::show(value != Some(0.0));
        }
        Ours::CutsceneGate => crate::render::generate::rest_in_cutscenes(value == Some(1.0)),
        Ours::WaterSteady => crate::render::raw::ask_water_steady(value.unwrap_or(0.0) as u32),
        Ours::WaterBrightness => crate::render::raw::ask_water_brightness(value.unwrap_or(1.0)),
        Ours::WaterSharpness => crate::render::raw::ask_water_sharpness(value.unwrap_or(2.0) as u32),
        Ours::HdrBrightness => crate::render::hdr::set_brightness(value.unwrap_or(1.0) as f32),
        Ours::DolbyVision => crate::render::hdr::dolby::set(crate::render::hdr::dolby::Mode::of(value)),
        Ours::HdrPeak => crate::render::hdr::set_peak(value.unwrap_or(0.0) as f32),
        Ours::CameraNotice | Ours::ScreenshotFolder | Ours::PhotoMode | Ours::AspectRatio | Ours::Supersampling | Ours::AudioCores | Ours::SteadyLight => {}
    }
}

/// Which folder pictures of the screen go to, as the file names it: `tequila`, `pictures` or `captures`. (`LARP_SCREENSHOT_DIR` comes before it, and may
/// name any folder.)
pub fn screenshot_folder() -> &'static str {
    match wanted(Target::Ours(Ours::ScreenshotFolder)) {
        Some(1.0) => "pictures",
        Some(2.0) => "captures",
        _ => "tequila",
    }
}

/// What the player chose for an option, if he did.
pub(crate) fn value_of(key: &str) -> Option<f64> {
    state().as_ref()?.opts.iter().find(|o| o.def.key == key)?.value()
}

pub(crate) fn wanted(target: Target) -> Option<f64> {
    state().as_ref()?.opts.iter().find(|o| o.def.target == target)?.value()
}

/// Whether one of the engine's effects of the screen stays.
pub fn screen_effect_kept(effect: ScreenEffect) -> bool {
    let value = |what| wanted(Target::ScreenEffect(what));
    if effect == ScreenEffect::AimVignette {
        return aim_vignette_kept(value(effect), value(ScreenEffect::Vignette), value(ScreenEffect::DarkEdges));
    }
    value(effect) != Some(0.0)
}

// Native exposes the general vignette and the dark edges separately. Only
// an explicit choice for aiming takes precedence over both, at startup.
fn aim_vignette_kept(aim: Option<f64>, vignette: Option<f64>, dark_edges: Option<f64>) -> bool {
    aim.map_or(vignette != Some(0.0) && dark_edges != Some(0.0), |v| v != 0.0)
}

/// The size of the picture the engine is to make, if the player chose one.
pub fn output() -> Option<(u32, u32)> {
    Some(chosen(&state().as_ref()?.opts)?.0.output)
}

/// The size of the window's picture as the engine's settings have it, once it has asked for them.
pub(crate) fn picture() -> Option<(u32, u32)> {
    state().as_ref()?.output
}

/// What `resolution` comes to with `aspect_ratio` and `supersampling`, and what of it cannot be.
fn chosen(opts: &[Opt]) -> Option<(shape::Shape, Option<String>)> {
    // (A size the engine lists gives way to the one in `uw-options.ini`: `LARP_ULTRAWIDE=1`.)
    let given = opts.iter().find(|o| o.def.at_launch())?.value();
    if let Some(output) = engine::wide::asked().filter(|_| given.is_none_or(|v| title_lists(size_of(v).0, size_of(v).1))) {
        return Some((shape::Shape { output, smaller: None }, None));
    }
    let given = given?;
    let ours = |what| opts.iter().find(|o| o.def.target == Target::Ours(what)).and_then(Opt::value).unwrap_or(0.0);
    let small = std::env::var("LARP_CONSOLE").is_ok_and(|which| which.trim().eq_ignore_ascii_case("series-s"));
    Some(shape::shape(size_of(given), ours(Ours::AspectRatio) as usize, ours(Ours::Supersampling), small))
}

/// An environment variable says that the engine's own upscaler stays, so no other can be chosen while the game runs either.
pub fn upscaler_kept() -> bool {
    state().as_ref().and_then(|s| s.opts.iter().find(|o| o.def.target == Target::Upscaler)?.env) == Some(0.0)
}

/// Whether the figures of how the game runs are on the right side and at the bottom, and how large they are.
pub(crate) fn panel_corner() -> [bool; 2] {
    let at = wanted(Target::PanelCorner).unwrap_or(0.0) as u32;
    [at & 1 != 0, at & 2 != 0]
}

pub(crate) fn panel_scale() -> f32 {
    wanted(Target::PanelScale).map_or(1.0, |v| v.clamp(0.75, 2.0) as f32)
}

/// How large the engine draws now, for the row of the upscaler's mode: a saved Native may be drawn smaller, and else nobody says so.
pub(crate) fn drawn_status() -> String {
    let known = state().as_ref().and_then(|s| {
        let mode = s.opts.iter().find(|o| o.def.target == Target::UpscalerScale)?;
        Some((s.output?, mode.value() == Some(1.0)))
    });
    let Some(((w, h), native)) = known else { return String::new() };
    // (Not while the settings are held: the renderer asks for them, too.)
    let now = crate::render::facts::now([w, h], None);
    says_drawn([w, h], now.drawn_for.map(|[w, h, ..]| [w, h]), native, now.series_s)
}

fn says_drawn([w, h]: [u32; 2], drawn: Option<[u32; 2]>, native: bool, series_s: bool) -> String {
    match drawn {
        None => "No effect now: the game's own upscaler runs.".into(),
        // (The limits are those of the renderer's `upscaler.rs`, `for_console`.)
        Some([dw, dh]) if native && series_s && dw * 10 < w * 9 => format!("Draws {dw}x{dh} now. Series S has Native only with DLSS up to 2560x1440."),
        Some([dw, dh]) => format!("Draws {dw}x{dh} for {w}x{h} now."),
    }
}

/// An option as a menu shows it.
pub(crate) struct Shown {
    pub(crate) def: &'static Setting,
    /// What it is if nothing is chosen, if that is known.
    pub(crate) usual: String,
    pub(crate) pick: Option<usize>,
    pub(crate) running: Option<usize>,
    /// An environment variable says it: the value, and which.
    pub(crate) fixed: Option<(String, &'static str)>,
}

/// Reflect Native's active streaming hook and the renderer's default upscaler mode.
fn layer_default(target: Target) -> Option<&'static str> {
    match target {
        Target::UpscalerScale => Some("quality"),
        Target::SharperTextures if engine::texture_distance::automatic() => Some("off"),
        _ => target.layer_default(),
    }
}

/// All options that do something here and can be chosen while the game runs.
pub(crate) fn shown() -> Vec<Shown> {
    let guard = state();
    let output = guard.as_ref().and_then(|s| s.output);
    let there = |o: &&Opt| !(o.def.ini_only() || idle(o.def) || output.is_some_and(|size| in_vain(o.def.target, size)));
    let all = guard.iter().flat_map(|s| &s.opts).filter(there).map(|o| Shown {
        def: if sound::is(o.def) { sound::shown(o.def) } else { o.def },
        // A render scale between the steps is no choice of the menu's: it stands here as a number, in the place of what is usual.
        usual: o.between.filter(|_| o.def.target == Target::UpscalerScale).map(|v| o.text(v))
            .or_else(|| layer_default(o.def.target).map(str::to_owned))
            .or_else(|| o.between.or(o.own).map(|v| o.text(v)))
            .unwrap_or_default(),
        // The camera can change just for this session while an F7 save is pending.
        pick: if o.def.target == Target::FirstPerson { o.running } else { o.pick },
        running: o.running,
        fixed: o.env.map(|v| (o.text(v), variable(o.def.env.unwrap_or_default()))),
    });
    all.collect()
}

/// It changes nothing in a picture of this size.
fn in_vain(target: Target, (width, height): (u32, u32)) -> bool {
    match target {
        // (Both are the same place then.)
        Target::HudPlacement => u64::from(width) * 9 <= u64::from(height) * 16,
        // (It has no picture of its own then: [`interface`].)
        Target::HudScale => (width, height) == (3840, 2160) && !engine::budget::apart(),
        _ => false,
    }
}

/// This program has nothing for it to change (yet).
fn idle(of: &Setting) -> bool {
    // (What has one choice is no choice.)
    of.choices.len() < 2
}

/// Save the whole reset once, then publish it live only after the write succeeds.
pub(crate) fn reset_reno4() -> Result<(), String> {
    let _writer = one_writes();
    let mut guard = state();
    let s = guard.as_mut().ok_or("Settings unavailable")?;
    let mut lines = Vec::new();
    let mut changes = Vec::new();
    for (i, o) in s.opts.iter().enumerate() {
        if o.env.is_some() {
            continue;
        }
        let value = match o.def.target {
            // Explicit diffuse white prevents inheriting an unrelated overlay white.
            Target::Reno4(2) => "203",
            Target::Reno4(_) | Target::HdrUiNits => "default",
            _ => continue,
        };
        let pick = choice(o.def, value).ok_or_else(|| format!("Invalid default for {}", o.def.key))?;
        lines.push((o.def.key, value));
        changes.push((i, pick));
    }
    if changes.is_empty() {
        return Err("All RenoDX settings are locked".into());
    }
    keep_lines(&s.path, &lines, "picture").map_err(|e| e.to_string())?;
    for (i, pick) in changes {
        let o = &mut s.opts[i];
        o.select(pick);
        tell(o);
    }
    Ok(())
}

/// The player chooses for an option: one of its choices, or none. It counts at once where that is possible; the file keeps it. An error says why it
/// does not, or that it only counts until the game ends.
pub(crate) fn choose(key: &str, pick: Option<usize>) -> Result<(), String> {
    let (path, def) = take(key, pick)?;
    for group in trials::Group::ALL {
        if group.keys().contains(&key) {
            trial_forget(group);
        }
    }
    let kept = keep_chosen(&path, def);
    if kept.is_ok() && def.target == Target::PathTracing {
        path_tracing_chosen(&path);
    }
    kept
}

/// An option gets another of its choices until the game ends. (While the player goes through them.)
pub(crate) fn try_pick(key: &str, pick: Option<usize>) -> Result<(), String> {
    take(key, pick).map(|_| ())
}

/// An option gets another value until the game ends, as the file would name it. (For scenes.)
pub(crate) fn try_out(key: &str, value: &str) -> Result<(), String> {
    take(key, named(key, value)?).map(|_| ())
}

/// The choice of an option that the file would name so (none: its default).
pub(crate) fn named(key: &str, value: &str) -> Result<Option<usize>, String> {
    let pick = SETTINGS.iter().find(|def| def.key == key).and_then(|def| choice(def, value));
    pick.ok_or_else(|| format!("no setting is {key} = {value}"))
}

/// The choice counts, as far as that is possible at once. The file, and the option it is.
fn take(key: &str, pick: Option<usize>) -> Result<(PathBuf, &'static Setting), String> {
    let mut guard = state();
    let s = guard.as_mut().ok_or("there are no settings")?;
    let o = s.opts.iter_mut().find(|o| o.def.key == key).ok_or("nobody knows it")?;
    if let Some(by) = o.def.env.filter(|_| o.env.is_some()) {
        return Err(format!("{} in the environment says it", variable(by)));
    }
    if pick.is_some_and(|i| i >= o.def.choices.len()) {
        return Err("it has no such choice".into());
    }
    let def = o.def;
    s.turned_off.take_if(|(of, _)| *of == key);
    tracing::info!("settings: {key} = {}", pick.map_or("default", |i| def.choices[i].text));
    crate::journal::changed(key, pick.map_or("default", |i| def.choices[i].text));
    let at_once = o.select(pick);
    if at_once {
        tell(o);
    }
    if matches!(def.target, Target::RayReconstruction | Target::RrPreset | Target::DlssPreset | Target::BeerRr) {
        tracing::info!("settings: DLSS is asked for {}", dlss_state(&s.opts));
    }
    if !at_once {
        return Ok((s.path.clone(), def));
    }
    if def.target.in_block() || def.target == Target::Upscaler {
        s.changed.push(def.key);
        CHANGED.store(true, Release);
    }
    Ok((s.path.clone(), def))
}

/// What is asked of DLSS and Ray Reconstruction in this run, for the log: a change of one is seldom understood without the others.
fn dlss_state(opts: &[Opt]) -> String {
    let of = |key: &str| {
        let text = opts.iter().find(|o| o.def.key == key).and_then(|o| Some(o.text(o.value()?)));
        format!("{key} = {}", text.as_deref().unwrap_or("default"))
    };
    ["ray_reconstruction", "rr_preset", "dlss_preset", "beer_rr"].map(of).join(", ")
}

fn camera_notice(on: bool) {
    if wanted(Target::Ours(Ours::CameraNotice)) != Some(0.0) {
        crate::panels::brief(if on { "First person" } else { "Third person" });
    }
}

/// LMB v0.9.0 settings/store.rs (GPL-3.0-or-later). The shortcut is saved
/// separately. A camera change from it must never rewrite the startup view.
pub(crate) fn first_person_session() {
    let on = {
        let mut guard = state();
        let Some(o) = guard.as_mut().and_then(|s| s.opts.iter_mut().find(|o| o.def.target == Target::FirstPerson)) else { return };
        if o.env.is_some() {
            return;
        }
        let on = !engine::first_person::on();
        // F7's writer reads pick asynchronously. Only running belongs to the pad.
        o.running = choice(o.def, if on { "on" } else { "off" }).flatten();
        tell(o);
        on
    };
    camera_notice(on);
}

fn f7_pick(o: &mut Opt, on: bool) -> Result<(), &'static str> {
    if o.env.is_some() {
        return Err("Set by LARP_FIRST_PERSON");
    }
    o.select(choice(o.def, if on { "on" } else { "off" }).flatten());
    Ok(())
}

/// The title's own 1P/3P prompt changed the view: the menu's row follows, for this run only, as with the pad's shortcut. Called on the game's
/// update thread, so it does not wait: while the settings are busy the change stays queued.
pub(crate) fn follow_first_person() {
    let mut guard = match STATE.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return,
    };
    let Some(on) = engine::first_person::take_prompted() else { return };
    if let Some(o) = guard.as_mut().and_then(|s| s.opts.iter_mut().find(|o| o.def.target == Target::FirstPerson && o.env.is_none())) {
        // `pick` is what the file keeps: only `running` belongs to the prompt.
        o.running = choice(o.def, if on { "on" } else { "off" }).flatten();
    }
}

/// The player looks through the eyes of the person played, or does not any more; the file keeps it.
pub fn change_first_person() {
    let (path, def, on) = {
        let mut guard = state();
        let Some(s) = guard.as_mut() else { return };
        let Some(o) = s.opts.iter_mut().find(|o| o.def.target == Target::FirstPerson) else { return };
        let on = !engine::first_person::on();
        if let Err(why) = f7_pick(o, on) {
            drop(guard);
            return crate::panels::brief(why);
        }
        tell(o);
        (s.path.clone(), o.def, on)
    };
    camera_notice(on);
    keep_later(path, def, if on { "on" } else { "off" });
}

/// Applies `key = value` immediately in memory and persists it on a background thread via [`keep_later_value`].
/// Matches F7/F3 so rapid toggles never re-apply stale values on the worker thread.
pub(crate) fn choose_later(key: &str, value: &'static str) -> Result<Option<std::thread::JoinHandle<()>>, String> {
    let (path, def) = take(key, named(key, value)?)?;
    Ok(keep_later_value(path, def, value))
}

/// The overlay's key was pressed, and this is how much of the overlay there is now: the next start begins with it. (After VK v0.9.1's
/// `cycle_overlay`, GPL-3.0-or-later.) Where the environment says how much there is, a press counts until the game ends.
pub(crate) fn keep_overlay_mode(size: u32) {
    let (path, def, text) = {
        let mut guard = state();
        let Some(s) = guard.as_mut() else { return };
        let Some(o) = s.opts.iter_mut().find(|o| o.def.target == Target::OverlayMode) else { return };
        let Some(pick) = o.def.choices.iter().position(|c| c.value == f64::from(size)) else { return };
        if o.env.is_some() || o.pick == Some(pick) {
            return;
        }
        o.select(Some(pick));
        (s.path.clone(), o.def, o.def.choices[pick].text)
    };
    keep_later(path, def, text);
}

/// The file keeps what a key changed. (Whoever presses the key is the thread the game runs on, and a disk may take its time.)
fn keep_later(path: PathBuf, def: &'static Setting, said: &'static str) {
    crate::journal::changed(def.key, said);
    let _ = keep_later_value(path, def, said);
}

fn keep_later_value(path: PathBuf, def: &'static Setting, value: &'static str) -> Option<std::thread::JoinHandle<()>> {
    let written = move || match keep_chosen(&path, def) {
        Ok(()) => tracing::info!("settings: {} = {value}", def.key),
        Err(why) => tracing::warn!("settings: {} = {value}: {why}", def.key),
    };
    std::thread::Builder::new()
        .name("pc-settings".into())
        .spawn(written)
        .inspect_err(|e| tracing::warn!("settings: what was changed is not kept: {e}"))
        .ok()
}

/// End: VIPT's light on or off until the game ends; the file keeps what the menu says. (That it is on is said when it is seen: `render::vipt::owe`.)
pub(crate) fn turn_vipt() {
    use crate::render::vipt;
    if !vipt::on() {
        return begin_vipt();
    }
    vipt::off_for_now();
    let said = try_out("vipt", "off");
    crate::panels::brief(said.as_ref().err().map_or("VIPT off", String::as_str));
}

fn begin_vipt() {
    use crate::render::vipt;
    if let Err(why) = try_out("vipt", "on") {
        return crate::panels::brief(&format!("VIPT: {why}"));
    }
    vipt::owe();
    if !vipt::ready() {
        crate::panels::brief("VIPT is starting: a few seconds, the first time a minute or more");
    }
}

/// Shift and End: that light beside the game's own, or over the whole picture. While it is off this turns it on, to be compared.
pub(crate) fn turn_vipt_split() {
    use crate::render::vipt;
    let on = vipt::on();
    let both = !on || !vipt::split();
    if let Err(why) = try_out("vipt_split", if both { "on" } else { "off" }) {
        return crate::panels::brief(&format!("VIPT: {why}"));
    }
    if !on || !vipt::runs() {
        return begin_vipt();
    }
    crate::panels::brief(if both { vipt::BOTH } else { vipt::WHOLE });
}

/// Its key: neural rendering on or off, at once; the file keeps it, as the menu's row does.
fn change_neural_rendering() {
    const KEY: &str = "neural_rendering";
    let on = wanted(Target::NeuralRendering).is_none_or(|v| v == 0.0);
    match named(KEY, if on { "on" } else { "off" }).and_then(|pick| take(KEY, pick)) {
        Ok((path, def)) => {
            crate::panels::brief(if on { "Neural Rendering on" } else { "Neural Rendering off" });
            keep_later(path, def, if on { "on" } else { "off" });
        }
        Err(why) => crate::panels::brief(&format!("Neural Rendering: {why}")),
    }
}

/// A key looked at once a frame.
struct Hotkey {
    held: AtomicBool,
}

impl Hotkey {
    const fn new() -> Hotkey {
        Hotkey { held: AtomicBool::new(false) }
    }

    /// Whether it went down since the last look, and is `ours` to act on. One that went down while it was not (a menu, another window) does
    /// nothing until it is let go.
    fn pressed(&self, down: bool, ours: impl FnOnce() -> bool) -> bool {
        !self.held.swap(down, Relaxed) && down && ours()
    }
}

/// Looks at the key for neural rendering, once a frame: F3, or what the player made it. The imported menu has F3 for its figures; an open menu, the
/// overlay, the menu's own key, Alt and a control the player put on the key have it first.
fn look_at_keys() {
    use tequila_input::mnk::{self, Own};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_F3, VK_MENU};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    static NEURAL: Hotkey = Hotkey::new();
    // SAFETY: plain questions.
    let down = |vk: u16| unsafe { GetAsyncKeyState(vk.into()) } < 0;
    let ours = || {
        // SAFETY: a plain question.
        let front = unsafe { GetForegroundWindow() } as usize;
        crate::system::window::handle() == Some(front) && !crate::panels::open() && !mnk::capturing_rebind() && !down(VK_MENU)
    };
    let theirs = |vk: u8| {
        crate::panels::is_overlay_key(vk.into()) || crate::panels::is_menu_key(vk.into()) || (u16::from(vk) == VK_F3 && crate::panels::f1::has_f3())
    };
    if NEURAL.pressed(mnk::own_key(Own::NeuralRendering, |vk| down(vk.into()) && !theirs(vk)), ours) {
        change_neural_rendering();
    }
}

// ---- The engine's own ---------------------------------------------------------------------------------------------------------------------

/// A block of the engine's settings.
#[derive(Clone, Copy)]
struct Block(*mut u8);

impl Block {
    /// # Safety
    /// It is a block of the engine's, which nobody else is at, and has a field of `kind` at `at`.
    unsafe fn get(self, at: usize, kind: Kind) -> f64 {
        // SAFETY: by contract.
        unsafe {
            let at = self.0.add(at);
            match kind {
                Kind::Bool => f64::from(at.read()),
                Kind::U32 => f64::from(at.cast::<u32>().read_unaligned()),
                Kind::I32 => f64::from(at.cast::<i32>().read_unaligned()),
                Kind::F32 => f64::from(at.cast::<f32>().read_unaligned()),
            }
        }
    }

    /// # Safety
    /// As for [`Self::get`].
    unsafe fn put(self, at: usize, kind: Kind, v: f64) {
        // SAFETY: by contract.
        unsafe {
            let at = self.0.add(at);
            match kind {
                Kind::Bool => at.write((v != 0.0).into()),
                Kind::U32 => at.cast::<u32>().write_unaligned(v as u32),
                Kind::I32 => at.cast::<i32>().write_unaligned(v as i32),
                Kind::F32 => at.cast::<f32>().write_unaligned(v as f32),
            }
        }
    }

    /// The value of an option; none: it is not one of the engine's.
    ///
    /// # Safety
    /// As for [`Self::get`]: the fields are those of the table.
    unsafe fn has(self, target: Target) -> Option<f64> {
        // SAFETY: by contract.
        unsafe {
            match target {
                Target::Field { at, kind } => Some(self.get(at, kind)),
                Target::OutputSize { width_at, height_at } => Some(size(self.get(width_at, Kind::U32) as u32, self.get(height_at, Kind::U32) as u32)),
                _ => None,
            }
        }
    }

    /// # Safety
    /// As for [`Self::has`].
    unsafe fn takes(self, target: Target, v: f64) {
        // SAFETY: by contract.
        unsafe {
            match target {
                Target::Field { at, kind } => self.put(at, kind, v),
                Target::OutputSize { width_at, height_at } => {
                    let (w, h) = size_of(v);
                    self.put(width_at, Kind::U32, w.into());
                    self.put(height_at, Kind::U32, h.into());
                }
                _ => {}
            }
        }
    }
}

/// What the engine gets for a field: what Max Ray Tracing holds it at, else what is chosen, unless that breaks the picture. None: its own.
fn counts(key: &'static str, chosen: Option<f64>, own: f64, output: Option<(u32, u32)>) -> Option<f64> {
    if key == "lens_flares_screen_res_div_exponent" {
        return held::lens_flares_held(chosen, own, output);
    }
    crate::render::raw::holds(key).or_else(|| held::held(key, chosen, Some(own)))
}

/// Native has a separate larp-game. Mirror the near and middle tiers and bounds of
/// crates/larp-game/src/settings.rs::texture_distance, leaving distant and lower material tiers alone.
fn texture_distance(key: &str) -> Option<(f64, f64)> {
    let bounds = match key {
        "tex_lod_scale_global" | "tex_lod_scale_buildings" | "tex_lod_scale_objects" | "tex_lod_scale_hd" | "tex_lod_scale_orphan_hd" => (0.25, 4.0),
        "tex_lod_scale_mat_high" => (0.0625, 1.0),
        _ => return None,
    };
    static ON: OnceLock<bool> = OnceLock::new();
    ON.get_or_init(|| std::env::var_os("LARP_DRAW_TEXTURE_DISTANCE").is_none() || larp_core::switch::on("LARP_DRAW_TEXTURE_DISTANCE")).then_some(bounds)
}

/// The parts of the output's width that the upscaler's mode takes beside its named steps (as its environment variable does).
fn render_scale(of: &Setting) -> Option<(f64, f64)> {
    (of.target == Target::UpscalerScale).then_some((0.33, 1.0))
}

/// The whole numbers of frames a second that the cap takes beside the menu's.
fn frame_rate(of: &Setting) -> Option<(f64, f64)> {
    (of.key == "frame_rate").then_some((10.0, 1000.0))
}

/// What the option for how far things are drawn makes of the engine's own value of a field; none: it does not concern this one.
fn at_distance(key: &str, own: f64, scale: f64) -> Option<f64> {
    Some(match key {
        // (All as it is: nothing of it is ours then.)
        _ if (scale - 1.0).abs() <= 1e-4 => return None,
        "lod_scale" if own > 0.0 => (own * scale).clamp(0.15, 4.0),
        "grass_lod" if own > 0.0 => (own * scale).clamp(0.1, 4.0),
        // (From which size on something is left out: it goes the other way, and only things closer than usual are.)
        "small_cull_threshold" if scale < 1.0 && own > 0.0 => (own / scale).min(4.0),
        "small_cull_threshold" if scale < 1.0 => ((1.0 - scale) * 2.5).clamp(0.0, 4.0),
        _ if own > 0.0 => {
            let (min, max) = texture_distance(key)?;
            (own * scale).clamp(min, max)
        }
        _ => return None,
    })
}

/// The engine keeps the distance of its objects' detail a second time, where these settings do not reach ([`engine::draw_distance`]).
fn tell_distance(opts: &[Opt], scale: Option<f64>) {
    engine::draw_distance::set(distance(opts, scale));
}

/// The distance of its objects' detail that the player's settings come to; none: the engine's own.
fn distance(opts: &[Opt], scale: Option<f64>) -> Option<f64> {
    let o = opts.iter().find(|o| o.def.key == "lod_scale")?;
    o.value().or_else(|| at_distance(o.def.key, o.own?, scale?))
}

/// The engine is about to make these settings current: the player's go in. What there is to say, the first time.
///
/// # Safety
/// `block` is a block of the engine's settings, and nobody else is at it.
unsafe fn applying(s: &mut State, block: Block) -> Option<String> {
    let first = s.output.is_none();
    let scale = s.opts.iter().find(|o| o.def.target == Target::DrawScale).and_then(Opt::value);
    let mut ours = Vec::new();
    let mut picture_note = None;
    // SAFETY: by contract; the places of the fields are the table's.
    unsafe {
        // The size of the picture is settled once, before options so resolution-aware floors (e.g. lens flares) see it on pass 1.
        let chosen = chosen(&s.opts).map(|(shape, _)| shape.output);
        if let Some(o) = s.opts.iter_mut().find(|o| o.def.at_launch()) {
            let was = block.has(o.def.target).unwrap_or_default();
            // (The engine's own size, before ours goes over it.)
            o.own.get_or_insert(was);
            let (w, h) = *s.output.get_or_insert_with(|| chosen.unwrap_or_else(|| shape::listed(size_of(was))));
            block.takes(o.def.target, size(w, h));
            interface(block, (w, h));
            picture_note = Some(format!("the picture is {w}x{h}"));
        }
        for o in &mut s.opts {
            // (Settled above. The bare `resolution` here would undo `aspect_ratio`, `supersampling` and `LARP_ULTRAWIDE=1`.)
            if o.def.at_launch() {
                continue;
            }
            let Some(was) = block.has(o.def.target) else { continue };
            // (The engine is just being given another black level for a moment: [`late`].)
            if o.def.key == "hdr_black_level" && late::keeps(was) {
                continue;
            }
            let own = *o.own.get_or_insert(was);
            let now = counts(o.def.key, o.value(), own, s.output).or_else(|| at_distance(o.def.key, own, scale?));
            if let Some(v) = now {
                block.takes(o.def.target, v);
                ours.push(format!("{} = {} (it had {})", o.def.key, o.text(v), o.text(was)));
            }
        }
        tell_distance(&s.opts, scale);
        if let Some(note) = picture_note {
            ours.push(note);
        }
    }
    first.then(|| ours.join(", "))
}

/// The engine can draw its interface into a picture of its own over the other one. It is to have one of 3840x2160 (of the
/// picture's shape if it is laid out for that: [`engine::wide`]) unless the picture is as large
/// itself and there is no room for both: the memory is measured for that ([`engine::budget`]).
///
/// # Safety
/// As for [`applying`].
unsafe fn interface(block: Block, output: (u32, u32)) {
    const OWN: usize = 0x638;
    const WIDTH: usize = 0x63C;
    const HEIGHT: usize = 0x640;
    // SAFETY: by contract; read in the engine's code.
    unsafe {
        // (A size the engine kept itself is not measured for yet.)
        if output == (3840, 2160)
            && let Some(&base) = BASE.get()
            && let Err(why) = engine::budget::fit(base, output.0, output.1)
        {
            tracing::warn!("{why}");
        }
        if output == (3840, 2160) && !engine::budget::has_room_apart() {
            block.put(OWN, Kind::Bool, 0.0);
        } else {
            block.put(OWN, Kind::Bool, 1.0);
            let (width, height) = engine::wide::plane().unwrap_or((3840, 2160));
            block.put(WIDTH, Kind::U32, f64::from(width));
            block.put(HEIGHT, Kind::U32, f64::from(height));
        }
    }
}

static BASE: OnceLock<usize> = OnceLock::new();
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

extern "system" fn apply(manager: usize, block: *mut u8, flag: u32) -> u64 {
    let told = state().as_mut().map(|s| {
        let given = s.opts.iter().any(|o| o.def.at_launch() && o.value().is_some());
        // SAFETY: the engine's settings, which it is about to copy.
        let said = unsafe { applying(s, Block(block)) };
        (said, s.output.filter(|_| !given))
    });
    if let Some((Some(said), output)) = told {
        tracing::info!("settings: the engine's first ones: {said}");
        // (A size it kept itself is not known before.)
        if let (Some((w, h)), Some(&base)) = (output, BASE.get()) {
            // SAFETY: the program of this build, which makes its pictures after this.
            if let Err(why) = unsafe { engine::budget::fit(base, w, h) } {
                tracing::error!("{why}");
            }
        }
    }
    // SAFETY: the engine's function, with its own arguments.
    unsafe {
        let original: extern "system" fn(usize, *mut u8, u32) -> u64 = std::mem::transmute(ORIGINAL.load(Relaxed));
        original(manager, block, flag)
    }
}

/// Something waits for the engine to hear of it.
static CHANGED: AtomicBool = AtomicBool::new(false);
static ASKED: AtomicUsize = AtomicUsize::new(0);
/// So much memory of the card's may be in pictures the engine gave up for the change before when it hears of the next: a change may have it make
/// all of them anew, and there is not room for many sets of them.
const GIVEN_UP: u64 = 512 << 20;
/// What the option for how far things are drawn changes ([`at_distance`]).
const BY_DISTANCE: [&str; 3] = ["lod_scale", "grass_lod", "small_cull_threshold"];

/// Puts what the player changed into a copy of the engine's settings. What it was, for the log.
///
/// # Safety
/// As for [`applying`].
unsafe fn changing(s: &mut State, block: Block) -> String {
    let changed = std::mem::take(&mut s.changed);
    let farther = changed.contains(&"draw_scale");
    // (An upscaler is no setting of the engine's; what fits it is.)
    let larger = changed.contains(&"upscaler");
    let scale = s.opts.iter().find(|o| o.def.target == Target::DrawScale).and_then(Opt::value);
    tell_distance(&s.opts, scale);
    let mut given = Vec::new();
    for o in &s.opts {
        let key = o.def.key;
        let by_distance = farther && (BY_DISTANCE.contains(&key) || texture_distance(key).is_some());
        let Some(own) = o.own.filter(|_| changed.contains(&key) || by_distance || (larger && held::BY_UPSCALER.contains(&key))) else { continue };
        let v = counts(key, o.value(), own, s.output).or_else(|| at_distance(key, own, scale?)).unwrap_or(own);
        // SAFETY: by contract.
        unsafe { block.takes(o.def.target, v) };
        given.push(format!("{key} = {}", o.text(v)));
    }
    given.join(", ")
}

/// The engine asks once a frame whether its settings want something done. What the player changed meanwhile goes to it then, the way its own menus
/// would change it: a copy of what is current with the new values in it, given to its function for that. It makes them current when it is time.
extern "system" fn asked(manager: usize) -> u64 {
    engine::texture_distance::frame();
    look_at_keys();
    if late::step_is() != late::Step::Done
        && let Some(m) = engine::places().ok().and_then(|places| places.settings.as_ref())
    {
        // SAFETY: as below.
        unsafe { hdr_again(manager, m) };
    }
    if held::async_turns()
        && let Some(s) = state().as_mut()
    {
        s.changed.push("async_compute_enabled");
        CHANGED.store(true, Release);
    }
    if held::tex_upgrades_turn()
        && let Some(s) = state().as_mut()
    {
        s.changed.push("max_tex_upgrades_per_frame");
        CHANGED.store(true, Release);
    }
    if CHANGED.load(Acquire)
        && crate::render::pictures_given_up() < GIVEN_UP
        && let Some(m) = engine::places().ok().and_then(|places| places.settings.as_ref())
    {
        // SAFETY: the engine's keeper of its settings, on the thread that looks after them.
        unsafe { hand_over(manager, m) };
    }
    // SAFETY: the engine's function, with its own argument.
    let original: extern "system" fn(usize) -> u64 = unsafe { std::mem::transmute(ASKED.load(Relaxed)) };
    original(manager)
}

/// The moment with another black level in HDR ([`late`]).
///
/// # Safety
/// As for [`hand_over`].
unsafe fn hdr_again(manager: usize, m: &SettingsManager) {
    use late::Step;
    static SINCE: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let step = late::step_is();
    if step == Step::Waits {
        if !late::wanted() {
            return late::step_goes(Step::Done);
        }
        let mut since = SINCE.lock().unwrap_or_else(PoisonError::into_inner);
        if !crate::render::hdr::on() || !crate::render::frames::world_drawn() {
            *since = None;
            return;
        }
        if since.get_or_insert_with(std::time::Instant::now).elapsed() < Duration::from_secs(2) {
            return;
        }
    }
    let Some(at) = SETTINGS.iter().find(|s| s.key == "hdr_black_level").and_then(|s| if let Target::Field { at, .. } = s.target { Some(at) } else { None }) else { return };
    // SAFETY: by contract; as many bytes on both sides, and the copy is ours alone.
    unsafe {
        if waits(manager, m) {
            return;
        }
        let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
        let block = Block(copy.as_mut_ptr().cast::<u8>());
        std::ptr::copy_nonoverlapping((manager + m.current_at) as *const u8, block.0, BLOCK_SIZE);
        let level = block.get(at, Kind::U32) as u32;
        let to = if step == Step::Waits {
            late::step_goes(Step::Given);
            Some(late::off(level))
        } else {
            late::step_goes(Step::Done);
            late::back(level)
        };
        let Some(to) = to else { return tracing::info!("settings: HDR: the black level is {level} meanwhile, and stays") };
        block.put(at, Kind::U32, f64::from(to));
        let took = give(manager, m, block);
        if !took {
            late::step_goes(Step::Done);
        }
        let why = if step == Step::Waits { "for a moment, so that the picture takes its HDR settings" } else { "again" };
        tracing::info!("settings: HDR: the black level goes from {level} to {to} {why}{}", if took { "" } else { " (the engine changes nothing)" });
    }
}

/// Whether the engine is still at the change before.
///
/// # Safety
/// As for [`hand_over`].
unsafe fn waits(manager: usize, m: &SettingsManager) -> bool {
    // SAFETY: by contract.
    [m.pending_flag_at, m.restart_flag_at].iter().any(|at| unsafe { ((manager + at) as *const u8).read() } != 0)
}

/// Gives the engine a block; whether it changes anything.
///
/// # Safety
/// As for [`hand_over`]; `block` is a whole one.
unsafe fn give(manager: usize, m: &SettingsManager, block: Block) -> bool {
    // SAFETY: the function in the keeper's own table; it copies the block.
    unsafe {
        let table = (manager as *const usize).read();
        let take: extern "system" fn(usize, *const u8) -> u8 = std::mem::transmute(((table + m.set_slot) as *const usize).read());
        take(manager, block.0) & 1 != 0
    }
}

/// # Safety
/// `manager` is the engine's keeper of its settings, as `m` has it, and nobody else is at it.
unsafe fn hand_over(manager: usize, m: &SettingsManager) {
    // SAFETY: by contract.
    if unsafe { waits(manager, m) } {
        // (It is still at the change before: with the next frame, then.)
        return;
    }
    let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
    let block = copy.as_mut_ptr().cast::<u8>();
    let given = {
        let mut guard = state();
        let Some(s) = guard.as_mut() else { return };
        CHANGED.store(false, Relaxed);
        // SAFETY: as many bytes on both sides; the copy is ours alone.
        unsafe {
            std::ptr::copy_nonoverlapping((manager + m.current_at) as *const u8, block, BLOCK_SIZE);
            changing(s, Block(block))
        }
    };
    if given.is_empty() {
        return;
    }
    // SAFETY: by contract; the block is a whole one of ours.
    let took = unsafe { give(manager, m, Block(block)) };
    tracing::info!("settings: the engine {}: {given}", if took { "changes" } else { "has already" });
}

/// Puts [`applying`] before the engine's own function that makes settings current, and [`asked`] before the one that says whether there are new ones.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet; [`load`] was called.
pub unsafe fn install(base: usize) -> Result<(), String> {
    let _ = BASE.set(base);
    let manager = engine::places()?.settings.as_ref().ok_or("the engine: its settings are not in the table for this build")?;
    let f = &manager.apply;
    // SAFETY: by contract; the bytes are compared.
    unsafe {
        let chosen = state().as_ref().and_then(|s| chosen(&s.opts));
        if let Some((shape::Shape { output: (w, h), smaller }, why)) = chosen {
            // (The game is worth more than the shape of its interface.)
            let wide = engine::wide::install(base, w, h).unwrap_or_else(|why| {
                tracing::error!("{why}; the interface keeps 16:9");
                false
            });
            engine::budget::fit(base, w, h)?;
            if let Some(interface) = engine::wide::plane().filter(|_| wide) {
                let edges = wanted(Target::HudPlacement) == Some(1.0);
                engine::wide_interface::install(base, (w, h), interface, edges);
            } else {
                engine::shapes::fit(base, w, h)?;
            }
            crate::render::canvas::set_smaller(smaller);
            if let Some((sw, sh)) = smaller {
                tracing::info!("settings: supersampling: the engine makes {w}x{h}, the window is for {sw}x{sh}");
            }
            if let Some(why) = why {
                tracing::warn!("settings: {why}: it is {w}x{h}");
            }
        }
        let ours = [(f, apply as *const () as usize, &ORIGINAL), (&manager.needs_update, asked as *const () as usize, &ASKED)];
        for (f, ours, original) in ours {
            larp_loader::detour(base + f.rva, f.entry, f.rip_relative, ours, original).map_err(|e| format!("settings: the engine's at +{:#x}: {e}", f.rva))?;
        }
    }
    engine::cutscene_bars::show(wanted(Target::Ours(Ours::CutsceneBars)) != Some(0.0));
    Ok(())
}

#[cfg(test)]
mod tests {
    use larp_game::settings::BLOCK_SIZE;

    use super::*;
    use std::os::windows::fs::OpenOptionsExt as _;

    fn opts(text: &str) -> Vec<Opt> {
        let mut all = options(Path::new("settings.ini"), &file::File::parse(text));
        // (Whoever runs the tests may have some of the variables.)
        all.iter_mut().for_each(|o| o.env = None);
        all
    }

    fn opt<'a>(all: &'a mut [Opt], key: &str) -> &'a mut Opt {
        all.iter_mut().find(|o| o.def.key == key).unwrap()
    }

    fn setting(key: &str) -> &'static Setting {
        SETTINGS.iter().find(|s| s.key == key).unwrap()
    }

    #[test]
    fn the_fsr_version_is_auto_unless_3_1_is_asked_for() {
        let def = setting("fsr_version");
        assert_eq!((def.target.layer_default(), when_of(def)), (Some("auto"), When::Reset));
        assert!(file::default_text().contains("fsr_version = default"));
        for (line, value) in [("", None), ("fsr_version = auto", Some(0.0)), ("fsr_version = 3.1", Some(3.1)), ("fsr_version = 9", None)] {
            assert_eq!(opt(&mut opts(&format!("[picture]\n{line}")), "fsr_version").value(), value, "{line}");
        }
        assert_eq!(["auto", " 3.1 ", "Auto", "4"].map(|text| meant(def, text)), [Some(0.0), Some(3.1), Some(0.0), None]);
    }

    #[test]
    fn tracing_profiles_default_off_and_change_at_reset() {
        use crate::render::pt::{ProfileMode, profile_vars};
        for key in ["path_tracing", "standalone_rtao"] {
            let def = setting(key);
            assert_eq!(def.target.layer_default(), Some("off"));
            assert_eq!(when_of(def), When::Reset);
            assert!(file::default_text().contains(&format!("{key} = default")));
            assert_eq!(named(key, "default"), Ok(None));
        }
        assert_eq!(profile_vars(ProfileMode::Off), None);
        for mode in [ProfileMode::Off, ProfileMode::Lite, ProfileMode::Full] {
            let mut all = opts(&format!("[picture]\npath_tracing = {}\nstandalone_rtao = on", mode.as_str()));
            let value = opt(&mut all, "path_tracing").value().unwrap();
            assert_eq!(ProfileMode::from_u8(value as u8), mode);
            assert_eq!(opt(&mut all, "standalone_rtao").value(), Some(1.0));
            if let Some(vars) = profile_vars(mode) {
                let full = mode == ProfileMode::Full;
                assert!(vars.contains(&("LARP_PT_LITE", "1")));
                assert!(vars.contains(&("LARP_PT_ENABLE_SUN", if full { "1" } else { "0" })));
                assert!(vars.contains(&("LARP_PT_GI_BOUNCE_STRENGTH", if full { "0.75" } else { "0" })));
            }
        }
        assert!(named("path_tracing", "ultra").is_err());
    }

    #[test]
    fn path_tracing_brings_ray_reconstruction_unless_the_player_said_no() {
        let rr = |text: &str| {
            let mut all = opts(text);
            path_tracing_brings_its_denoiser(&mut all);
            opt(&mut all, "ray_reconstruction").value()
        };
        let lacks = |text: &str| path_tracing_lacks(&opts(text));
        for mode in ["lite", "full"] {
            assert_eq!(rr(&format!("path_tracing = {mode}")), Some(1.0));
            assert_eq!(rr(&format!("path_tracing = {mode}\nupscaler = dlss\nray_reconstruction = default")), Some(1.0));
            assert_eq!(rr(&format!("path_tracing = {mode}\nray_reconstruction = force on")), Some(2.0));
            // An own choice stays, and the menu knows what to change.
            assert_eq!(rr(&format!("path_tracing = {mode}\nray_reconstruction = off")), Some(0.0));
            assert_eq!(rr(&format!("path_tracing = {mode}\nupscaler = fsr")), None);
            assert_eq!(lacks(&format!("path_tracing = {mode}\nupscaler = fsr")), [("upscaler", "dlss"), ("ray_reconstruction", "on")]);
            assert_eq!(lacks(&format!("path_tracing = {mode}\nray_reconstruction = on")), []);
        }
        for off in ["", "path_tracing = off", "path_tracing = default"] {
            assert_eq!((rr(off), lacks(off).len()), (None, 0));
        }
        for (key, value) in lacks("path_tracing = full\nupscaler = off") {
            assert!(named(key, value).unwrap().is_some());
        }
    }

    #[test]
    fn native_picture_controls_round_trip_through_settings_ini() {
        let text = file::default_text();
        for (key, default) in [
            ("color_temperature", "0%"), ("darkening_strength", "custom"), ("nr_passes", "1"),
            ("nr_color_tone", "100%"), ("sharper_textures", "off"),
        ] {
            let def = setting(key);
            assert!(text.contains(&format!("{key} = default")));
            assert_eq!(def.target.layer_default(), Some(default));
            assert_eq!(when_of(def), When::Now);
            assert_eq!(named(key, "default"), Ok(None));
            for (i, c) in def.choices.iter().enumerate() {
                assert_eq!(named(key, c.text), Ok(Some(i)), "{key} = {}", c.text);
            }
        }
        let mut all = opts("color_temperature = 46%\ndarkening_strength = 0.13\nnr_passes = 10\nnr_passes = 11\nnr_color_tone = 55%\nsharper_textures = on");
        for (key, expected) in [("color_temperature", 0.46), ("darkening_strength", 0.13), ("nr_passes", 10.0), ("nr_color_tone", 0.55), ("sharper_textures", 1.0)] {
            assert_eq!(opt(&mut all, key).value(), Some(expected), "{key}");
        }
        for (key, invalid) in [("color_temperature", "-101%"), ("darkening_strength", "nan"), ("nr_passes", "0"), ("nr_color_tone", "120%")] {
            assert!(named(key, invalid).is_err());
        }
    }

    #[test]
    fn vipt_picture_settings_round_trip_and_accept_legacy_overrides() {
        for (key, default) in [
            ("vipt_vanilla_sun", "on"),
            ("vipt_bounces", "auto"),
            ("vipt_half_paths", "auto"),
            ("vipt_cells", "auto"),
            ("vipt_fused_guides", "on"),
            ("rt_high_detail", "24m"),
            ("vipt_local_shadows", "on"),
            ("vipt_local_shadow_cap", "10"),
        ] {
            let def = setting(key);
            assert_eq!(def.target.layer_default(), Some(default));
            assert_eq!(when_of(def), When::Now);
            for c in def.choices {
                let mut all = opts(&format!("[picture]\n{key} = {}\n", c.text));
                assert_eq!(opt(&mut all, key).value(), Some(c.value), "{key} = {}", c.text);
                assert_eq!(meant(def, c.text), Some(c.value), "{key} = {}", c.text);
            }
        }
        for (key, raw, expected) in [
            ("vipt_bounces", "0", 255.0), ("vipt_cells", "0", 255.0), ("vipt_cells", "32", 32.0),
            ("vipt_half_paths", "0", 1.0), ("vipt_half_paths", "1", 2.0),
            ("rt_high_detail", "on", 24.0), ("rt_high_detail", "48", 48.0),
            ("vipt_local_shadow_cap", "stock", 0.0), ("vipt_local_shadows", "false", 0.0),
        ] {
            assert_eq!(meant(setting(key), raw), Some(expected), "{key}={raw}");
        }
    }

    #[test]
    fn depth_of_field_reads_its_three_values() {
        let read = |text: &str| opt(&mut opts(&format!("[picture]\ndepth_of_field = {text}\n")), "depth_of_field").value();
        for (text, want) in [("off", Some(0.0)), ("on", Some(1.0)), ("cutscenes", Some(2.0)), ("Cutscenes", Some(2.0)), ("default", None), ("sometimes", None)] {
            assert_eq!(read(text), want, "{text}");
        }
        let def = setting("depth_of_field");
        assert_eq!(def.choices.iter().map(|c| c.text).collect::<Vec<_>>(), ["off", "cutscenes", "on"]);
        for (text, want) in [("0", 0.0), ("1", 1.0), ("off", 0.0), ("on", 1.0), ("cutscenes", 2.0)] {
            assert_eq!(meant(def, text), Some(want), "{text}");
        }
    }

    #[test]
    fn a_render_scale_between_the_steps_counts_from_the_file() {
        let read = |text: &str| {
            let mut all = opts(&format!("[picture]\nupscaler_mode = {text}\n"));
            let o = opt(&mut all, "upscaler_mode");
            (o.pick.map(|i| o.def.choices[i].text), o.value())
        };
        assert_eq!(read("0.75"), (None, Some(0.75)));
        assert_eq!(read("0.33"), (None, Some(0.33)));
        assert_eq!(read("0.99"), (None, Some(0.99)));
        assert_eq!(read("0.5"), (Some("performance"), Some(0.5)));
        assert_eq!(read("1.0"), (Some("native"), Some(1.0)));
        for bad in ["0.32", "1.01", "75", "75%", "NaN"] {
            assert_eq!(read(bad), (None, None), "{bad}");
        }
        // A step picked in the menu takes its place.
        let mut all = opts("[picture]\nupscaler_mode = 0.75\n");
        let o = opt(&mut all, "upscaler_mode");
        assert!(o.select(choice(o.def, "balanced").unwrap()));
        assert_eq!(o.value(), Some(0.58));
    }

    #[test]
    fn a_frame_rate_between_the_steps_counts_from_the_file() {
        let read = |text: &str| {
            let mut all = opts(&format!("[picture]\nframe_rate = {text}\n"));
            let o = opt(&mut all, "frame_rate");
            (o.pick.map(|i| o.def.choices[i].text), o.value())
        };
        for (text, rate) in [("10", 10.0), ("45", 45.0), ("117", 117.0), ("1000", 1000.0)] {
            assert_eq!(read(text), (None, Some(rate)), "{text}");
        }
        assert_eq!(read("60"), (Some("60"), Some(60.0)));
        for bad in ["0", "9", "1001", "-45", "45.5", "fast", "NaN", "inf"] {
            assert_eq!(read(bad), (None, None), "{bad}");
        }
        // A step picked in the menu takes its place, and the default too.
        for (pick, value) in [("60", Some(60.0)), ("default", None)] {
            let mut all = opts("[picture]\nframe_rate = 117\n");
            let o = opt(&mut all, "frame_rate");
            assert!(o.select(choice(o.def, pick).unwrap()));
            assert_eq!(o.value(), value);
        }
    }

    #[test]
    fn every_upscaler_mode_is_kept_for_the_next_start() {
        let _alone = alone();
        let folder = std::env::temp_dir().join(format!("tequila-modes-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.ini");
        // (As the launcher leaves it.)
        std::fs::write(&path, "[picture]\r\nupscaler = dlss\r\nupscaler_mode = quality ; mine\r\nunchanged = 7\r\n").unwrap();
        load(path.clone());
        let def = setting("upscaler_mode");
        for pick in (0..def.choices.len()).map(Some).chain([None, Some(0)]) {
            choose("upscaler_mode", pick).unwrap();
            let text = std::fs::read_to_string(&path).unwrap();
            let word = pick.map_or("default", |i| def.choices[i].text);
            assert_eq!(text.lines().filter(|l| l.starts_with("upscaler_mode")).collect::<Vec<_>>(), [format!("upscaler_mode = {word}")]);
            assert!(text.contains("upscaler = dlss\r\n") && text.contains("unchanged = 7\r\n"));
            // The next start.
            *state() = None;
            load(path.clone());
            assert_eq!(wanted(Target::UpscalerScale), pick.map(|i| def.choices[i].value), "{word}");
            let shown = shown().into_iter().find(|o| o.def.key == "upscaler_mode").unwrap();
            assert_eq!((shown.pick, shown.running, shown.usual.as_str()), (pick, pick, "quality"));
        }
        *state() = None;
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_menu_says_when_native_is_drawn_smaller() {
        assert_eq!(says_drawn([1920, 1080], Some([1920, 1080]), true, true), "Draws 1920x1080 for 1920x1080 now.");
        assert_eq!(says_drawn([3840, 2160], Some([3840, 2160]), true, false), "Draws 3840x2160 for 3840x2160 now.");
        assert_eq!(says_drawn([3840, 2160], Some([2560, 1440]), false, true), "Draws 2560x1440 for 3840x2160 now.");
        let held = says_drawn([3840, 2160], Some([2560, 1440]), true, true);
        assert!(held.contains("2560x1440 now") && held.contains("Series S") && held.len() <= 74, "{held}");
        assert!(says_drawn([1920, 1080], None, true, false).contains("own upscaler"));
    }

    #[test]
    fn mip_offsets_are_not_limited_to_menu_steps() {
        let bias = |text| meant(setting("mip_bias"), text);
        assert_eq!(["-99", " -0.125 ", "1.75", "99"].map(bias), [-16.0, -0.125, 1.75, 16.0].map(Some));
        assert_eq!(["off", "NaN", "inf", "junk"].map(bias), [Some(0.0); 4]);
        assert_eq!(bias("0"), Some(larp_game::settings::MIP_ZERO));
        assert_eq!(bias(" STABLE "), Some(larp_game::settings::MIP_STABLE));
        assert_eq!(bias(" "), None);
    }

    #[test]
    fn title_scale_and_interval_change_only_their_title_fields() {
        let mut all = opts("");
        let (scale, interval) = (crate::scale::wished(), crate::render::refresh::interval());
        let mut bytes = vec![0u8; BLOCK_SIZE];
        let block = Block(bytes.as_mut_ptr());
        for key in ["scaling_mode", "sync_interval"] {
            let o = opt(&mut all, key);
            o.own = Some(0.0);
            for i in 0..o.def.choices.len() {
                assert!(o.select(Some(i)));
                tell(o);
                assert_eq!(crate::scale::wished(), scale);
                assert_eq!(crate::render::refresh::interval(), interval);
            }
        }
        let mut s = State { path: PathBuf::new(), unread: None, turned_off: None, opts: all, output: None, changed: vec!["sync_interval", "scaling_mode"] };
        // SAFETY: the test owns the block.
        unsafe {
            changing(&mut s, block);
            assert_eq!(block.has(setting("scaling_mode").target), Some(10.0));
            assert_eq!(block.has(setting("sync_interval").target), Some(4.0));
        }
    }

    #[test]
    fn reno4_reset_skips_locked_and_aborts_on_write_failure() {
        let _one = alone();
        let path = std::env::temp_dir().join(format!("tequila-locked-reset-{}.ini", std::process::id()));
        let text = "[picture]\nhdr_ui_nits = 500\nhdr_game_nits = 300\n";
        std::fs::write(&path, text).unwrap();
        let mut all = opts(text);
        opt(&mut all, "hdr_ui_nits").env = Some(178.);
        *state() = Some(State { path: path.clone(), unread: None, turned_off: None, opts: all, output: None, changed: Vec::new() });
        let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        assert!(reset_reno4().is_err());
        assert_eq!(opt(&mut state().as_mut().unwrap().opts, "hdr_game_nits").value(), Some(300.));
        drop(lock);
        reset_reno4().unwrap();
        assert_eq!(opt(&mut state().as_mut().unwrap().opts, "hdr_ui_nits").value(), Some(178.));
        assert!(std::fs::read_to_string(&path).unwrap().contains("hdr_ui_nits = 500"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn reno4_controls_round_trip_for_all_native_fields() {
        let mut file = file::File::parse("[picture]\nhdr = renodx\nhdr_ui_nits = 178\n");
        let mut seen = 0;
        for def in SETTINGS.iter().filter(|d| matches!(d.target, Target::Reno4(_))) {
            seen += 1;
            let count = def.choices.len();
            for i in [0, count / 2, count - 1] {
                let c = &def.choices[i];
                assert_eq!(choice(def, c.text), Some(Some(i)), "{}", def.key);
                file.set(def.key, c.text, "picture");
                let mut all = opts(&file.text());
                assert_eq!(opt(&mut all, def.key).value(), Some(c.value), "{}", def.key);
                assert_eq!(opt(&mut all, "hdr_ui_nits").value(), Some(178.0));
            }
        }
        assert_eq!(seen, 20);
    }

    #[test]
    fn reno4_ui_settings_round_trip_and_apply_live() {
        let mut all = opts("[picture]\nhdr = renodx\nhdr_paper_white = 150\nhdr_ui_nits = 178\n");
        let def = setting("hdr_ui_nits");
        assert_eq!(def.target.layer_default(), Some("203"));
        let ui = opt(&mut all, "hdr_ui_nits");
        assert_eq!(ui.value(), Some(178.0));
        assert!(ui.select(choice(def, "500").unwrap()));
        assert_eq!(ui.value(), Some(500.0));
        assert_eq!(opt(&mut all, "hdr_paper_white").value(), Some(150.0));
        for value in ["48", "178", "203", "500"] {
            let mut file = file::File::parse("[picture]\nhdr = renodx\n");
            file.set("hdr_ui_nits", value, "picture");
            assert_eq!(opt(&mut opts(&file.text()), "hdr_ui_nits").value(), value.parse::<f64>().ok());
        }
    }

    #[test]
    fn hdr_is_saved_for_the_next_display_probe() {
        let mut all = opts("hdr = on\n");
        let hdr = opt(&mut all, "hdr");
        assert!(!hdr.select(choice(hdr.def, "off").unwrap()));
        assert_eq!(hdr.value(), Some(1.0));
        for (text, value) in [("off", 0.0), ("hdr10", 1.0), ("1", 1.0), ("true", 1.0), ("renodx", 2.0), ("2", 2.0)] {
            assert_eq!(opt(&mut opts(&format!("hdr = {text}\n")), "hdr").value(), Some(value), "{text}");
        }
    }

    #[test]
    fn pending_choices_survive_an_unrelated_apply_and_rollback_without_going_live() {
        let mut all = opts("global_illumination_quality = medium\nreflection_quality = medium\n");
        for o in &mut all {
            if matches!(when_of(o.def), When::Start(_)) {
                let was = o.value();
                for pick in [Some(0), Some(1), Some(0), None] {
                    assert!(!o.select(pick), "{}", o.def.key);
                    assert_eq!((o.pick, o.value()), (pick, was), "{}", o.def.key);
                }
            }
        }
        for key in ["global_illumination_quality", "reflection_quality", "rt_local_shadows", "tree_tessellation_enabled"] {
            assert!(!opt(&mut all, key).select(Some(0)));
        }
        for key in ["depth_of_field", "vignette", "dark_edges", "heat_haze", "frame_rate"] {
            assert!(opt(&mut all, key).select(Some(0)));
        }
        let mut s = State { path: PathBuf::new(), unread: None, turned_off: None, opts: all, output: Some((1920, 1080)), changed: vec!["frame_rate"] };
        let mut bytes = vec![0u8; BLOCK_SIZE];
        let block = Block(bytes.as_mut_ptr());
        // SAFETY: the test owns the whole settings block.
        unsafe {
            applying(&mut s, block);
            changing(&mut s, block);
            applying(&mut s, block);
            assert_eq!(block.has(setting("global_illumination_quality").target), Some(1.0));
            assert_eq!(block.has(setting("frame_rate").target), Some(setting("frame_rate").choices[0].value));
        }
    }

    #[test]
    fn local_shadows_keep_their_level_during_play_in_both_directions() {
        // (The engine makes the scene they are traced in once: another level under it can crash the game. VK v0.9.2, GPL-3.0-or-later.)
        let _alone = alone();
        let key = "rt_local_shadows";
        for (from, to) in [("low", "high"), ("high", "low")] {
            let state_now = State {
                path: PathBuf::new(), unread: None, turned_off: None, opts: opts(&format!("{key} = {from}\n")), output: Some((1920, 1080)), changed: Vec::new(),
            };
            let before = state().replace(state_now);
            let went = try_out(key, to);
            let mut current = std::mem::replace(&mut *state(), before).unwrap();
            assert_eq!(went, Ok(()));
            assert!(current.changed.is_empty(), "the engine hears nothing of {from} to {to}");
            let o = opt(&mut current.opts, key);
            assert!(matches!(when_of(o.def), When::Start(_)));
            assert_eq!((o.pick, o.running), (named(key, to).unwrap(), named(key, from).unwrap()));
        }
    }

    #[test]
    fn a_saved_restart_choice_survives_a_failed_save_and_only_runs_after_reload() {
        let _alone = alone();
        let folder = std::env::temp_dir().join(format!("tequila-restart-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("settings.ini");
        let key = "global_illumination_quality";
        let initial = "global_illumination_quality = medium\n";
        std::fs::write(&path, initial).unwrap();
        let before = state().replace(State {
            path: path.clone(), unread: None, turned_off: None, opts: opts(initial), output: Some((1920, 1080)), changed: Vec::new(),
        });
        let high = named(key, "high").unwrap();
        choose(key, high).unwrap();
        // A later edit fails. F10 puts back the previously saved choice.
        state().as_mut().unwrap().path = folder.clone();
        assert!(choose(key, None).is_err());
        try_pick(key, high).unwrap();
        let mut current = std::mem::replace(&mut *state(), before).unwrap();
        assert!(current.changed.is_empty());
        let running = opt(&mut current.opts, key);
        assert_eq!((running.pick, running.value()), (high, Some(1.0)));
        let mut reloaded = opts(&std::fs::read_to_string(&path).unwrap());
        assert_eq!(opt(&mut reloaded, key).value(), Some(2.0));
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn full_reflections_are_off_until_the_file_or_the_variable_says_on() {
        let mut none = opts("");
        assert_eq!(opt(&mut none, "full_reflections").value(), None);
        for (text, value) in [("on", 1.0), ("off", 0.0)] {
            let mut all = opts(&format!("full_reflections = {text}\n"));
            assert_eq!(opt(&mut all, "full_reflections").value(), Some(value));
        }
        // (The words Classic takes in `LARP_FULL_REFLECTIONS`.)
        let of = |s| meant(setting("full_reflections"), s);
        for (words, value) in [(["1", " ON ", "true", "yes"], Some(1.0)), (["0", "Off", "FALSE", "no"], Some(0.0)), (["", "2", "full", "?"], None)] {
            for word in words {
                assert_eq!(of(word), value, "{word:?}");
            }
        }
    }

    #[test]
    fn aim_and_speed_follow_the_edges_unless_explicitly_set() {
        let aim = |s| meant(setting("aim_vignette"), s);
        assert!(aim_vignette_kept(None, None, None));
        assert!(!aim_vignette_kept(aim(" "), Some(0.0), None));
        assert!(!aim_vignette_kept(None, None, Some(0.0)));
        for off in ["0", " Off ", "FALSE", "no"] {
            assert!(!aim_vignette_kept(aim(off), Some(1.0), Some(1.0)));
        }
        for on in ["1", " ON ", "true", "yes"] {
            assert!(aim_vignette_kept(aim(on), Some(0.0), Some(0.0)));
        }
    }

    #[test]
    fn pad_camera_legacy_numbers_are_distinct_from_menu_indices() {
        let def = setting("pad_first_person");
        assert_eq!(def.env, Some("LARP_PAD_FIRST_PERSON"));
        assert_eq!(when_of(def), When::Now);
        for (text, index) in [
            ("off", 0),
            ("x_dpad_down", 1),
            ("3", 1),
            ("1", 2),
            ("2", 3),
            ("steam_grip", 3),
            ("triangle_dpad_down", 4),
            ("y_dpad_down", 4),
            ("4", 4),
        ] {
            assert_eq!(choice(def, text), Some(Some(index)));
            assert_eq!(meant(def, text), Some(index as f64));
        }
        assert_eq!(choice(def, "default"), Some(None));
        assert_eq!(meant(def, "bogus"), None);
    }

    #[test]
    fn the_last_good_value_counts_and_the_environment_before_it() {
        let mut all = opts("[picture]\nframe_rate = 30\nframe_rate = 40\nframe_rate = fast\nvignette = OFF\nvignette = typo\nheat_haze = off\nheat_haze = default\nwho = 1\nstray\n");
        assert_eq!(opt(&mut all, "frame_rate").value(), Some(40.0));
        assert_eq!((opt(&mut all, "vignette").value(), opt(&mut all, "heat_haze").value()), (Some(0.0), None));
        let rate = opt(&mut all, "frame_rate");
        rate.env = Some(144.0);
        assert_eq!((rate.value(), rate.text(144.0), rate.text(40.0)), (Some(144.0), "144".into(), "40".into()));
    }

    #[test]
    fn a_variable_may_say_it_in_its_own_words() {
        let all = [
            ("frame_rate", "144", Some(144.0)),
            ("frame_rate", "0", None),
            ("frame_rate", "fast", None),
            ("traffic_density", "75%", Some(0.75)),
            ("traffic_density", "0.5", Some(0.5)),
            ("traffic_density", "9", None),
            ("display_mode", " Windowed ", Some(0.0)),
            ("display_mode", "fullscreen", Some(1.0)),
            ("resolution", "2560x1440", Some(size(2560, 1440))),
            ("resolution", "2560x1441", None),
            ("resolution", "1920x1200", Some(size(1920, 1200))),
            ("hdr", "off", Some(0.0)),
            ("hdr", "true", Some(1.0)),
            ("hdr", "hdr10", Some(1.0)),
            ("hdr", "RenoDX", Some(2.0)),
            ("hdr", "2", Some(2.0)),
            ("hdr", "3", None),
            ("upscaler", "off", Some(0.0)),
            ("first_person", "1", Some(1.0)),
            ("exposure", "-0.3", Some(-0.3)),
            ("exposure", "+0.5", Some(0.5)),
            ("exposure", "off", Some(0.0)),
            ("exposure", "3", None),
            ("color_temperature", "-100%", Some(-1.0)),
            ("color_temperature", "+37%", Some(0.37)),
            ("color_temperature", "1.1", None),
            ("darkening_strength", "custom", Some(-1.0)),
            ("darkening_strength", "0.35", Some(0.35)),
            ("darkening_strength", "62%", Some(0.62)),
            ("darkening_strength", "101%", None),
            ("hud_scale", "75%", Some(0.75)),
            ("hud_scale", "2", None),
            ("hud_placement", "Screen Edges", Some(1.0)),
            ("frame_generation", "1", Some(1.0)),
            ("frame_generation", "4", Some(3.0)),
            ("frame_generation", "4x", Some(3.0)),
            ("frame_generation", "5", Some(4.0)),
            ("frame_generation", "6x", Some(5.0)),
            ("frame_generation", "7", None),
            ("frame_generation", "true", None),
            ("frame_generation", "02", None),
            ("frame_generator", "3", Some(3.0)),
            ("frame_generator", "XeSS", Some(3.0)),
            ("frame_generator", "4", Some(4.0)),
            ("upscaler", "ANR", Some(4.0)),
            ("upscaler", "5", None),
            ("frame_generator", "off", None),
            ("upscaler", "yes", None),
            ("reflex", "BOOST", Some(2.0)),
            ("reflex", "2", None),
            ("reflex", "yes", None),
            ("frame_warp_reach", " -2 ", Some(0.5)),
            ("frame_warp_reach", "17", Some(15.0)),
            ("frame_warp_reach", "1.9", Some(f64::from(1.9f32))),
            ("frame_warp_reach", "2°", None),
            ("frame_warp_reach", "1e50", None),
            ("frame_warp_reach", "NaN", None),
            ("draw_scale", "50%", Some(0.5)),
            ("panel_scale", "120", Some(1.2)),
            ("panel_scale", "1.2", Some(1.2)),
            ("panel_scale", "60%", None),
            ("panel_opacity", "20%", Some(0.2)),
            ("panel_corner", " Top-Right ", Some(1.0)),
            ("panel_corner", "right", Some(1.0)),
            ("panel_corner", "left", Some(0.0)),
            ("panel_corner", "bottom-left", Some(2.0)),
            ("panel_corner", "bottom-right", Some(3.0)),
            ("panel_corner", "middle", None),
            ("hdr_ui_nits", "1", Some(48.0)),
            ("hdr_ui_nits", "178", Some(178.0)),
            ("hdr_ui_nits", "999", Some(500.0)),
            ("hdr_ui_nits", "NaN", None),
            ("overlay_mode", "off", Some(0.0)),
            ("overlay_mode", "MINI", Some(1.0)),
            ("overlay_mode", "small", Some(2.0)),
            ("overlay_mode", "full", Some(3.0)),
            ("overlay_mode", "on", Some(3.0)),
            ("overlay_key", "F8", Some(119.0)),
            ("overlay_key", "none", Some(0.0)),
            ("overlay_key", "off", Some(0.0)),
            ("overlay_key", "F10", None),
            ("menu_key", "F1", Some(112.0)),
            ("menu_key", "home", Some(36.0)),
            ("menu_key", "off", None),
            ("menu_key", "W", None),
            ("first_person_key", "off", Some(0.0)),
            ("hdr_paper_white", "203", Some(203.0)),
            ("hdr_paper_white", "9000", Some(500.0)),
            ("upscaler_mode", "0.5", Some(0.5)),
            ("upscaler_mode", "0.2", None),
            ("ray_reconstruction", "yes", Some(1.0)),
            ("ray_reconstruction", "1", Some(1.0)),
            ("ray_reconstruction", "Force on", Some(2.0)),
            ("ray_reconstruction", "force", Some(2.0)),
            ("neural_rendering", "off", Some(0.0)),
            ("neural_rendering", "on", Some(1.0)),
            ("neural_rendering", "yes", Some(1.0)),
            ("neural_rendering", "Force on", Some(2.0)),
            ("neural_rendering", "force", Some(2.0)),
            ("neural_rendering", "2", Some(2.0)),
            ("adapter", "#2", Some(2.0)),
            ("adapter", "0", None),
            ("pace", "auto", Some(-1.0)),
            ("pace", "8", Some(8.0)),
            ("pause_idle", "90", Some(90.0)),
            ("dsp_gain", "150%", Some(1.5)),
            ("audio_volume", "45%", Some(45.0)),
            ("audio_volume", "33", Some(33.0)),
            ("audio_volume", "101", None),
            ("audio_mute_background", "1", Some(1.0)),
            ("audio_speakers", "5.1", Some(6.0)),
            ("audio_speakers", "Stereo", Some(2.0)),
            ("audio_latency", "safe", Some(2.0)),
            ("audio_cores", "auto", Some(0.0)),
            ("audio_cores", "all", Some(2.0)),
            ("audio_realtime", "0", Some(0.0)),
            ("audio_device", "Speakers", None),
            ("skip_intro", "all", Some(2.0)),
        ];
        for (key, text, want) in all {
            assert_eq!(meant(setting(key), text), want, "{key}={text}");
        }
    }

    #[test]
    fn a_blank_adapter_is_the_default() {
        for text in ["adapter =\n", "adapter =   \n", "adapter = #2\n", "adapter = default\n", "adapter\t=\t\n"] {
            let all = opts(text);
            let adapter = all.iter().find(|o| o.def.key == "adapter").unwrap();
            assert_eq!((adapter.pick, adapter.running), (None, None), "{text}");
        }
    }

    #[test]
    fn the_log_names_what_cannot_be_done_yet() {
        let text = "reflex = on\nhdr = off\ndepth_of_field = off\nvignette = on\naim_vignette = off\nframe_generation = 2x\nframe_generator = dlss\nray_reconstruction = off\nframe_rate = 60\npanel_scale = 100%\n";
        let missing: Vec<_> = opts(text).iter().filter(|o| o.value().is_some() && idle(o.def)).map(|o| o.def.key).collect();
        let mut want: Vec<&str> = vec![];
        want.sort_by_key(|k| SETTINGS.iter().position(|s| s.key == *k));
        assert_eq!(missing, want);
    }

    #[test]
    fn the_output_is_kept_by_windows_name_for_it_and_that_of_people() {
        let _alone = alone();
        let folder = std::env::temp_dir().join(format!("tequila-output-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.ini");
        const ID: &str = "{0.0.0.00000000}.{5e7f0000-0000-4000-8000-000000000001}";
        std::fs::write(&path, format!("[picture]\naudio_device = {ID}\naudio_device_name = Desk (USB)\naudio_volume = 45%\n")).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let mut all = opts(&text);
        assert_eq!(opt(&mut all, "audio_volume").value(), Some(45.0));
        let at = opt(&mut all, "audio_device").pick.unwrap();
        assert_eq!(sound::output(at), Some(tequila_sound::Output { id: ID.into(), name: "Desk (USB)".into() }));
        assert_eq!(sound::label(at), Some(("Desk (USB)".into(), false)), "it is not one of this PC's");
        // The menus have it by its name, at its place.
        let shown = sound::shown(setting("audio_device"));
        assert!(shown.choices[at].text.starts_with("Desk (USB)") && shown.choices[at].value == at as f64 + 1.0);
        // Another choice replaces both lines, and nothing else.
        *state() = Some(State { path: path.clone(), unread: None, turned_off: None, opts: all, output: None, changed: Vec::new() });
        let def = setting("audio_device");
        keep_chosen(&path, def).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        opt(&mut state().as_mut().unwrap().opts, "audio_device").pick = None;
        keep_chosen(&path, def).unwrap();
        let kept = std::fs::read_to_string(&path).unwrap();
        assert!(kept.contains("audio_device = default\n") && kept.contains("audio_device_name = \n") && kept.contains("audio_volume = 45%\n"), "{kept}");
        *state() = None;
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// One file for both ways to run the game: what this program does not know stays as it is, and so does the size of the picture.
    #[test]
    fn a_file_of_tequilas_is_read_and_kept() {
        let theirs = "[picture]\nresolution = 2560x1440\ndraw_scale = 70%\nupscaler = xess\nupscaler_mode = auto\nframe_generation = 4x\nframe_warp = on\nframe_warp_reach = 2.5\nbeer_rr = off\n\
            hdr_paper_white = 203\npanel_opacity = 65%\nperf_alerts = always\nrain_fix = off\nsomething_new = 7\n[untested]\ntex_lod_scale_global = 2\n[layer]\npipeline_cache_dir = D:\\a\n";
        let mut all = opts(theirs);
        let mut value = |key: &str| opt(&mut all, key).value();
        assert_eq!((value("resolution"), value("draw_scale"), value("tex_lod_scale_global")), (None, Some(0.7), Some(2.0)));
        assert_eq!((value("frame_warp"), value("frame_warp_reach"), value("frame_generation")), (Some(1.0), Some(2.5), Some(3.0)));
        assert_eq!((value("upscaler"), value("upscaler_mode"), value("hdr_paper_white")), (Some(3.0), None, Some(203.0)));
        assert_eq!((value("panel_opacity"), value("perf_alerts"), value("rain_fix")), (Some(0.65), Some(2.0), Some(0.0)));
        let mut file = file::File::parse(theirs);
        assert_eq!(file.strays().count(), 0);
        file.set("draw_scale", "50%", "picture");
        assert_eq!(file.text(), theirs.replace("70%", "50%"));
    }

    /// The launcher's presets, from its own source: every line of them is known here, does something, and gives the engine the value it gives in the
    /// other way to run the game (whose table `larp-game` holds against ours).
    #[test]
    fn the_launchers_presets_count_in_full() {
        let source = include_str!("../../../../../launcher/src-tauri/src/settings.rs");
        let list = |name: &str| -> Vec<(&str, &str)> {
            let from = source.split_once(&format!("const {name}: &[(&str, &str)] = &[")).expect(name).1.split_once("];").unwrap().0;
            let all: Vec<_> = from.lines().filter_map(|l| l.trim().strip_prefix("(\"")?.strip_suffix("\"),")?.split_once("\", \"")).collect();
            assert_eq!(all.len(), from.lines().filter(|l| l.trim().starts_with('(')).count(), "{name}: every line is read");
            all
        };
        let pro = list("PS5_PRO_PRESET");
        assert!(pro.len() > 50 && pro.contains(&("beer_rr", "on")) && pro.contains(&("ray_reconstruction", "on")));
        let with = |changes: &[(&'static str, &'static str)]| {
            let mut all = pro.clone();
            for &(key, value) in changes {
                all.iter_mut().find(|(k, _)| *k == key).expect(key).1 = value;
            }
            all
        };
        // (What `ps5_pro_values_for` makes of it for other cards, and `console_values` for the consoles.)
        let off = [("ray_reconstruction", "off"), ("beer_rr", "off")];
        let of_card = |brand| with(&[off[0], off[1], ("upscaler", brand), ("frame_generator", brand), ("reflex", "off"), ("texture_streaming_quality", "medium")]);
        let mut presets = vec![("PS5 Pro", pro.clone()), ("PS5 Pro, 8 GB", with(&[off[0], off[1], ("texture_streaming_quality", "medium")])), ("PS5 Pro, AMD", of_card("fsr")), ("PS5 Pro, Intel", of_card("xess"))];
        let mut rt = list("PS5_PRO_RT");
        rt.extend(pro.iter().filter(|(key, _)| !list("PS5_PRO_RT").iter().any(|(own, _)| own == key)));
        presets.push(("PS5 Pro RT", rt));
        for (name, mut own) in [("Series X", list("SERIES_X_TEXTURES")), ("Series S", vec![("ray_reconstruction", "off")])] {
            own.push(("upscaler_mode", if name == "Series X" { "quality" } else { "balanced" }));
            let rest: Vec<_> = pro.iter().filter(|(k, _)| *k != "upscaler" && !own.iter().any(|(o, _)| o == k)).map(|&(k, _)| (k, "default")).collect();
            own.extend(rest);
            presets.push((name, own));
        }
        for (name, preset) in presets {
            let text: String = preset.iter().map(|(key, value)| format!("{key} = {value}\n")).collect();
            let mut all = opts(&text);
            for (key, value) in preset {
                let o = opt(&mut all, key);
                assert!(!idle(o.def) && !o.def.at_launch(), "{name}: {key} does nothing here");
                let wants = o.def.choices.iter().find(|c| c.text == value).map(|c| c.value);
                assert_eq!(wants.is_none(), value == "default", "{name}: {key} has no {value}");
                assert_eq!(o.value(), wants, "{name}: {key} = {value}");
                let goes = match o.def.target {
                    Target::Field { at, .. } => {
                        // (Whatever the engine has there by itself, the preset's value is not held back.)
                        for own in [0.0, 1.0, 3.0] {
                            assert!(wants.is_none() || counts(o.def.key, wants, own, None) == wants, "{name}: {key} = {value} is held back");
                        }
                        format!("the engine's settings, {at:#x}")
                    }
                    ours => format!("{ours:?}"),
                };
                println!("{name}: {key} = {value} -> {goes} {:?}", o.value());
            }
        }
    }

    /// The model of Ray Reconstruction is still the chosen one at the next start.
    #[test]
    fn the_model_of_ray_reconstruction_is_kept() {
        let folder = std::env::temp_dir().join(format!("tequila-rr-preset-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.ini");
        assert!(!file::default_text().contains("rr_preset"));
        for (text, value) in [("f", Some(6.0)), ("d", Some(4.0)), ("auto", Some(0.0)), ("default", None)] {
            keep(&path, setting("rr_preset"), text).unwrap();
            let file = std::fs::read_to_string(&path).unwrap();
            assert_eq!(file.matches("rr_preset").count(), 1, "{text}");
            assert_eq!(opt(&mut opts(&file), "rr_preset").value(), value, "{text}");
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// Every option Tequila's own file has stands in a new one, in the same section and order, and nothing of the size.
    #[test]
    fn a_new_file_has_every_option_at_its_default() {
        let text = file::default_text();
        let file = file::File::parse(&text);
        let keys: Vec<_> = file.entries().map(|e| (e.key, e.value)).collect();
        let of = |page| SETTINGS.iter().filter(move |s| s.page == page && !s.at_launch() && !once_chosen(s)).map(|s| (s.key, "default"));
        assert_eq!(keys, of(larp_game::settings::Page::Picture).chain(of(larp_game::settings::Page::Untested)).collect::<Vec<_>>());
        assert!(opts(&text).iter().all(|o| o.value().is_none()));
    }

    #[test]
    fn a_choice_changes_one_line_of_the_players_file() {
        let folder = std::env::temp_dir().join(format!("tequila-settings-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.ini");
        // None yet: all of it is written, and reads as nothing set.
        keep(&path, setting("first_person"), "on").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let set: Vec<_> = opts(&text).iter().filter(|o| o.value().is_some()).map(|o| o.def.key).collect();
        assert_eq!(set, ["first_person"]);
        // The player's own, with notes, other line ends and keys nobody here knows.
        let theirs = "; mine\r\n[picture]\r\nhdr = on ; for the TV\r\nsync_interval_of_mine = 1\r\nfirst_person = on\r\n";
        std::fs::write(&path, theirs).unwrap();
        keep(&path, setting("first_person"), "off").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs.replace("first_person = on", "first_person = off"));
        // Somebody else wrote it meanwhile: theirs stays.
        assert!(write(&path, Some("what it was"), "ours").is_err());
        assert!(write(&path, None, "ours").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs.replace("first_person = on", "first_person = off"));
        // Written with an editor that takes two bytes for a letter: read all the same, and written the usual way.
        let wide = |text: &str| [vec![0xFF, 0xFE], text.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat();
        std::fs::write(&path, wide(theirs)).unwrap();
        keep(&path, setting("first_person"), "off").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs.replace("first_person = on", "first_person = off"));
        // Somebody has it for himself for a moment.
        let held = std::fs::File::options().read(true).share_mode(0).open(&path).unwrap();
        assert!(std::fs::read(&path).is_err());
        std::thread::scope(|s| {
            s.spawn(move || {
                std::thread::sleep(Duration::from_millis(200));
                drop(held);
            });
            keep(&path, setting("first_person"), "on").unwrap();
        });
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "nothing is left over");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_engines_settings_get_the_players_and_keep_the_rest() {
        let mut block = vec![0u8; BLOCK_SIZE];
        let b = Block(block.as_mut_ptr());
        let field = |key: &str| match setting(key).target {
            Target::Field { at, kind } => (at, kind),
            _ => panic!("{key} is no field"),
        };
        let (rate, lod, grass, small) = (field("frame_rate"), field("lod_scale"), field("grass_lod"), field("small_cull_threshold"));
        let Target::OutputSize { width_at, height_at } = setting("resolution").target else { panic!() };
        // SAFETY: a block of this test's.
        unsafe {
            let fill = || {
                b.put(rate.0, rate.1, 30.0);
                b.put(lod.0, lod.1, 1.0);
                b.put(grass.0, grass.1, 0.5);
                b.put(small.0, small.1, 0.0);
                b.put(width_at, Kind::U32, 1920.0);
                b.put(height_at, Kind::U32, 1200.0);
                b.put(0x638, Kind::Bool, 0.0);
            };
            fill();
            let mut s = State { path: PathBuf::new(), unread: None, turned_off: None, opts: opts("frame_rate = 60\ngrass_lod = default\n"), output: None, changed: Vec::new() };
            opt(&mut s.opts, "draw_scale").env = Some(0.5);
            let said = applying(&mut s, b).unwrap();
            assert!(said.contains("frame_rate = 60 (it had 30)") && said.contains("the picture is 1920x1080"), "{said}");
            let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-5, "{a} {b}");
            near(b.get(rate.0, rate.1), 60.0);
            near(b.get(lod.0, lod.1), 0.5);
            near(b.get(grass.0, grass.1), 0.25);
            near(b.get(small.0, small.1), 1.25);
            // The size the engine does not have, and nobody chose, became one it has, and the interface has its own picture.
            assert_eq!((b.get(width_at, Kind::U32), b.get(height_at, Kind::U32)), (1920.0, 1080.0));
            assert_eq!([0x638, 0x63C, 0x640].map(|at| b.get(at, if at == 0x638 { Kind::Bool } else { Kind::U32 })), [1.0, 3840.0, 2160.0]);
            // Again: the same comes out of it, and nothing is said.
            fill();
            assert_eq!(applying(&mut s, b), None);
            near(b.get(lod.0, lod.1), 0.5);
            assert_eq!(b.get(height_at, Kind::U32), 1080.0);
            // As large as the interface's picture: it needs none.
            let mut s = State { path: PathBuf::new(), unread: None, turned_off: None, opts: opts(""), output: None, changed: Vec::new() };
            b.put(width_at, Kind::U32, 3840.0);
            b.put(height_at, Kind::U32, 2160.0);
            assert!(applying(&mut s, b).unwrap().ends_with("the picture is 3840x2160"));
            assert_eq!(b.get(0x638, Kind::Bool), 0.0);
        }
        // One the player chose stays; another shape and a larger picture come out of the options together.
        let of = |text: &str| {
            let (size, rest) = text.split_once('\n').unwrap();
            let mut all = opts(rest);
            let o = opt(&mut all, "resolution");
            o.env = size.strip_prefix("resolution = ").and_then(|size| meant(o.def, size));
            chosen(&all).map(|(shape, _)| (shape.output, shape.smaller))
        };
        assert_eq!(of("resolution = 3440x1440\n"), Some(((3440, 1440), None)));
        assert_eq!(of("\naspect_ratio = 21:9\n"), None);
        if std::env::var_os("LARP_CONSOLE").is_none() {
            assert_eq!(of("resolution = 2560x1440\naspect_ratio = 21:9\n"), Some(((3440, 1440), None)));
            assert_eq!(of("resolution = 2560x1440\nsupersampling = 1.5\n"), Some(((3840, 2160), Some((2560, 1440)))));
        }
    }

    /// The size the block has after two applies of settings with `resolution = 2560x1440` and `rest`, and the lens flares' divisor.
    fn applied(rest: &str, settled: Option<(u32, u32)>) -> ((u32, u32), f64) {
        let mut bytes = vec![0u8; BLOCK_SIZE];
        let block = Block(bytes.as_mut_ptr());
        let mut all = opts(rest);
        let resolution = opt(&mut all, "resolution");
        resolution.env = meant(resolution.def, "2560x1440");
        let target = resolution.def.target;
        let flares = setting("lens_flares_screen_res_div_exponent").target;
        let mut s = State { path: PathBuf::new(), unread: None, turned_off: None, opts: all, output: settled, changed: Vec::new() };
        // SAFETY: a block of this test's.
        unsafe {
            for _ in 0..2 {
                block.takes(target, size(1920, 1080));
                block.takes(flares, 2.0);
                applying(&mut s, block);
                // The engine's own size is kept, not the one that went over it.
                assert_eq!(opt(&mut s.opts, "resolution").own, Some(size(1920, 1080)));
            }
            let (w, h) = size_of(block.has(target).unwrap());
            assert_eq!(s.output, Some((w, h)));
            ((w, h), block.has(flares).unwrap())
        }
    }

    #[test]
    fn the_settled_size_is_not_undone_by_the_bare_resolution() {
        assert_eq!(applied("", None).0, (2560, 1440));
        if std::env::var_os("LARP_CONSOLE").is_none() {
            assert_eq!(applied("aspect_ratio = 21:9\n", None).0, (3440, 1440));
            assert_eq!(applied("supersampling = 1.5\n", None).0, (3840, 2160));
        }
        // As `LARP_ULTRAWIDE=1` settles it: a size that `resolution` does not name.
        assert_eq!(applied("", Some((3440, 1440))).0, (3440, 1440));
    }

    #[test]
    fn the_lens_flares_are_held_by_the_size_of_the_first_apply() {
        if std::env::var_os("LARP_LENS_FLARES_ABOVE_RETAIL").is_none() {
            // (3840x2160 is held at 3 even without an external upscaler; 2560x1440 without one stays at 2.)
            assert_eq!(applied("upscaler = off\n", Some((3840, 2160))).1, 3.0);
            assert_eq!(applied("upscaler = off\n", None).1, 2.0);
        }
    }

    /// The engine's first settings are enough: nothing has to be opened or picked for a saved distance to count.
    #[test]
    fn a_saved_distance_counts_with_the_engines_first_settings() {
        let mut bytes = vec![0u8; BLOCK_SIZE];
        let block = Block(bytes.as_mut_ptr());
        let Target::Field { at, kind } = setting("lod_scale").target else { panic!() };
        // (Whatever the environment of the test says.)
        for (scale, own_lod, wanted) in [(Some(0.7), None, Some(0.7)), (Some(1.5), None, Some(1.5)), (Some(0.7), Some(2.0), Some(2.0)), (Some(1.0), None, None), (None, None, None)] {
            let mut s = State { path: PathBuf::new(), unread: None, turned_off: None, opts: opts(""), output: None, changed: Vec::new() };
            opt(&mut s.opts, "draw_scale").env = scale;
            opt(&mut s.opts, "lod_scale").env = own_lod;
            assert_eq!(distance(&s.opts, scale), own_lod, "the engine's own is not known yet");
            // SAFETY: a block of this test's.
            let has = unsafe {
                block.put(at, kind, 1.0);
                applying(&mut s, block);
                block.get(at, kind)
            };
            let got = distance(&s.opts, scale);
            assert_eq!(got.map(|v| v as f32), wanted.map(|v: f64| v as f32));
            // The world's scale is what the engine copies out of its settings by itself.
            assert_eq!(has as f32, wanted.unwrap_or(1.0) as f32);
        }
    }

    #[test]
    #[ignore = "run with LARP_DRAW_TEXTURE_DISTANCE=0 to verify the original INI and distance rules"]
    fn draw_texture_rollback_keeps_the_old_file_and_block_rules() {
        let key = "tex_lod_scale_global";
        assert_eq!(at_distance(key, 1.0, 1.5), None);
        assert_eq!(at_distance("lod_scale", 1.0, 1.5), Some(1.5));
        for (ini, expected) in [("2", Some(2.0)), ("3", None), ("2\n[untested]\ntex_lod_scale_global = default", None)] {
            assert_eq!(opt(&mut opts(&format!("[picture]\n{key}={ini}")), key).value(), expected);
        }
    }

    #[test]
    fn texture_distance_uses_only_near_fields_and_their_own_bounds() {
        let near = ["global", "buildings", "objects", "hd", "orphan_hd", "mat_high"];
        for def in SETTINGS.iter().filter(|d| d.key.starts_with("tex_lod_scale_")) {
            let key = def.key;
            let base = if key == "tex_lod_scale_mat_high" { 0.25 } else { 1.0 };
            assert_eq!(at_distance(key, base, 1.0), None);
            assert_eq!(at_distance(key, 0.0, 1.5), None);
            if near.contains(&key.trim_start_matches("tex_lod_scale_")) {
                assert_eq!(at_distance(key, base, 1.5), Some(base * 1.5), "{key}");
                assert_eq!(at_distance(key, base, 0.2), Some(base * 0.25), "{key}");
                assert_eq!(at_distance(key, base * 3.0, 1.5), Some(base * 4.0), "{key}");
            } else {
                assert_eq!(at_distance(key, base, 1.5), None, "{key}");
                assert_eq!(at_distance(key, base, 0.5), None, "{key}");
            }
        }
    }

    #[test]
    fn texture_distance_follows_live_changes_without_compounding_or_overriding_explicit_fields() {
        let mut bytes = vec![0u8; BLOCK_SIZE];
        let block = Block(bytes.as_mut_ptr());
        let ini = "[picture]\ndraw_scale = 150%\ntex_lod_scale_global = 3\n[untested]\ntex_lod_scale_global = default\ntex_lod_scale_objects = 2";
        let mut s = State { path: PathBuf::new(), unread: None, turned_off: None, opts: opts(ini), output: None, changed: vec![] };
        let pick = |s: &mut State, key: &'static str, text| {
            assert!(opt(&mut s.opts, key).select(choice(setting(key), text).unwrap()));
            s.changed.push(key);
        };
        // SAFETY: a full test block, at the retail offsets for global, high, medium, buildings, objects, HD, orphan HD and distant.
        unsafe {
            let fields = [0x528, 0x52c, 0x530, 0x538, 0x53c, 0x540, 0x544, 0x548];
            let values = || fields.map(|at| block.get(at, Kind::F32));
            let original = [1.0, 0.25, 0.5, 1.0, 1.0, 1.0, 1.0, 2.0];
            for (at, v) in fields.into_iter().zip(original) {
                block.put(at, Kind::F32, v);
            }
            for _ in 0..2 {
                applying(&mut s, block);
                assert_eq!(values(), [3.0, 0.375, 0.5, 1.5, 2.0, 1.5, 1.5, 2.0]);
            }
            pick(&mut s, "draw_scale", "50%");
            changing(&mut s, block);
            assert_eq!(values(), [3.0, 0.125, 0.5, 0.5, 2.0, 0.5, 0.5, 2.0]);
            pick(&mut s, "tex_lod_scale_global", "default");
            changing(&mut s, block);
            assert_eq!(values()[0], 0.5);
            pick(&mut s, "draw_scale", "default");
            pick(&mut s, "tex_lod_scale_objects", "default");
            changing(&mut s, block);
            assert_eq!(values(), original);
        }
    }

    #[test]
    fn texture_distance_ini_accepts_either_section_and_finite_in_range_numbers() {
        let key = "tex_lod_scale_global";
        let read = |text: &str| opt(&mut opts(text), key).value();
        for section in ["picture", "untested"] {
            for (text, expected) in [("2", Some(2.0)), ("1.375", Some(1.375)), ("4", Some(4.0)), ("4.5", None), ("0.2", None), ("NaN", None), ("inf", None)] {
                assert_eq!(read(&format!("[{section}]\n{key} = {text} ; comment")), expected);
            }
        }
        assert_eq!(read(&format!("{key}=3\n{key}=2\n{key}=oops")), Some(2.0));
        assert_eq!(read(&format!("{key}=2\n{key}=1.25")), Some(1.25));
        assert_eq!(opt(&mut opts("tex_lod_scale_lod=3.125"), "tex_lod_scale_lod").value(), None);
    }

    #[test]
    fn texture_distance_menu_reset_clears_duplicate_overrides_across_sections() {
        let key = "tex_lod_scale_global";
        let path = std::env::temp_dir().join(format!("tequila-texture-{}.ini", std::process::id()));
        let text = format!("\u{feff}[picture]\r\n{key} = 2 ; custom\r\n[untested]\r\n{key} = default\r\n");
        assert_eq!(opt(&mut opts(&text), key).value(), Some(2.0));
        std::fs::write(&path, &text).unwrap();
        keep(&path, setting(key), "default").unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(saved, text.replacen(key, &format!("; {key}"), 1));
        assert_eq!(opt(&mut opts(&saved), key).value(), None);
    }

    #[test]
    fn a_change_goes_into_a_copy_of_what_the_engine_has() {
        let at = |key: &str| match setting(key).target {
            Target::Field { at, kind } => (at, kind),
            _ => unreachable!(),
        };
        let mut bytes = vec![0u8; BLOCK_SIZE];
        let block = Block(bytes.as_mut_ptr());
        // SAFETY: this test's own.
        let get = |key: &str| unsafe { block.get(at(key).0, at(key).1) };
        let put = |key: &str, v| unsafe { block.put(at(key).0, at(key).1, v) };
        put("frame_rate", 30.0);
        put("lod_scale", 1.0);
        put("small_cull_threshold", 1.0);
        let mut s = State { path: PathBuf::new(), unread: None, turned_off: None, opts: opts("frame_rate = 60\n"), output: Some((2560, 1440)), changed: Vec::new() };
        // SAFETY: as above.
        let turn = |s: &mut State| unsafe { changing(s, block) };
        // (What the engine had by itself is known from its first settings.)
        for o in &mut s.opts {
            // SAFETY: as above.
            o.own = unsafe { block.has(o.def.target) };
        }
        assert_eq!(turn(&mut s), "");
        let pick = |s: &mut State, key: &'static str, text: &str| {
            let o = s.opts.iter_mut().find(|o| o.def.key == key).unwrap();
            assert!(o.select(choice(o.def, text).unwrap()));
            s.changed.push(key);
        };
        pick(&mut s, "frame_rate", "default");
        assert_eq!((turn(&mut s).as_str(), get("frame_rate")), ("frame_rate = 30", 30.0));
        // An explicit choice wins over draw distance.
        pick(&mut s, "draw_scale", "50%");
        pick(&mut s, "small_cull_threshold", "4");
        turn(&mut s);
        assert_eq!((get("lod_scale"), get("small_cull_threshold"), get("grass_lod")), (0.5, 4.0, 0.0));
        pick(&mut s, "draw_scale", "default");
        pick(&mut s, "small_cull_threshold", "default");
        turn(&mut s);
        assert_eq!((get("lod_scale"), get("small_cull_threshold")), (1.0, 1.0));
        assert!(s.changed.is_empty());
    }

    /// The launcher's Auto leaves the line out, this menu writes `default`: either way the engine's own switch is not touched.
    #[test]
    fn motion_blur_on_auto_is_the_engines_own() {
        for (line, value) in [("", None), ("motion_blur = default", None), ("motion_blur = off", Some(0.0)), ("motion_blur = on", Some(1.0))] {
            let mut all = opts(line);
            let blur = opt(&mut all, "motion_blur");
            assert_eq!(blur.value(), value, "{line}");
            for own in [None, Some(0.0), Some(1.0)] {
                assert_eq!(held::held("motion_blur", blur.value(), own), value, "{line}, {own:?}");
            }
        }
    }

    #[test]
    fn f7_leaves_a_forced_camera_and_its_saved_choice_alone() {
        let mut all = opts("first_person = on");
        let camera = opt(&mut all, "first_person");
        let saved = camera.pick;
        for forced in [1.0, 0.0] {
            camera.env = Some(forced);
            assert_eq!(f7_pick(camera, forced == 0.0), Err("Set by LARP_FIRST_PERSON"));
            assert_eq!((camera.pick, camera.running, camera.value()), (saved, saved, Some(forced)));
        }
        camera.env = None;
        f7_pick(camera, false).unwrap();
        assert_ne!(camera.pick, saved);
        assert_eq!(camera.value(), Some(0.0));
    }

    #[test]
    fn a_hotkey_acts_once_for_each_press_and_never_for_one_a_menu_had() {
        let key = Hotkey::new();
        let look = |down, ours| key.pressed(down, || ours);
        assert_eq!([look(false, true), look(true, true), look(true, true), look(false, true), look(true, true)], [false, true, false, false, true]);
        look(false, true);
        // Pressed in a menu or another window and still held as that closes.
        assert_eq!([look(true, false), look(true, true), look(false, true), look(true, true)], [false, false, false, true]);
    }

    #[test]
    fn the_log_says_what_is_asked_of_dlss() {
        let all = opts("ray_reconstruction = on\nrr_preset = f\ndlss_preset = k");
        assert_eq!(dlss_state(&all), "ray_reconstruction = on, rr_preset = f, dlss_preset = k, beer_rr = default");
        let nr = opts("nr_style = 1\nnr_preset = 2");
        assert_eq!(opt(&mut nr.into_iter().collect::<Vec<_>>(), "nr_style").value(), Some(1.0));
        let mut nr = opts("nr_style = Style 3\nnr_preset = 3");
        assert_eq!(opt(&mut nr, "nr_style").value(), Some(3.0));
        assert_eq!(opt(&mut nr, "nr_preset").value(), Some(3.0));
        // (The presets by the names the menus show.)
        for (word, number) in [("auto", 0.0), ("A", 1.0), ("b", 2.0)] {
            assert_eq!(opt(&mut opts(&format!("nr_preset = {word}")), "nr_preset").value(), Some(number), "{word}");
        }
    }

    #[test]
    fn native_fog_filter_takes_precedence_over_darner() {
        let native = "LARP_FOG_FILTER";
        let darner = "DARNER_FOG_FILTER";
        assert_eq!(variable_for(native, |_| false), native);
        assert_eq!(variable_for(native, |key| key == darner), darner);
        assert_eq!(variable_for(native, |_| true), native);
    }

    #[test]
    fn the_old_variable_of_the_overlays_side_still_counts() {
        let corner = setting("panel_corner").env.unwrap();
        assert_eq!(variable_for(corner, |name| name == "LARP_HUD_SIDE"), "LARP_HUD_SIDE");
        assert_eq!(variable_for(corner, |_| true), corner);
        assert_eq!(variable_for(corner, |_| false), corner);
    }

    #[test]
    fn native_rr_override_takes_precedence_over_classic() {
        let native = setting("rr_preset").env.unwrap();
        let classic = "LARP_RR_PRESET";
        assert_eq!(variable_for(native, |_| true), "LARP_DLSS_RR_PRESET");
        assert_eq!(variable_for(native, |name| name == classic), classic);
        assert_eq!(variable_for("LARP_DLSS_PRESET", |name| name == classic), "LARP_DLSS_PRESET");
    }

    #[test]
    fn a_model_is_a_letter_or_its_number() {
        let of = |key: &str| SETTINGS.iter().find(|d| d.key == key).unwrap();
        for key in ["dlss_preset", "rr_preset"] {
            assert_eq!(["E", " e ", "5", "0", "p", "off"].map(|t| meant(of(key), t)), [Some(5.0), Some(5.0), Some(5.0), Some(0.0), None, None]);
        }
        assert_eq!(meant(of("rr_preset"), "16"), None);
        assert_eq!(["16", "4294967295", "4294967296", "auto"].map(|s| meant(of("dlss_preset"), s)), [Some(16.0), Some(f64::from(u32::MAX)), None, None]);
        // Each choice's word is the letter of its number.
        assert!(["dlss_preset", "rr_preset"].iter().flat_map(|k| of(k).choices.iter().map(move |c| (k, c))).all(|(k, c)| meant(of(k), c.text) == Some(c.value)));
    }

    #[test]
    fn what_the_card_was_lost_with_is_off_at_the_next_start_and_only_then() {
        let at = std::env::temp_dir().join(format!("tequila-lost-{}", std::process::id()));
        std::fs::create_dir_all(&at).unwrap();
        let path = at.join("settings.ini");
        std::fs::write(&path, "neural_rendering = on\nvignette = on\n").unwrap();
        let start = || {
            let text = std::fs::read_to_string(&path).unwrap();
            let mut opts = options(&path, &file::File::parse(&text));
            let off = without_what_lost_the_card(&path, &mut opts);
            (off.map(|(key, _)| key), opts.iter().find(|o| o.def.key == "neural_rendering").unwrap().value())
        };
        assert_eq!(start(), (None, Some(1.0)));
        std::fs::write(loss(&path), "neural_rendering").unwrap();
        assert_eq!(start(), (Some("neural_rendering"), Some(0.0)));
        // The file has it, and the player may turn it on again.
        assert_eq!(start(), (None, Some(0.0)));
        keep(&path, SETTINGS.iter().find(|d| d.key == "neural_rendering").unwrap(), "on").unwrap();
        assert_eq!(start(), (None, Some(1.0)));
        assert!(std::fs::read_to_string(&path).unwrap().contains("vignette = on"));
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn a_press_of_the_overlays_key_is_not_kept_where_the_environment_says_the_mode() {
        let _alone = alone();
        let folder = std::env::temp_dir().join(format!("tequila-overlay-env-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.ini");
        let text = "[picture]\noverlay_mode = simple\n";
        std::fs::write(&path, text).unwrap();
        let mut all = opts(text);
        opt(&mut all, "overlay_mode").env = Some(3.0);
        *state() = Some(State { path: path.clone(), unread: None, turned_off: None, opts: all, output: None, changed: Vec::new() });
        keep_overlay_mode(0);
        assert_eq!(opt(&mut state().as_mut().unwrap().opts, "overlay_mode").pick, Some(2));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        *state() = None;
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn dolby_vision_compatibility_is_off_until_chosen_and_takes_its_three_words() {
        use crate::render::hdr::dolby::Mode;
        let of = setting("dolby_vision");
        assert_eq!((of.env, of.target.layer_default()), (Some("LARP_DOLBY_VISION"), Some("off")));
        assert_eq!(Mode::of(None), Mode::Off);
        for (text, mode) in [("off", Mode::Off), (" AUTO ", Mode::Auto), ("on", Mode::On), ("0", Mode::Off), ("1", Mode::On)] {
            assert_eq!(Mode::of(meant(of, text)), mode, "{text}");
            assert!(meant(of, text).is_some(), "{text}");
        }
        for text in ["", "lldv", "3"] {
            assert_eq!(meant(of, text), None, "{text:?}");
        }
    }

    #[test]
    fn a_menu_has_only_what_does_something() {
        let hidden: Vec<_> = SETTINGS.iter().filter(|d| idle(d)).map(|d| d.key).collect();
        let something = ["dark_edges", "reflex", "hdr", "ray_reconstruction", "neural_rendering", "neural_rendering_scale", "frame_generation", "frame_generator", "sync_interval", "scaling_mode", "pace"];
        assert!(something.iter().all(|key| !hidden.contains(key)), "{hidden:?}");
        assert!(choose("no such thing", None).is_err());
        assert!(in_vain(Target::HudPlacement, (2560, 1440)) && !in_vain(Target::HudPlacement, (3440, 1440)));
        assert!(in_vain(Target::HudScale, (3840, 2160)) != engine::budget::apart() && !in_vain(Target::HudScale, (2560, 1440)));
    }
}
