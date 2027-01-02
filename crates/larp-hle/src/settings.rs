//! The layer's settings for the title (`larp_game::settings`): the
//! settings file beside the saves, the values it gives put into the
//! title's settings blocks at the title's own points, and the menu over
//! the game that changes them (F10, [`input`]).
//!
//! How a value reaches the title: at the entry of every
//! `frame_settings_mgr_apply` ([`applying`]), the block the title is about
//! to make current gets every value of ours, so the boot apply has them
//! before anything reads them. What this run puts in is fixed at the start
//! for an option that takes effect at the next start. An option that takes
//! effect while the title runs is changed the way the title's menu pages
//! change a setting: at the entry of the condition of the settings
//! manager's update ([`asking`]), which the title asks every frame, a copy
//! of the current block with the new value goes to the manager's set. The set keeps it as
//! pending, which the update then commits through the apply, or, for a
//! field of the title's restart list, as restart-pending with a frame
//! reset asked for, which the render thread commits at its next frame
//! boundary before it makes the renderer's resources again
//! (`larp_game::settings::When::Reset`).
//!
//! The same way, once the world draws, the HDR black level is given one
//! step off for a frame and then back, so the title's HDR picture takes its
//! HDR settings at a start where it would not (`hdr_step`).
//!
//! An option the title takes only at its start (the output size) is given
//! at the launch by its environment variable and is in neither the file nor
//! the menu (`larp_game::settings::Setting::at_launch`).

mod file;
mod menu;
mod tex_upgrades;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};

use larp_game::hooks::SettingsManager;
use larp_game::settings::{BLOCK_SIZE, EstimateOption, Kind, SETTINGS, ScreenEffect, Setting, Target, When, size, size_of};

pub(crate) use menu::{BACK_PADS, BackPads, PAD_BACK, SCRIPT_BACK, input_with_pad_ids};
pub use menu::{
    BACK, CONFIRM, DOWN, FIRST_PERSON, LEFT, NEXT_PAGE, PREV_PAGE, RIGHT, TOGGLE, UP, input,
    input_with_keys,
};

/// An option's value: one of its choices, or `None`, the title's own (the
/// layer's, for one of the layer's options).
type Pick = Option<usize>;

struct Opt {
    def: &'static Setting,
    /// The file's value.
    wanted: Pick,
    /// What this run puts into the title: the file's value at the start for
    /// an option that takes effect at the next start, the last one given to
    /// the title for one that takes effect at once.
    running: Pick,
    /// A change of an option that takes effect at once, waiting for the
    /// manager's next update.
    queued: Option<Pick>,
    /// The title's own value as its blocks carry it where ours is not in
    /// them (read at its first apply for every option).
    title: Option<f64>,
    /// The environment's value, when a variable fixes the option: its text
    /// and the number.
    env: Option<(String, f64)>,
}

impl Opt {
    /// The number this run writes, if any.
    fn written(&self) -> Option<f64> {
        self.env
            .as_ref()
            .map(|e| e.1)
            .or_else(|| self.running.map(|i| self.def.choices[i].value))
    }

    /// Queues what runs already, for a value of ours that moved under it: false, and nothing queued,
    /// when the player gave one.
    fn asks_again(&mut self) -> bool {
        if self.written().is_some() {
            return false;
        }
        self.queued.get_or_insert(self.running);
        true
    }

    /// When a change takes effect in this run. One of the layer's own
    /// options does not go through the title's settings manager.
    fn when(&self, live: bool) -> When {
        match self.def.when {
            When::Now | When::Reset if !live && self.def.target.in_block() => {
                When::Start("no hook of the condition of the settings manager's update")
            }
            When::Reset if matches!(self.def.target, Target::Upscaler | Target::UpscalerScale | Target::FsrVersion) && !larp_gpu::dlss::live() => {
                When::Start("none of DLSS, FSR and XeSS is there, or no hook of the title's frame reset")
            }
            w @ (When::Now | When::Reset) if matches!(self.def.target, Target::FrameGenerator | Target::FrameGeneration) => {
                xess_when(self.def.target, self.wanted.map(|i| self.def.choices[i].value), Xess::now()).unwrap_or(w)
            }
            w => w,
        }
    }

    fn text(&self, pick: Pick) -> String {
        match pick {
            None if matches!(self.def.target, Target::FirstPersonFov | Target::ThirdPersonFov) => "Game default".to_owned(),
            Some(i) if matches!(self.def.target, Target::FirstPersonFov | Target::ThirdPersonFov) => format!("{} deg", self.def.choices[i].text),
            Some(i) if matches!(self.def.target, Target::Upscaler) && self.def.choices[i].text == "off" => {
                "Game Default (TAAU)".to_owned()
            }
            // The words of the launcher; the file has `off`, `on` and `renodx`.
            Some(i) if self.def.target == Target::Reno4(0) => ["Vanilla", "Vanilla+", "PhotopicDRT", "PsychoV-37", "SDR"][i].into(),
            Some(i) if self.def.target == Target::Reno4(12) => ["Auto", "DCI-P3", "BT.2020"][i].into(),
            None if self.def.target == Target::Reno4(0) => "PhotopicDRT".into(),
            Some(i) if self.def.target == Target::Hdr => match self.def.choices[i].text {
                "on" => "HDR10".to_owned(),
                "renodx" => "RenoDX HDR".to_owned(),
                _ => "Off".to_owned(),
            },
            pick if self.def.target == Target::NeuralRenderingScale => {
                let text = pick.map_or_else(|| self.def.target.layer_default().unwrap_or_default(), |i| self.def.choices[i].text);
                let named = larp_game::settings::nr_scale_name(text).map_or_else(|| text.to_owned(), |name| format!("{text} {name}"));
                if pick.is_some() { named } else { format!("default ({named})") }
            }
            // The file has the numbers; NVIDIA's names for them here.
            Some(i) if self.def.target == Target::NrPreset => {
                larp_game::settings::NR_PRESET_NAMES.get(i).copied().unwrap_or(self.def.choices[i].text).to_owned()
            }
            None if self.def.target == Target::NrPreset => "default (Auto)".to_owned(),
            Some(i) => self.def.choices[i].text.to_owned(),
            None if self.def.target == Target::UpscalerScale => {
                let scale = larp_gpu::dlss::default_scale(crate::console::current());
                format!("default ({})", self.number(f64::from(scale)))
            }
            None if let Some(ours) = self.def.target.layer_default() => format!("default ({ours})"),
            None => match self.title {
                Some(v) => format!("title ({})", self.number(v)),
                None => "title".to_owned(),
            },
        }
    }

    /// A number as its choice's text if one has it.
    fn number(&self, v: f64) -> String {
        if let Some(c) = self.def.choices.iter().find(|c| (c.value - v).abs() < 1e-4) {
            return c.text.to_owned();
        }
        if let Target::OutputSize { .. } = self.def.target {
            let (w, h) = size_of(v);
            return format!("{w}x{h}");
        }
        let t = format!("{v:.3}");
        t.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

struct State {
    path: PathBuf,
    file: file::File,
    opts: Vec<Opt>,
    menu: menu::Menu,
    /// The title's settings manager as the hooks found it, and whether its
    /// update is hooked (changes at once).
    manager: Option<&'static SettingsManager>,
    live: bool,
    /// The title's first apply was seen.
    applied: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// A change waits for the manager's update: the one thing the update's
/// hook reads while none does.
static QUEUED: AtomicBool = AtomicBool::new(false);

/// `frame_generator`'s value for Intel XeSS (`larp_gpu::xefg`).
const XESS: f64 = 3.0;

/// The generator this run gave the layer is XeSS ([`ours`]).
static RUNNING_XESS: AtomicBool = AtomicBool::new(false);
/// The frames generated to each of the title's this run gave the layer ([`ours`]).
static RUNNING_FG: AtomicU32 = AtomicU32::new(0);

const XESS_AT_START: &str =
    "XeSS frame generation runs Intel's own swap chain, made only when the game starts: restart to switch";
const XESS_COUNT_AT_START: &str =
    "XeSS frame generation was chosen and is not running in this session: it starts with the game";

/// How XeSS frame generation stands in this run, for when its options take effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Xess {
    /// The generator this run gave the layer is XeSS.
    running: bool,
    /// Intel's swap chain presents in this run.
    presents: bool,
    /// Nothing of this run takes a XeSS frame generation choice: no Intel swap chain, no FSR standing in.
    startup_only: bool,
}

impl Xess {
    fn now() -> Xess {
        Xess {
            running: RUNNING_XESS.load(Ordering::Relaxed),
            presents: larp_gpu::xefg::presents(),
            startup_only: larp_gpu::xefg::startup_only(),
        }
    }
}

/// When a frame generation choice takes effect where XeSS is in play (`None`: as the option says). Intel's swap
/// chain comes or goes only with a start: a generator picked into or out of XeSS waits for the next start, and so
/// does a multiplier for a XeSS that is not running. Taking XeSS at once instead would turn DLSS or FSR frame
/// generation off with nothing in its place (the F10 report: "XeSS 2x" picked, 1x shown).
fn xess_when(target: Target, wanted: Option<f64>, xess: Xess) -> Option<When> {
    match target {
        Target::FrameGenerator if xess.presents || wanted == Some(XESS) => Some(When::Start(XESS_AT_START)),
        Target::FrameGeneration if xess.running && xess.startup_only => Some(When::Start(XESS_COUNT_AT_START)),
        _ => None,
    }
}

/// F10's line for frame generation: XeSS's where it is in play, else the layer's own generators'.
fn frame_generation_status() -> String {
    let xess = larp_gpu::xefg::menu_status(RUNNING_XESS.load(Ordering::Relaxed), RUNNING_FG.load(Ordering::Relaxed));
    join_status(xess, larp_gpu::xefg::fell_back(), larp_gpu::dlssfg::status)
}

fn join_status(xess: Option<String>, fell_back: bool, layer: impl FnOnce() -> String) -> String {
    match xess {
        Some(xess) if fell_back => {
            let layer = layer();
            if layer.is_empty() { xess } else { format!("{xess} {layer}") }
        }
        Some(xess) => xess,
        None => layer(),
    }
}

// Whole degrees, with zero reserved for the game's own camera. The camera
// reads this on its hot path, including during an uncommitted F10 preview.
static FIRST_PERSON_FOV: AtomicU8 = AtomicU8::new(0);
static THIRD_PERSON_FOV: AtomicU8 = AtomicU8::new(0);

/// Horizontal first-person FOV at 16:9, or None to leave the game in control.
pub fn first_person_fov() -> Option<f32> {
    let degrees = FIRST_PERSON_FOV.load(Ordering::Relaxed);
    (degrees != 0).then_some(f32::from(degrees))
}

/// The same for the camera behind the player.
pub fn third_person_fov() -> Option<f32> {
    let degrees = THIRD_PERSON_FOV.load(Ordering::Relaxed);
    (degrees != 0).then_some(f32::from(degrees))
}

/// Read once by `apps/larp`, before the title starts.
static FULL_REFLECTIONS: AtomicBool = AtomicBool::new(false);

/// Whether reflections are asked for at full detail at every quality level.
pub fn full_reflections() -> bool {
    FULL_REFLECTIONS.load(Ordering::Relaxed)
}

// The menu writes only the choice. The weather thread owns all game memory changes.
static RAIN_FIX: AtomicU8 = AtomicU8::new(0);
static RAIN_HOOK: AtomicBool = AtomicBool::new(false);

/// None follows the launcher, so its environment value never locks F10.
pub fn rain_fix() -> Option<bool> {
    match RAIN_FIX.load(Ordering::Relaxed) {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}

/// Called once during startup, after the weather update hook is ready.
pub fn set_rain_hook_available() {
    RAIN_HOOK.store(true, Ordering::Relaxed);
}

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The choice of `s` whose text is `value` (any case) or whose number it
/// is; `Some(None)` for `default`, `None` if it is neither.
fn parse(s: &Setting, value: &str) -> Option<Pick> {
    if s.is_default_value(value) {
        return Some(None);
    }
    let value = s.choice_word(value);
    if let Some(i) = s
        .choices
        .iter()
        .position(|c| c.text.eq_ignore_ascii_case(value))
    {
        return Some(Some(i));
    }
    let n = value.parse::<f64>().ok()?;
    // Match the closest F10 step for hand-edited values from either engine.
    if s.target == Target::HdrUiNits && n.is_finite() {
        return s.choices.iter().enumerate().min_by(|(_, a), (_, b)| {
            (a.value - n.clamp(48.0, 500.0)).abs().total_cmp(&(b.value - n.clamp(48.0, 500.0)).abs())
        }).map(|(i, _)| Some(i));
    }
    s.choices
        .iter()
        .position(|c| (c.value - n).abs() < 1e-4)
        .map(Some)
}

/// LARP_PANEL_SCALE accepts either a percentage (120 or 120%) or the
/// equivalent factor (1.2). A bare percentage is unique to this setting.
fn parse_panel_scale_env(text: &str) -> Option<f64> {
    let text = text.trim();
    if let Ok(percent) = text.parse::<f64>()
        && (75.0..=200.0).contains(&percent)
    {
        return Some(percent / 100.0);
    }
    parse_scale_env(text, 0.75, 2.0)
}

fn parse_scale_env(text: &str, min: f64, max: f64) -> Option<f64> {
    let t = text.trim();
    let v = if let Some(pct) = t.strip_suffix('%') {
        pct.trim().parse::<f64>().ok()? / 100.0
    } else {
        t.parse::<f64>().ok()?
    };
    (v.is_finite() && (min..=max).contains(&v)).then_some(v)
}

/// The environment's value for `s`, if a variable fixes it.
fn env(s: &Setting) -> Option<(String, f64)> {
    let var = s.env?;
    let text = std::env::var(var).ok()?;
    match env_value(s, &text) {
        Some(v) => Some((text.trim().to_owned(), v)),
        None => {
            tracing::warn!("settings: {var}={text} is not a value this option takes, not used");
            None
        }
    }
}

/// The number `text`, an environment variable's, gives option `s`, if it is one the option takes.
fn env_value(s: &Setting, text: &str) -> Option<f64> {
    match s.target {
        Target::UpscalerScale => text
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| (0.33..=1.0).contains(v)),
        Target::Field { .. } => text
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|r| (1..=1000).contains(r))
            .map(f64::from),
        // One of the option's own values, by its text, or its number; off
        // also leaves the title's upscaler unhooked
        // (`larp_gpu::dlss::wanted`).
        // `LARP_FRAME_GENERATOR`: 1 DLSS, 2 FSR, 3 XeSS (as `settings.ini` numbers them).
        Target::Upscaler | Target::FrameGenerator => match text.trim() {
            "0" if s.target == Target::Upscaler => Some(0.0),
            "1" => Some(1.0),
            "2" => Some(2.0),
            "3" => Some(3.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // A strength from 0 to 1, or off.
        Target::Sharpening => match text.trim() {
            t if t.eq_ignore_ascii_case("off") => Some(0.0),
            t => t.parse::<f64>().ok().filter(|v| (0.0..=1.0).contains(v)),
        },
        // DLSS sharpening filter: rcas (0) or cas (1).
        Target::Sharpener => match text.trim().to_ascii_lowercase().as_str() {
            "0" | "rcas" => Some(0.0),
            "1" | "cas" => Some(1.0),
            _ => None,
        },
        // One of the option's own values, by its text.
        Target::Reflex | Target::FsrVersion => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text.trim())).map(|c| c.value),
        // `frame_warp` is intentionally settings-only (`env: None`).
        Target::FrameWarp => None,
        // Degrees, using the exact same parse + clamp policy as `larp_gpu::framewarp`.
        Target::FrameWarpReach => larp_gpu::framewarp::parse_reach_env(text).map(f64::from),
        // The same, or the variable's numbers: 0 none, 1 or 2 one picture
        // to each frame, 3 two, 4 three.
        Target::FrameGeneration => match text.trim() {
            "0" => Some(0.0),
            "1" | "2" => Some(1.0),
            "3" => Some(2.0),
            "4" => Some(3.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // Any even custom resolution accepted by the launcher/engine (`3200x1350`).
        Target::OutputSize { .. } => {
            larp_game::settings::output_choice(text).map(|(w, h)| larp_game::settings::size(w, h))
        }
        Target::HudPlacement => {
            s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(text.trim())).map(|c| c.value)
        }
        // The levels down, 0 to 2 (0 or 1 for a switch), or one of the
        // option's own values.
        Target::TextureDetail | Target::FirstPerson => match text.trim() {
            "0" => Some(0.0),
            "1" => Some(1.0),
            "2" if s.target == Target::TextureDetail => Some(2.0),
            t => s.choices.iter().find(|c| c.text.eq_ignore_ascii_case(t)).map(|c| c.value),
        },
        // Off, HDR10 or RenoDX HDR, by the words `larp_gpu::hdr` reads too.
        Target::Hdr => larp_gpu::hdr::parse_mode(text).map(|mode| f64::from(mode as u8)),
        Target::RayReconstruction | Target::NeuralRendering if matches!(text.trim().to_ascii_lowercase().as_str(), "2" | "force" | "force on") => Some(2.0),
        Target::RayReconstruction | Target::NeuralRendering | Target::ScreenEffect(_) | Target::FullReflections => {
            match text.trim().to_ascii_lowercase().as_str() {
                "0" | "off" | "false" | "no" => Some(0.0),
                "1" | "on" | "true" | "yes" => Some(1.0),
                _ => None,
            }
        }
        // `LARP_RR_RAW_TITLE` names the mode (`larp_hle::rrtitle`).
        Target::BeerRr => match text.trim().to_ascii_lowercase().as_str() {
            "0" | "off" => Some(0.0),
            "beer" => Some(1.0),
            _ => None,
        },
        Target::DisplayMode => match text.trim().to_ascii_lowercase().as_str() {
            "windowed" | "window" | "0" => Some(0.0),
            "borderless" | "borderless-fullscreen" | "borderless_fullscreen" | "fullscreen" | "exclusive" | "1" => {
                Some(1.0)
            }
            _ => None,
        },
        // `perf_alerts` is settings.ini only, like `frame_warp`: no
        // launch variable, nothing in the shader cache's key.
        Target::FirstPersonFov
        | Target::ThirdPersonFov
        | Target::NeuralRenderingScale
        | Target::NrLevel(_)
        | Target::NrPreset
        | Target::NrStyle
        | Target::RainFix
        | Target::PerfAlerts
        | Target::Estimate(_) => None,
        Target::DrawScale => parse_scale_env(text, 0.20, 1.50),
        Target::CrowdDensity | Target::TrafficDensity => parse_scale_env(text, 0.0, 1.50),
        Target::PanelScale => parse_panel_scale_env(text),
        Target::ColorFilter => parse_scale_env(text, 0.0, 1.0),
        Target::PanelOpacity => parse_scale_env(text, 0.20, 1.0),
        Target::PanelCorner => larp_gpu::overlay::corner_named(text).map(f64::from),
        Target::F10Style => match text.trim().to_ascii_lowercase().as_str() {
            "tequila" => Some(0.0),
            "game" => Some(1.0),
            _ => None,
        },
        Target::HdrPaperWhite => larp_gpu::hdr::parse_paper_white(text).map(f64::from),
        Target::Reno4(field) => larp_game::settings::reno4_env(field, text),
        Target::HdrUiNits => text.trim().parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| n.clamp(48.0, 500.0)),
    }
}

/// The frame cap the title runs at, for the performance advisor's
/// `FPS cap` limiter (`frame_rate`: ours, else the title's own; 0 none).
fn note_frame_cap(fps: Option<f64>) {
    larp_gpu::overlay::advisor::note_frame_cap(fps.map(|v| v.round() as u32));
}

/// Gives the layer the value of one of its own options that takes effect
/// while the title runs (`None`: its default); nothing for the others.
fn ours(target: Target, value: Option<f64>) {
    use larp_gpu::reflex::{self, Mode};
    match target {
        Target::Reflex => reflex::set(match value {
            Some(0.0) => Mode::Off,
            Some(2.0) => Mode::Boost,
            _ => Mode::On,
        }),
        Target::FrameWarp => larp_gpu::framewarp::set_mode(larp_gpu::framewarp::Mode::from_u8(
            value.unwrap_or(0.0) as u8,
        )),
        Target::FrameWarpReach => larp_gpu::framewarp::set_reach(value.map(|v| v as f32)),
        Target::FrameGeneration => {
            let generated = value.unwrap_or(0.0) as u32;
            RUNNING_FG.store(generated, Ordering::Relaxed);
            larp_gpu::dlssfg::ask(generated);
            // Live while Intel's swap chain presents: pause, resume or another multiplier.
            larp_gpu::xefg::ask(generated);
        }
        Target::Upscaler => larp_gpu::dlss::ask_upscaler(value.map(|v| v as u32)),
        Target::UpscalerScale => larp_gpu::dlss::ask_scale(value),
        Target::FsrVersion => larp_gpu::dlss::ask_fsr_3_1(value == Some(3.1)),
        Target::Sharpening => larp_gpu::sharpen::ask(value.unwrap_or(0.2)),
        Target::Sharpener => larp_gpu::sharpen::ask_mode(value.unwrap_or(0.0) as u32),
        Target::RayReconstruction => {
            larp_gpu::rr::ask_force(value == Some(2.0));
            larp_gpu::rr::ask(value.map(|v| v != 0.0));
        }
        // Read once, before the replacement shaders open ([`prepare_beer`]).
        Target::BeerRr => larp_gpu::rrraw::ask_beer(value == Some(1.0)),
        Target::NeuralRendering => {
            larp_gpu::dlss::nr::ask_force(value == Some(2.0));
            larp_gpu::dlss::nr::ask(value.map(|v| v != 0.0));
        }
        Target::NeuralRenderingScale => larp_gpu::dlss::nr::ask_scale(value),
        Target::NrLevel(of) => {
            use larp_game::settings::NrLevel;
            use larp_gpu::dlss::nr::{self, Level};
            let of = match of {
                NrLevel::Intensity => Level::Intensity,
                NrLevel::Structure => Level::Structure,
                NrLevel::Tone => Level::Tone,
                NrLevel::Skin => Level::Skin,
            };
            nr::ask_level(of, value);
        }
        Target::NrPreset => larp_gpu::dlss::nr::ask_preset(value.map(|v| v as u32)),
        Target::NrStyle => larp_gpu::dlss::nr::ask_style(value.map(|v| v as u32)),
        Target::FrameGenerator => {
            RUNNING_XESS.store(value == Some(XESS), Ordering::Relaxed);
            larp_gpu::dlssfg::ask_generator(value.map(|v| v as u32));
        }
        Target::TextureDetail => larp_gpu::cardmem::ask_texture_drop(value.unwrap_or(0.0) as u32),
        Target::FullReflections => FULL_REFLECTIONS.store(value == Some(1.0), Ordering::Relaxed),
        Target::FirstPerson => crate::firstperson::set(value == Some(1.0)),
        Target::FirstPersonFov => FIRST_PERSON_FOV.store(value.unwrap_or(0.0) as u8, Ordering::Relaxed),
        Target::ThirdPersonFov => THIRD_PERSON_FOV.store(value.unwrap_or(0.0) as u8, Ordering::Relaxed),
        // Read once, at the first translation; the aim vignette by `apps/larp` through
        // [`screen_effect_kept`].
        Target::ScreenEffect(effect) => {
            let kept = value.is_none_or(|v| v >= 0.5);
            match effect {
                ScreenEffect::DepthOfField => larp_gpu::shader_cache::ask_depth_of_field(kept),
                ScreenEffect::Vignette => {
                    larp_gpu::reno4::master_vignette(kept);
                    larp_gpu::shader_cache::ask_vignette(kept);
                }
                ScreenEffect::DarkEdges => larp_gpu::shader_cache::ask_dark_edges(kept),
                ScreenEffect::HeatHaze => larp_gpu::shader_cache::ask_heat_haze(kept),
                ScreenEffect::AimVignette => {}
            }
        }
        // Borderless fullscreen by default unless windowed is chosen.
        Target::DisplayMode => larp_gpu::ask_display_mode(value.is_none_or(|v| v >= 0.5)),
        Target::Hdr => larp_gpu::hdr::ask(match value {
            Some(2.0) => larp_gpu::hdr::Mode::RenoDx,
            Some(1.0) => larp_gpu::hdr::Mode::Hdr10,
            _ => larp_gpu::hdr::Mode::Off,
        }),
        Target::HdrPaperWhite => larp_gpu::hdr::ask_paper_white(value.map(|v| v as f32)),
        Target::Reno4(field) => larp_gpu::reno4::set(field, value.map(|v| v as f32)),
        Target::HdrUiNits => larp_gpu::hdr::ask_ui_nits(value.map(|v| v as f32)),
        Target::CrowdDensity => crate::population::set_crowd(value.map(|v| v as f32)),
        Target::TrafficDensity => crate::population::set_traffic(value.map(|v| v as f32)),
        Target::ColorFilter => crate::color_filter::set(value.map(|v| v as f32)),
        Target::RainFix => RAIN_FIX.store(value.map_or(0, |v| if v == 0.0 { 1 } else { 2 }), Ordering::Relaxed),
        Target::PanelScale => larp_gpu::overlay::ask_panel_scale((value.unwrap_or(1.0) * 100.0).round() as u32),
        Target::PanelOpacity => larp_gpu::overlay::ask_panel_opacity((value.unwrap_or(0.80) * 100.0).round() as u32),
        Target::PanelCorner => larp_gpu::overlay::ask_panel_corner(value.unwrap_or(0.0) as u32),
        Target::PerfAlerts => {
            use larp_gpu::overlay::advisor;
            advisor::set_mode(advisor::Mode::from_setting(value));
        }
        Target::F10Style => larp_gpu::overlay::ask_menu_style(larp_gpu::overlay::MenuStyle::from_setting(value)),
        // (Asked for once, before the title runs: [`hud_at_the_edges`].)
        Target::HudPlacement => {}
        Target::Estimate(of) => estimate(of, value),
        Target::Field { .. } | Target::OutputSize { .. } | Target::DrawScale => {}
    }
}

/// The estimates' switches and shares as the player last had them: each share counts while its switch is on.
static LIGHT: Shared = Shared::new();
static REFLECTIONS: Shared = Shared::new();
static SUN_LAYERS: AtomicBool = AtomicBool::new(true);

struct Shared(std::sync::Mutex<(bool, f64)>);

impl Shared {
    const fn new() -> Shared {
        Shared(std::sync::Mutex::new((true, 1.0)))
    }

    fn set(&self, of: larp_gpu::estimate::Choice, change: impl FnOnce(&mut (bool, f64))) {
        let mut kept = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        change(&mut kept);
        larp_gpu::estimate::set(of, if kept.0 { kept.1 } else { 0.0 });
    }
}

/// Whether the sun's shadows are asked for in all their layers. Read once by `apps/larp`, before the title starts.
pub fn sun_shadow_layers() -> bool {
    larp_gpu::estimate::on() && SUN_LAYERS.load(Ordering::Relaxed)
}

/// Gives `larp_gpu::estimate` one choice of the player's (`None`: what it is if nothing is chosen, by the option's own text).
fn estimate(of: EstimateOption, value: Option<f64>) {
    use larp_gpu::estimate::{Choice, set};
    let usual = || {
        let def = SETTINGS.iter().find(|s| s.target == Target::Estimate(of))?;
        def.choices.iter().find(|c| c.text == of.usual()).map(|c| c.value)
    };
    let value = value.or_else(usual).unwrap_or(1.0);
    match of {
        EstimateOption::All => set(Choice::All, value),
        EstimateOption::Light => LIGHT.set(Choice::Light, |kept| kept.0 = value != 0.0),
        EstimateOption::LightIntensity => LIGHT.set(Choice::Light, |kept| kept.1 = value),
        EstimateOption::Reflections => REFLECTIONS.set(Choice::Reflections, |kept| kept.0 = value != 0.0),
        EstimateOption::ReflectionsIntensity => REFLECTIONS.set(Choice::Reflections, |kept| kept.1 = value),
        EstimateOption::Probes => set(Choice::Probes, value),
        EstimateOption::Steady => set(Choice::Steady, value),
        EstimateOption::Lamps => set(Choice::Lamps, value),
        EstimateOption::Indoors => set(Choice::Indoors, value),
        EstimateOption::Outdoors => set(Choice::Outdoors, value),
        EstimateOption::Fill => set(Choice::Fill, value),
        EstimateOption::Glass => set(Choice::Glass, value),
        EstimateOption::GlassSky => set(Choice::GlassSky, value),
        EstimateOption::Misses => set(Choice::Remembers, value),
        EstimateOption::OwnColour => set(Choice::OwnColour, value),
        EstimateOption::Smoke => set(Choice::Smoke, value),
        EstimateOption::Fog => set(Choice::Fog, value),
        EstimateOption::DarkRooms => set(Choice::DarkRooms, value),
        EstimateOption::SunLayers => SUN_LAYERS.store(value != 0.0, Ordering::Relaxed),
    }
}

/// How one of the layer's own options stands, where it can say: a line
/// for the menu, empty with nothing to say.
fn ours_status(def: &Setting) -> String {
    if matches!(def.key, "hdr_peak_brightness" | "hdr_black_level" | "hdr_brightness" | "hdr_paper_white" | "hdr_ui_nits") {
        if !larp_gpu::hdr::hdr_active() {
            return "No effect while HDR10 is inactive.".into();
        }
        if def.key == "hdr_peak_brightness"
            && let Some([_, peak, _]) = larp_gpu::hdr::display_info()
        {
            return format!("HDR10 display peak used by the game is {peak:.0} nits.");
        }
    }
    match def.target {
        Target::RainFix if !RAIN_HOOK.load(Ordering::Relaxed) => {
            "Rain Fix unavailable. Requires the weather hook for build 1.0.2.1.".into()
        }
        Target::RainFix => String::new(),
        Target::Reflex => larp_gpu::reflex::status(),
        Target::FrameWarp | Target::FrameWarpReach => larp_gpu::framewarp::status(),
        Target::FrameGeneration | Target::FrameGenerator => frame_generation_status(),
        Target::Upscaler | Target::UpscalerScale | Target::FsrVersion => larp_gpu::dlss::status(),
        Target::Sharpening | Target::Sharpener => larp_gpu::sharpen::status(),
        Target::RayReconstruction => larp_gpu::rr::status(),
        Target::BeerRr => larp_gpu::rrraw::status(),
        Target::NeuralRendering | Target::NeuralRenderingScale | Target::NrLevel(_) | Target::NrPreset | Target::NrStyle => larp_gpu::dlss::nr::status(),
        Target::TextureDetail => larp_gpu::cardmem::texture_drop_status(),
        Target::DisplayMode => larp_gpu::display_mode_status(),
        Target::Hdr | Target::HdrPaperWhite => larp_gpu::hdr::status(),
        Target::HdrUiNits if larp_gpu::hdr::mode() == larp_gpu::hdr::Mode::RenoDx => {
            format!("RenoDX UI white: {:.0} nits.", larp_gpu::hdr::ui_nits())
        }
        Target::Reno4(_) if larp_gpu::hdr::hdr_active() && larp_gpu::hdr::mode() == larp_gpu::hdr::Mode::RenoDx => String::new(),
        Target::Reno4(_) | Target::HdrUiNits => "Choose RenoDX HDR and restart to use this setting.".into(),
        Target::CrowdDensity => crate::population::crowd_status(),
        Target::TrafficDensity => crate::population::traffic_status(),
        Target::ColorFilter => crate::color_filter::status(),
        Target::PerfAlerts => larp_gpu::overlay::advisor::status(),
        Target::Estimate(EstimateOption::SunLayers) => String::new(),
        Target::Estimate(_) => larp_gpu::estimate::status(),
        Target::FirstPerson
        | Target::FirstPersonFov
        | Target::ThirdPersonFov
        | Target::ScreenEffect(_)
        | Target::FullReflections
        | Target::DrawScale
        | Target::PanelScale
        | Target::PanelOpacity
        | Target::PanelCorner
        | Target::F10Style
        | Target::HudPlacement
        | Target::Field { .. }
        | Target::OutputSize { .. } => String::new(),
    }
}

fn read_settings(path: &Path) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) if text.contains('\0') => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "settings.ini contains NUL bytes (expected UTF-8)",
        )),
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Flush a private sibling file, then check that the source has not changed
/// while writing. Never truncate a different writer's pending .ini.new file.
fn save(path: &Path, previous: Option<&str>, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let new = path.with_extension(format!("ini.{}.{id}.new", std::process::id()));
    let mut file = std::fs::File::create_new(&new)?;
    let result = (|| {
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        if read_settings(path)?.as_deref() != previous {
            return Err(std::io::Error::other("settings.ini changed while saving"));
        }
        std::fs::rename(&new, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(new);
    }
    result
}

/// A launcher edit or a temporary sharing violation at startup can make the
/// in-memory file stale. Apply only the F10 choice to the latest readable text.
fn save_choice(
    path: &Path,
    file: &mut file::File,
    def: &Setting,
    value: &str,
) -> std::io::Result<()> {
    let previous = read_settings(path)?;
    let mut pending = match &previous {
        Some(text) => file::File::parse(text),
        None => file::File::parse(&file.text()),
    };
    pending.set(def.key, value, def.page);
    save(path, previous.as_deref(), &pending.text())?;
    *file = pending;
    Ok(())
}

/// Offline translation needs the same screen effects as gameplay before
/// the first cache lookup. Do not create settings, initialize the F10 menu,
/// or apply unrelated options when preparing shaders.
pub fn prepare_screen_effects(path: &Path) {
    let text = read_settings(path).unwrap_or_else(|e| {
        tracing::warn!(error = ?e.kind(), "settings: could not read the screen effects for shader preparation, using defaults");
        None
    });
    let file = file::File::parse(text.as_deref().unwrap_or_default());
    for o in options(path, &file) {
        if matches!(o.def.target, Target::ScreenEffect(_)) {
            ours(o.def.target, o.written());
        }
    }
}

/// Select replacement shaders and the RenoDX UI variant before either shader cache opens.
/// Do not ask hdr::mode() here. It freezes the setting before load() supplies the INI value.
pub fn prepare_beer(path: &Path) {
    // An unreadable file is reported by [`load`] and [`prepare_screen_effects`].
    let text = read_settings(path).ok().flatten().unwrap_or_default();
    larp_gpu::rrraw::ask_beer(beer_in(&text));
    let hdr = std::env::var("LARP_HDR").or_else(|_| std::env::var("DARNER_HDR")).ok();
    larp_gpu::hdr::prepare_ui_blit(reno4_in(&text, hdr.as_deref()));
}

fn reno4_in(text: &str, override_value: Option<&str>) -> bool {
    if let Some(value) = override_value {
        return larp_gpu::hdr::parse_mode(value) == Some(larp_gpu::hdr::Mode::RenoDx);
    }
    let Some(def) = SETTINGS.iter().find(|s| s.target == Target::Hdr) else { return false };
    let mut active = false;
    for entry in file::File::parse(text).entries() {
        if entry.key == def.key && let Some(pick) = parse(def, entry.value) {
            active = pick.is_some_and(|i| def.choices[i].value == 2.0);
        }
    }
    active
}

/// The last valid `beer_rr` of a settings file's text.
fn beer_in(text: &str) -> bool {
    let Some(def) = SETTINGS.iter().find(|s| s.target == Target::BeerRr) else { return false };
    let mut on = false;
    for e in file::File::parse(text).entries() {
        if e.key == def.key
            && let Some(pick) = parse(def, e.value)
        {
            on = pick.is_some_and(|i| def.choices[i].value == 1.0);
        }
    }
    on
}

/// Reads the settings file at `path`, writing it with its defaults first
/// if there is none, and says in the log what it changes. Call before the
/// title runs.
pub fn load(path: PathBuf) {
    let text = match read_settings(&path) {
        Ok(Some(text)) => text,
        Ok(None) => {
            let text = file::default_text();
            match save(&path, None, &text) {
                Ok(()) => println!(
                    "settings       {} written with its defaults",
                    path.display()
                ),
                Err(e) => tracing::warn!(
                    "settings: {} not written ({e}), the defaults are used",
                    path.display()
                ),
            }
            text
        }
        Err(e) => {
            tracing::warn!(
                "settings: {} not read ({e}), the defaults are used",
                path.display()
            );
            String::new()
        }
    };
    let file = file::File::parse(&text);
    let opts = options(&path, &file);
    for o in &opts {
        ours(o.def.target, o.written());
        if o.def.key == "frame_rate" {
            larp_gpu::frame::configure_fps(o.written().map(|v| v.round() as u32));
            note_frame_cap(o.written());
        }
    }
    install(path, file, opts);
}

/// The last valid file choice wins, with environment overrides taking
/// precedence through `Opt::written` on both startup paths.
fn options(path: &Path, file: &file::File) -> Vec<Opt> {
    let mut opts: Vec<Opt> = SETTINGS
        .iter()
        .map(|def| Opt {
            def,
            wanted: None,
            running: None,
            queued: None,
            title: None,
            env: env(def),
        })
        .collect();
    for line in file.strays() {
        tracing::warn!(
            "settings: {} line {line}: not a `key = value` line, ignored",
            path.display()
        );
    }
    for e in file.entries() {
        let Some(o) = opts.iter_mut().find(|o| o.def.key == e.key) else {
            tracing::warn!(
                "settings: {} line {}: unknown key `{}`, ignored",
                path.display(),
                e.line,
                e.key
            );
            continue;
        };
        if o.def.at_launch() {
            // Not read from the file; `default` there asks for nothing.
            if !e.value.eq_ignore_ascii_case("default") {
                tracing::warn!(
                    "settings: {} line {}: {} is given at the launch ({}), not in this file; ignored",
                    path.display(),
                    e.line,
                    e.key,
                    o.def.env.unwrap_or_default()
                );
            }
            continue;
        }
        match parse(o.def, e.value) {
            Some(pick) => o.wanted = pick,
            None => tracing::warn!(
                "settings: {} line {}: `{}` is not a value of {} ({}), ignored",
                path.display(),
                e.line,
                e.value,
                e.key,
                file::values(o.def)
            ),
        }
    }
    for o in &mut opts {
        o.running = o.wanted;
    }
    opts
}

fn install(path: PathBuf, file: file::File, opts: Vec<Opt>) {
    let set: Vec<String> = opts
        .iter()
        .filter(|o| o.wanted.is_some())
        .map(|o| format!("{}={}", o.def.key, o.text(o.wanted)))
        .collect();
    let fixed: Vec<String> = opts
        .iter()
        .filter_map(|o| {
            o.env
                .as_ref()
                .map(|(t, _)| format!("{}={t} ({})", o.def.key, o.def.env.unwrap_or_default()))
        })
        .collect();
    println!(
        "settings       {}: {}{}",
        path.display(),
        if set.is_empty() {
            "every option at default (the title's own values)".to_owned()
        } else {
            format!(
                "{} of {} options set: {}",
                set.len(),
                opts.iter().filter(|o| !o.def.at_launch()).count(),
                set.join(", ")
            )
        },
        if fixed.is_empty() {
            String::new()
        } else {
            format!("; fixed by the environment: {}", fixed.join(", "))
        }
    );
    for o in opts.iter().filter(|o| matches!(o.def.target, Target::OutputSize { .. })) {
        let given = match &o.env {
            Some((_, v)) => format!("{} from {}", o.number(*v), o.def.env.unwrap_or_default()),
            None => "the title's own, its saved setting".to_owned(),
        };
        println!("resolution     the title's output size this run: {given}");
    }
    *state() = Some(State {
        path,
        file,
        opts,
        menu: menu::Menu::default(),
        manager: None,
        live: false,
        applied: false,
    });
}

/// The output size this run asks for (the environment's); `None` where the
/// title keeps its own saved one. Known from [`load`] on.
pub fn output_size() -> Option<(u32, u32)> {
    let guard = state();
    let s = guard.as_ref()?;
    let o = s.opts.iter().find(|o| matches!(o.def.target, Target::OutputSize { .. }))?;
    o.env.as_ref().map(|(_, v)| size_of(*v))
}

/// The title's own `async_compute_enabled` this run asks for (the file's value), `None` where
/// the file leaves the title's default (on). Known from [`load`] on; for `apps/larp`'s choice of
/// recording threads before the title runs.
pub fn title_async_compute() -> Option<bool> {
    let guard = state();
    let s = guard.as_ref()?;
    s.opts
        .iter()
        .find(|o| o.def.key == "async_compute_enabled")
        .and_then(Opt::written)
        .map(|v| v >= 0.5)
}

/// Whether this run keeps one of the title's screen effects (the variable's value, else the
/// file's at the start; kept at default and before the settings are loaded): for
/// `apps/larp`'s patch before the title runs.
pub fn screen_effect_kept(effect: ScreenEffect) -> bool {
    let guard = state();
    let Some(s) = guard.as_ref() else { return true };
    s.opts
        .iter()
        .find(|o| o.def.target == Target::ScreenEffect(effect))
        .and_then(Opt::written)
        .is_none_or(|v| v >= 0.5)
}

/// The least `tree_quality` or `imposter_quality` above every title default
/// (`high`; medium on the Series X, low on the Series S).
const TREES_ABOVE: f64 = 2.0;

/// Whether this run has the HUD and the menus at the edges of a picture wider than 16:9, and not in
/// its 16:9 middle: for `apps/larp`'s `wide_interface`, before the title runs.
pub fn hud_at_the_edges() -> bool {
    let guard = state();
    let at = |s: &State| s.opts.iter().find(|o| o.def.target == Target::HudPlacement).and_then(Opt::written);
    guard.as_ref().and_then(at) == Some(1.0)
}

/// Whether this run's settings ask for better trees than the title's own: for
/// `apps/larp`'s patch before the title runs, without which they vanish.
pub fn trees_asked() -> bool {
    let guard = state();
    guard.as_ref().is_some_and(|s| trees_above(&s.opts))
}

fn trees_above(opts: &[Opt]) -> bool {
    opts.iter()
        .filter(|o| matches!(o.def.key, "tree_quality" | "imposter_quality"))
        .any(|o| o.written().is_some_and(|v| v >= TREES_ABOVE))
}

/// Set once `apps/larp`'s tree patch is in: the settings may go above the
/// title's own quality.
static TREES_FIXED: AtomicBool = AtomicBool::new(false);

/// See [`trees_asked`].
pub fn trees_fixed() {
    TREES_FIXED.store(true, Ordering::Release);
}

/// Whether the title's settings manager is hooked, so the layer's settings
/// floors reach the title (the Beer RR title arm holds one).
pub fn is_hooked() -> bool {
    state().as_ref().is_some_and(|s| s.manager.is_some())
}

/// The title's settings manager is hooked: its apply always, its update's
/// condition if `live` (else every change waits for the next start).
pub fn hooked(manager: &'static SettingsManager, live: bool) {
    if let Some(s) = state().as_mut() {
        s.manager = Some(manager);
        s.live = live;
    }
    #[cfg(feature = "diagnostics")]
    if live {
        let _ = count::TABLE.set(manager);
        larp_gpu::on_report(count::report);
    }
}

/// Diagnostics: what the hooks of the manager's update and of its condition
/// saw since the last report, so a run's log says whether a change made in
/// the menu was given, held by a flag of the manager ([`asking`] gives
/// nothing while either is set), and committed by an update.
#[cfg(feature = "diagnostics")]
mod count {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    use larp_game::hooks::SettingsManager;

    /// The manager's offsets, read at every entry without the state's lock.
    pub(super) static TABLE: OnceLock<&'static SettingsManager> = OnceLock::new();
    /// Updates entered, and times the update's condition was asked.
    static CALLS: AtomicU64 = AtomicU64::new(0);
    static ASKED: AtomicU64 = AtomicU64::new(0);
    /// Of them, with the pending flag set and with the restart flag set at
    /// entry, whether or not a change of ours waited.
    static PENDING: AtomicU64 = AtomicU64::new(0);
    static RESTART: AtomicU64 = AtomicU64::new(0);
    /// Of them, with a change of ours waiting, and of those held by a flag.
    static WAITING: AtomicU64 = AtomicU64::new(0);
    static HELD: AtomicU64 = AtomicU64::new(0);
    /// Sets of ours given, and of those the title took as no change.
    static GIVEN: AtomicU64 = AtomicU64::new(0);
    static UNCHANGED: AtomicU64 = AtomicU64::new(0);

    /// At the update's entry.
    ///
    /// # Safety
    /// As [`super::updating`].
    pub(super) unsafe fn entered(manager: usize) {
        CALLS.fetch_add(1, Relaxed);
        let Some(m) = TABLE.get() else { return };
        // SAFETY: the manager's flag bytes (the caller; offsets of the table).
        let (pending, restart) = unsafe {
            (
                ((manager + m.pending_flag_at) as *const u8).read() != 0,
                ((manager + m.restart_flag_at) as *const u8).read() != 0,
            )
        };
        PENDING.fetch_add(u64::from(pending), Relaxed);
        RESTART.fetch_add(u64::from(restart), Relaxed);
    }

    pub(super) fn asked() {
        ASKED.fetch_add(1, Relaxed);
    }

    pub(super) fn waiting() {
        WAITING.fetch_add(1, Relaxed);
    }

    pub(super) fn held() {
        HELD.fetch_add(1, Relaxed);
    }

    pub(super) fn given(changed: bool) {
        GIVEN.fetch_add(1, Relaxed);
        UNCHANGED.fetch_add(u64::from(!changed), Relaxed);
    }

    /// The report's line: when the update ran or a change of ours waits.
    pub(super) fn report() {
        let take = |c: &AtomicU64| c.swap(0, Relaxed);
        let (calls, asked) = (take(&CALLS), take(&ASKED));
        let (pending, restart) = (take(&PENDING), take(&RESTART));
        let (waiting, held) = (take(&WAITING), take(&HELD));
        let (given, unchanged) = (take(&GIVEN), take(&UNCHANGED));
        let queued = super::QUEUED.load(Relaxed);
        if calls == 0 && given == 0 && !queued {
            return;
        }
        tracing::debug!(
            "settings manager's update since the last report: {calls} calls, at entry the pending flag set in \
             {pending} and the restart flag in {restart}; its condition asked {asked} times, {waiting} with a \
             change of ours waiting, {held} of them held by a flag; {given} sets given ({unchanged} taken as no \
             change); a change of ours waiting now: {}",
            if queued { "yes" } else { "no" }
        );
    }
}

/// Reads a field of a settings block.
///
/// # Safety
/// `block` must be a settings block of [`BLOCK_SIZE`] bytes.
unsafe fn read(block: *const u8, at: usize, kind: Kind) -> f64 {
    // SAFETY: inside the block, by the caller and the table.
    unsafe {
        let p = block.add(at);
        match kind {
            Kind::Bool => f64::from(p.read()),
            Kind::U32 => f64::from(p.cast::<u32>().read_unaligned()),
            Kind::I32 => f64::from(p.cast::<i32>().read_unaligned()),
            Kind::F32 => f64::from(p.cast::<f32>().read_unaligned()),
        }
    }
}

/// Writes a field of a settings block.
///
/// # Safety
/// As [`read`], and the block writable.
unsafe fn write(block: *mut u8, at: usize, kind: Kind, v: f64) {
    // SAFETY: inside the block, by the caller and the table.
    unsafe {
        let p = block.add(at);
        match kind {
            Kind::Bool => p.write(u8::from(v != 0.0)),
            Kind::U32 => p.cast::<u32>().write_unaligned(v as u32),
            Kind::I32 => p.cast::<i32>().write_unaligned(v as i32),
            Kind::F32 => p.cast::<f32>().write_unaligned(v as f32),
        }
    }
}

/// The value an option has in a settings block; `None` for one of the
/// layer's own options.
///
/// # Safety
/// As [`read`].
unsafe fn get(block: *const u8, target: Target) -> Option<f64> {
    // SAFETY: the caller's block; the offsets lie inside it (the table).
    unsafe {
        match target {
            Target::Field { at, kind } => Some(read(block, at, kind)),
            Target::OutputSize { width_at, height_at } => Some(size(
                read(block, width_at, Kind::U32) as u32,
                read(block, height_at, Kind::U32) as u32,
            )),
            Target::UpscalerScale
            | Target::FsrVersion
            | Target::Reflex
            | Target::FrameWarp
            | Target::FrameWarpReach
            | Target::Upscaler
            | Target::Sharpening
            | Target::Sharpener
            | Target::RayReconstruction
            | Target::BeerRr
            | Target::NeuralRendering
            | Target::NeuralRenderingScale
            | Target::NrLevel(_)
            | Target::NrPreset
            | Target::NrStyle
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::TextureDetail
            | Target::FullReflections
            | Target::FirstPerson
            | Target::FirstPersonFov
            | Target::ThirdPersonFov
            | Target::ScreenEffect(_)
            | Target::DisplayMode
            | Target::Hdr
            | Target::HdrPaperWhite
            | Target::HdrUiNits
            | Target::Reno4(_)
            | Target::DrawScale
            | Target::CrowdDensity
            | Target::TrafficDensity
            | Target::ColorFilter
            | Target::PanelScale
            | Target::PanelOpacity
            | Target::PanelCorner
            | Target::HudPlacement
            | Target::RainFix
            | Target::PerfAlerts
            | Target::F10Style
            | Target::Estimate(_) => None,
        }
    }
}

/// Puts an option's value into a settings block; nothing for one of the
/// layer's own options.
///
/// # Safety
/// As [`write`].
unsafe fn put(block: *mut u8, target: Target, v: f64) {
    // SAFETY: the caller's block; the offsets lie inside it (the table).
    unsafe {
        match target {
            Target::Field { at, kind } => write(block, at, kind, v),
            Target::OutputSize { width_at, height_at } => {
                let (w, h) = size_of(v);
                write(block, width_at, Kind::U32, f64::from(w));
                write(block, height_at, Kind::U32, f64::from(h));
            }
            Target::UpscalerScale
            | Target::FsrVersion
            | Target::Reflex
            | Target::FrameWarp
            | Target::FrameWarpReach
            | Target::Upscaler
            | Target::Sharpening
            | Target::Sharpener
            | Target::RayReconstruction
            | Target::BeerRr
            | Target::NeuralRendering
            | Target::NeuralRenderingScale
            | Target::NrLevel(_)
            | Target::NrPreset
            | Target::NrStyle
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::TextureDetail
            | Target::FullReflections
            | Target::FirstPerson
            | Target::FirstPersonFov
            | Target::ThirdPersonFov
            | Target::ScreenEffect(_)
            | Target::DisplayMode
            | Target::Hdr
            | Target::HdrPaperWhite
            | Target::HdrUiNits
            | Target::Reno4(_)
            | Target::DrawScale
            | Target::CrowdDensity
            | Target::TrafficDensity
            | Target::ColorFilter
            | Target::PanelScale
            | Target::PanelOpacity
            | Target::PanelCorner
            | Target::HudPlacement
            | Target::RainFix
            | Target::PerfAlerts
            | Target::F10Style
            | Target::Estimate(_) => {}
        }
    }
}

fn is_draw_scale_controlled(key: &str) -> bool {
    matches!(key, "lod_scale" | "grass_lod" | "small_cull_threshold")
}

/// Tequila's default draw distance scale (`1.0` = `100%`, the title's own distances,
/// matching VODKA v0.7.7, LMB v0.6.3, and Tequila 0.2). Users and presets can still
/// raise it to `125%` or `150%` explicitly via `settings.ini`, F10, or `LARP_DRAW_SCALE`.
const DEFAULT_DRAW_SCALE: f64 = 1.0;

fn draw_scale_value(opts: &[Opt]) -> Option<f64> {
    opts.iter()
        .find(|o| o.def.target == Target::DrawScale)
        .and_then(Opt::written)
        .filter(|&s| (s - DEFAULT_DRAW_SCALE).abs() > 1e-4)
}

// Visual safety clamps adapted from larp-more-better v0.6.3 (GPL-3.0-or-later).

fn gi_ultra_allowed(opt_in: Option<&str>) -> bool {
    opt_in.is_some_and(|v| v.trim() == "1")
}

/// Holds `global_illumination_quality` Ultra at High unless `LARP_RT_GI_ULTRA=1`
/// is explicitly set (prevents outdoor white fog at Ultra GI).
fn clamp_gi_ultra(
    written: Option<f64>,
    title: Option<f64>,
    gi_ultra_free: bool,
) -> Option<f64> {
    if !gi_ultra_free && written.or(title).is_some_and(|v| v >= 3.0) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            println!("settings       global_illumination_quality Ultra held at High: above it outdoor white fog appears (LARP_RT_GI_ULTRA=1 overrides)");
        });
        return Some(2.0);
    }
    written
}

fn env_flag_on(raw: Option<&str>) -> bool {
    raw.map(str::trim).is_some_and(|v| {
        v == "1"
            || v.eq_ignore_ascii_case("true")
            || v.eq_ignore_ascii_case("on")
            || v.eq_ignore_ascii_case("yes")
    })
}

fn env_flag_off(raw: Option<&str>) -> bool {
    raw.map(str::trim).is_some_and(|v| {
        v == "0"
            || v.eq_ignore_ascii_case("false")
            || v.eq_ignore_ascii_case("off")
            || v.eq_ignore_ascii_case("no")
    })
}

/// Opt-in clamp for `directional_shadow_quality`: default passes through;
/// `LARP_SUN_SHADOWS_MEDIUM=1` (or legacy `LARP_SUN_SHADOWS_ABOVE_MEDIUM=0`) holds at Medium.
fn sun_shadows_clamped(hold_medium: Option<&str>, above_medium: Option<&str>) -> bool {
    env_flag_on(hold_medium) || env_flag_off(above_medium)
}

/// Opt-in clamp for `shadow_soft_shadows`: default passes through;
/// `LARP_SOFT_SHADOWS_LOW=1` (or legacy `LARP_SOFT_SHADOWS_ABOVE_LOW=0`) holds at Low.
fn soft_shadows_clamped(hold_low: Option<&str>, above_low: Option<&str>) -> bool {
    env_flag_on(hold_low) || env_flag_off(above_low)
}

/// Safety clamps preventing broken retail Ultra / `[untested]` settings from corrupting visuals
/// (vanishing trees, magenta face noise, white GI fog,
/// screen-space shadow clipping, VRS 2x2 shadow blockiness, flickering tessellated trees,
/// misaligned unclamped volumetric raymarch under DLSS), plus opt-in shadow clamps
/// (`LARP_SOFT_SHADOWS_LOW=1`, `LARP_SUN_SHADOWS_MEDIUM=1`).
#[allow(clippy::too_many_arguments)]
fn clamp_ultra_setting(
    key: &str,
    written: Option<f64>,
    title: Option<f64>,
    sun_shadows_clamp: bool,
    soft_shadows_clamp: bool,
    trees_free: bool,
    thin_free: bool,
    gi_ultra_free: bool,
) -> Option<f64> {
    if sun_shadows_clamp && key == "directional_shadow_quality" && written.or(title).is_some_and(|v| v > 1.0) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            println!("settings       directional_shadow_quality held at Medium (LARP_SUN_SHADOWS_MEDIUM=1 / LARP_SUN_SHADOWS_ABOVE_MEDIUM=0)");
        });
        return Some(1.0);
    }
    if key == "global_illumination_quality" {
        return clamp_gi_ultra(written, title, gi_ultra_free);
    }
    if soft_shadows_clamp && key == "shadow_soft_shadows" && written.or(title).is_some_and(|v| v > 0.0) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            println!("settings       shadow_soft_shadows held at Low (LARP_SOFT_SHADOWS_LOW=1 / LARP_SOFT_SHADOWS_ABOVE_LOW=0)");
        });
        return Some(0.0);
    }
    if !trees_free
        && matches!(key, "tree_quality" | "imposter_quality")
        && let (Some(w), Some(t)) = (written, title)
        && w > t
    {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            println!("settings       {key} held at the title's own ({t}) until the next start: trees vanish above it without the patch made there (LARP_TREES_ABOVE_RETAIL=1 lets it run)");
        });
        return Some(t);
    }
    if !thin_free
        && key == "alpha_transmission"
        && let (Some(w), Some(t)) = (written, title)
        && w > t
    {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            println!("settings       alpha_transmission held at the title's own ({t}): faces fill with coloured noise above it (LARP_THIN_LIGHT_ABOVE_RETAIL=1 lets it run)");
        });
        return Some(t);
    }
    written
}

/// Guards `[untested]` graphics switches that cause shadow clipping, tree flicker,
/// coarse 2x2 VRS shading blocks, or broken interior volumetric occlusion under DLSS,
/// even when carried over from an older `settings.ini` or preset.
fn clamp_buggy_untested(
    key: &str,
    written: Option<f64>,
    title: Option<f64>,
    sss_free: bool,
    vrs_free: bool,
    tree_tess_free: bool,
    vol_unclamped_free: bool,
) -> Option<f64> {
    if !sss_free
        && key == "directional_screen_space_shadow_quality"
        && written.or(title).is_some_and(|v| v > 0.0)
    {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            println!(
                "settings       directional_screen_space_shadow_quality held at 0: above it shadows clip on cars, peds and edges (LARP_SSS_ABOVE_OFF=1 overrides)"
            );
        });
        return Some(0.0);
    }
    if !vrs_free && key == "vrs_enabled" && written.or(title).is_some_and(|v| v > 0.0) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            println!(
                "settings       vrs_enabled held at off: coarse 2x2 shading destabilizes shadow edges and reflections (LARP_VRS_ALLOW=1 overrides)"
            );
        });
        return Some(0.0);
    }
    if !tree_tess_free
        && key == "tree_tessellation_enabled"
        && (written.is_none() || written.or(title).is_some_and(|v| v > 0.0))
    {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            println!(
                "settings       tree_tessellation_enabled held at off: can cause flickering trees (LARP_TREE_TESSELLATION_ALLOW=1 overrides)"
            );
        });
        return Some(0.0);
    }
    if !vol_unclamped_free
        && key == "volumetrics_raymarch_resolution_unclamped"
        && written.or(title).is_some_and(|v| v > 0.0)
    {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            println!(
                "settings       volumetrics_raymarch_resolution_unclamped held at off: keeps volumetric occlusion aligned under DLSS (LARP_VOLUMETRICS_UNCLAMPED_ALLOW=1 overrides)"
            );
        });
        return Some(0.0);
    }
    written
}

/// Beer RR: raw reflections run only at Ultra, so an armed boot holds the
/// reflection quality there. Adapted from larp-more-better v0.8.1 (Beer, GPL-3.0-or-later).
fn raw_reflections_held(key: &str, armed: bool) -> bool {
    armed && key == "reflection_quality"
}

/// The title's own sharpness of textures by hand is left out where our upscalers work
/// (`left_out`, `larp_gpu::dlss::leaves_out_mip_bias`); a value the player gave stays.
fn title_mip_bias_left_out(key: &str, written: Option<f64>, title: Option<f64>, left_out: impl Fn() -> bool) -> bool {
    key == "manual_mip_bias" && written.is_none() && title.is_some_and(|t| t < 0.0) && left_out()
}

/// Dynamic floor (`2..=3`) for `lens_flares_screen_res_div_exponent` so BrightPass stays `<= 270px` tall
/// at >1080p or with external upscalers (prevents oversized night starbursts without crushing flares to 135px
/// at 1080p/4K with DLSS; Issue #129 by wbkepler, adapted from larp-more-better ce391be/fb6174f/9fc9098
/// and neon-flamingo 534a9de/55dab14).
fn lens_flares_min_div((out_w, out_h): (u32, u32), external_upscaler: bool) -> u32 {
    let (pw, ph) = if external_upscaler { (out_w, out_h) } else { (out_w * 2 / 3, out_h * 2 / 3) };
    let mut div = 2u32;
    while div < 3 && (ph >> div) > 270 {
        div += 1;
    }
    while div > 2 && (pw.max(ph) >> div) < 128 {
        div -= 1;
    }
    div
}

fn clamp_lens_flares(
    key: &str,
    written: Option<f64>,
    title: Option<f64>,
    output: Option<(u32, u32)>,
    external_upscaler: bool,
    allow_above_retail: bool,
) -> Option<f64> {
    if key != "lens_flares_screen_res_div_exponent" || allow_above_retail {
        return written;
    }
    let Some(size) = output else { return written };
    let Some(want) = written.or(title) else { return written };
    let floor = f64::from(lens_flares_min_div(size, external_upscaler));
    if want < floor {
        Some(floor)
    } else {
        written
    }
}

fn run_output_size() -> Option<(u32, u32)> {
    let guard = RUN_OUTPUT.lock().unwrap_or_else(|e| e.into_inner());
    (guard.size.0 > 0 && guard.size.1 > 0).then_some(guard.size)
}

fn floor(key: &str, written: Option<f64>, title: Option<f64>) -> Option<f64> {
    if title_mip_bias_left_out(key, written, title, larp_gpu::dlss::leaves_out_mip_bias) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::info!(title, "settings: manual_mip_bias held at 0 under our upscalers (LARP_TITLE_MIP_BIAS=1 keeps the title's)")
        });
        return Some(0.0);
    }
    if key == "lens_flares_screen_res_div_exponent" {
        static LENS_FLARES_FREE: OnceLock<bool> = OnceLock::new();
        let allow = *LENS_FLARES_FREE
            .get_or_init(|| std::env::var("LARP_LENS_FLARES_ABOVE_RETAIL").is_ok_and(|v| v.trim() == "1"));
        let output = run_output_size();
        let res = clamp_lens_flares(key, written, title, output, larp_gpu::dlss::external_requested(), allow);
        if res != written && let Some((w, h)) = output {
            static SAID: std::sync::Once = std::sync::Once::new();
            let want = written.or(title).unwrap_or_default();
            let clamped = res.unwrap_or_default();
            SAID.call_once(|| {
                tracing::info!(
                    floor = clamped,
                    want,
                    width = w,
                    height = h,
                    "settings: lens_flares_screen_res_div_exponent held at {clamped} (from {want}) for {w}x{h} (LARP_LENS_FLARES_ABOVE_RETAIL=1 lets it run)"
                );
            });
        }
        return res;
    }
    if let Some(step) = tex_upgrades::floor(key, written, title) {
        return Some(step);
    }
    if raw_reflections_held(key, crate::rrtitle::armed()) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::info!("settings: reflection_quality held at Ultra: Beer RR raw reflections run only at that level"));
        return Some(3.0);
    }
    static SUN_SHADOWS_CLAMP: OnceLock<bool> = OnceLock::new();
    static SOFT_SHADOWS_CLAMP: OnceLock<bool> = OnceLock::new();
    static TREES_FREE: OnceLock<bool> = OnceLock::new();
    static THIN_FREE: OnceLock<bool> = OnceLock::new();
    static GI_ULTRA_FREE: OnceLock<bool> = OnceLock::new();
    static SSS_FREE: OnceLock<bool> = OnceLock::new();
    static VRS_FREE: OnceLock<bool> = OnceLock::new();
    static TREE_TESS_FREE: OnceLock<bool> = OnceLock::new();
    static VOL_UNCLAMPED_FREE: OnceLock<bool> = OnceLock::new();
    let sun_shadows_clamp = *SUN_SHADOWS_CLAMP.get_or_init(|| {
        sun_shadows_clamped(
            std::env::var("LARP_SUN_SHADOWS_MEDIUM").ok().as_deref(),
            std::env::var("LARP_SUN_SHADOWS_ABOVE_MEDIUM").ok().as_deref(),
        )
    });
    let soft_shadows_clamp = *SOFT_SHADOWS_CLAMP.get_or_init(|| {
        soft_shadows_clamped(
            std::env::var("LARP_SOFT_SHADOWS_LOW").ok().as_deref(),
            std::env::var("LARP_SOFT_SHADOWS_ABOVE_LOW").ok().as_deref(),
        )
    });
    let trees_free = TREES_FIXED.load(Ordering::Acquire)
        || *TREES_FREE.get_or_init(|| std::env::var("LARP_TREES_ABOVE_RETAIL").is_ok_and(|v| v.trim() == "1"));
    let thin_free = *THIN_FREE.get_or_init(|| std::env::var("LARP_THIN_LIGHT_ABOVE_RETAIL").is_ok_and(|v| v.trim() == "1"));
    let gi_ultra_free = *GI_ULTRA_FREE.get_or_init(|| gi_ultra_allowed(std::env::var("LARP_RT_GI_ULTRA").ok().as_deref()));
    let sss_free = *SSS_FREE.get_or_init(|| env_flag_on(std::env::var("LARP_SSS_ABOVE_OFF").ok().as_deref()));
    let vrs_free = *VRS_FREE.get_or_init(|| env_flag_on(std::env::var("LARP_VRS_ALLOW").ok().as_deref()));
    let tree_tess_free = *TREE_TESS_FREE.get_or_init(|| env_flag_on(std::env::var("LARP_TREE_TESSELLATION_ALLOW").ok().as_deref()));
    let vol_unclamped_free = *VOL_UNCLAMPED_FREE.get_or_init(|| env_flag_on(std::env::var("LARP_VOLUMETRICS_UNCLAMPED_ALLOW").ok().as_deref()));
    let clamped = clamp_buggy_untested(
        key,
        written,
        title,
        sss_free,
        vrs_free,
        tree_tess_free,
        vol_unclamped_free,
    );
    clamp_ultra_setting(
        key,
        clamped,
        title,
        sun_shadows_clamp,
        soft_shadows_clamp,
        trees_free,
        thin_free,
        gi_ultra_free,
    )
}

/// Forces the title's `async_compute_enabled` settings field (`+0x4f0`) to off
/// whenever `subrender` expands recording workers past 5 and patches
/// `g_rdev_async_compute_enabled_q = 0`. Keeps both switches synchronized so
/// the title cannot re-enable async-compute contexts on top of >5 workers and
/// overflow its 12 context slots (which drops RT BLAS instances).
static FORCE_ASYNC_COMPUTE_OFF: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Called by `apps/larp::subrender` after it expands recording workers past 5
/// and patches the title's internal async-compute switch off.
pub fn force_async_compute_off() {
    FORCE_ASYNC_COMPUTE_OFF.store(true, Ordering::Release);
}

fn effective_block_value_with(
    key: &str,
    explicit: Option<f64>,
    title: Option<f64>,
    force_async_off: bool,
) -> Option<f64> {
    if key == "async_compute_enabled" && force_async_off {
        return Some(0.0);
    }
    floor(key, explicit, title)
}

fn effective_block_value(key: &str, explicit: Option<f64>, title: Option<f64>) -> Option<f64> {
    effective_block_value_with(
        key,
        explicit,
        title,
        FORCE_ASYNC_COMPUTE_OFF.load(Ordering::Acquire),
    )
}

/// The address of the title's world level of detail scale
/// (`larp_game::hooks::Hooks::lod_scale`; 0: not known), and the scale it is
/// held at, as an `f32`'s bits (0: the title's own, left alone).
static LOD_SCALE_AT: AtomicUsize = AtomicUsize::new(0);
static LOD_SCALE: AtomicU32 = AtomicU32::new(0);
/// The scale we last put there, and the title's own it stands for (`f32` bits; 0: none).
static LOD_SCALE_PUT: AtomicU32 = AtomicU32::new(0);
static LOD_SCALE_OWN: AtomicU32 = AtomicU32::new(0);

/// The title's world level of detail scale is at `at`, a mapped `f32` of its
/// image: [`hold_lod_scale`] may write it.
pub fn lod_scale_at(at: usize) {
    LOD_SCALE_AT.store(at, Ordering::Release);
}

/// `base` by the draw distance `scale`, as [`apply_draw_scale`] has it. Not under half: with less, the title leaves out
/// parts of buildings, the sides of roads and cars near the player. (VODKA 0.9.2's floor, GPL-3.0-or-later; `lod_scale`
/// written by itself still goes lower.)
fn scaled_lod(base: f64, scale: f64) -> f64 {
    if base > 0.0 { (base * scale).clamp(base.min(0.5), 4.0) } else { base }
}

/// The object detail distance our settings ask for: `lod_scale` where it is
/// written, else the title's by the draw distance. `None`: the title's own.
fn lod_scale_wanted(opts: &[Opt], draw_scale: Option<f64>) -> Option<f64> {
    let o = opts.iter().find(|o| o.def.key == "lod_scale")?;
    o.written().or_else(|| Some(scaled_lod(o.title.filter(|&t| t > 0.0)?, draw_scale?)))
}

/// What stands in the title's scale: `now` there, ours `put` last, the title's own `own` it
/// stands for and `want` asked for (`f32` bits; 0: none). The scale to write, and the title's
/// own from here on: ours over the title's, and the title's own once nothing is asked any more.
fn lod_scale_step(want: u32, now: u32, put: u32, own: u32) -> (Option<u32>, u32) {
    let own = if now != 0 && now != put { now } else { own };
    if want != 0 {
        ((now != want).then_some(want), own)
    } else {
        ((put != 0 && now == put && own != 0 && own != now).then_some(own), own)
    }
}

/// Puts our object detail distance back where the title has put its own over
/// it: its settings block alone does not keep it (`Hooks::lod_scale`), and up to
/// 0.6 test 1 the draw distance moved the grass and nothing else. Every frame,
/// before the title divides its distances by it. Held as larp-more-better v0.8.1
/// does (GPL-3.0-or-later).
fn hold_lod_scale() {
    let want = LOD_SCALE.load(Ordering::Relaxed);
    let put = LOD_SCALE_PUT.load(Ordering::Relaxed);
    let at = LOD_SCALE_AT.load(Ordering::Acquire);
    if (want == 0 && put == 0) || at == 0 {
        return;
    }
    let at = at as *mut u32;
    // SAFETY: the title's own aligned `f32` ([`lod_scale_at`]), which it reads and
    // writes whole.
    let now = unsafe { at.read_volatile() };
    let (write, own) = lod_scale_step(want, now, put, LOD_SCALE_OWN.load(Ordering::Relaxed));
    LOD_SCALE_OWN.store(own, Ordering::Relaxed);
    if let Some(back) = write {
        // SAFETY: as above.
        unsafe { at.write_volatile(back) };
        static SAID: AtomicU32 = AtomicU32::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
            tracing::info!(
                scale = f32::from_bits(back),
                was = f32::from_bits(now),
                "settings: the object detail distance is put back over what stood there"
            );
        }
    }
    LOD_SCALE_PUT.store(want, Ordering::Relaxed);
}

/// Scales un-overridden draw-distance fields (`lod_scale`, `grass_lod`,
/// and inverse `small_cull_threshold` for `< 1.0`) from their captured base `o.title`,
/// or restores `o.title` when `scale` is `None`.
///
/// # Safety
/// `block` must be a writable settings block of [`BLOCK_SIZE`] bytes.
unsafe fn apply_draw_scale(block: *mut u8, opts: &[Opt], scale: Option<f64>) {
    for o in opts {
        if !is_draw_scale_controlled(o.def.key) || o.written().is_some() {
            continue;
        }
        let Some(base) = o.title else {
            continue;
        };
        let val = match scale {
            None => base,
            Some(s) => match o.def.key {
                "lod_scale" => scaled_lod(base, s),
                "grass_lod" => {
                    if base > 0.0 {
                        (base * s).clamp(0.10, 4.0)
                    } else {
                        base
                    }
                }
                "small_cull_threshold" => {
                    if s < 1.0 {
                        if base > 0.0 {
                            (base / s).min(4.0)
                        } else {
                            ((1.0 - s) * 2.5).clamp(0.0, 4.0)
                        }
                    } else {
                        base
                    }
                }
                _ => base,
            },
        };
        // SAFETY: `o.def.target` is a valid `Target::Field` within `BLOCK_SIZE` bytes of `block`.
        unsafe { put(block, o.def.target, val) };
    }
}

/// At the entry of `frame_settings_mgr_apply(manager, block, flag)`: our
/// values into `block`, which the title is about to make current; the
/// title's own values read from it first where ours are not in it.
///
/// # Safety
/// `block` must be the title's settings block, [`BLOCK_SIZE`] bytes,
/// writable, and not read by another thread meanwhile.
pub unsafe fn applying(block: *mut u8) {
    // Vibration & Haptics Strength, confirmed at all 11 positions in
    // 1.0.2.1. The title copies this u32 at +0x1d708fe. Observe it even
    // when no launcher settings override is active.
    // SAFETY: block is BLOCK_SIZE bytes and contains this field at +0x230.
    let strength = unsafe { block.add(0x230).cast::<u32>().read_unaligned() };
    crate::modules::gameinput::set_feedback_strength(strength);
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let first = !s.applied;
    s.applied = true;
    let draw_scale = draw_scale_value(&s.opts);
    let mut ours = Vec::new();
    // Apply OutputSize and settle RUN_OUTPUT before evaluating options so resolution-aware floors (e.g. lens flares) see it on pass 1.
    for o in &mut s.opts {
        if !matches!(o.def.target, Target::OutputSize { .. }) {
            continue;
        }
        // SAFETY: the caller's block.
        let Some(was) = (unsafe { get(block, o.def.target) }) else {
            continue;
        };
        let explicit = o.written();
        if first || o.title.is_none() || explicit.is_none() {
            o.title = Some(was);
        }
        if let Some(v) = explicit {
            // SAFETY: as above, and writable (the caller).
            unsafe { put(block, o.def.target, v) };
            if first {
                ours.push(format!(
                    "{} {} (the title's {})",
                    o.def.key,
                    o.number(v),
                    o.number(was)
                ));
            }
        }
    }
    // SAFETY: the caller's block, writable.
    unsafe { ui_layout(block, first) };
    for o in &mut s.opts {
        if matches!(o.def.target, Target::OutputSize { .. }) {
            continue;
        }
        // SAFETY: the caller's block.
        let Some(was) = (unsafe { get(block, o.def.target) }) else {
            continue;
        };
        // Never remember the one-frame refresh as the title's default.
        // A genuine change by the title still wins, including during the step.
        let was = if o.def.key == "hdr_black_level" {
            let step = HDR_STEP.load(Ordering::Acquire);
            hdr_title_level(was, step, STEP_FROM.load(Ordering::Relaxed))
        } else {
            was
        };
        // A step of ours found back is not the title's own cap: that one goes back in.
        let own = o.title.filter(|_| tex_upgrades::ours(o.def.key, was, o.title));
        let was = own.unwrap_or(was);
        let explicit = o.written();
        let update_title = first
            || o.title.is_none()
            || (explicit.is_none()
                && !(draw_scale.is_some() && is_draw_scale_controlled(o.def.key))
                && effective_block_value(o.def.key, None, o.title).is_none());
        if update_title {
            o.title = Some(was);
        }
        if let Some(v) = effective_block_value(o.def.key, explicit, o.title).or(own) {
            // SAFETY: as above, and writable (the caller).
            unsafe { put(block, o.def.target, v) };
            if first {
                ours.push(format!(
                    "{} {} (the title's {})",
                    o.def.key,
                    o.number(v),
                    o.number(was)
                ));
            }
            if o.def.env == Some("LARP_FRAME_RATE") && o.env.is_some() && was != v {
                println!(
                    "frame rate     the title's settings held a cap of {was} frames a second: made {v} (LARP_FRAME_RATE)"
                );
            }
        }
    }
    if let Some(o) = s.opts.iter().find(|o| o.def.key == "frame_rate") {
        note_frame_cap(o.written().or(o.title));
    }
    if first && std::env::var_os("LARP_TITLE_SETTINGS").is_some_and(|v| v == "1") {
        let title: Vec<_> =
            s.opts.iter().filter_map(|o| Some(format!("{} {}", o.def.key, o.number(o.title?)))).collect();
        println!("settings       the title's own values: {}", title.join(", "));
    }
    let lod_scale = lod_scale_wanted(&s.opts, draw_scale).map_or(0, |v| (v as f32).to_bits());
    LOD_SCALE.store(lod_scale, Ordering::Relaxed);
    if let Some(scale) = draw_scale {
        // SAFETY: `block` is writable (`BLOCK_SIZE` bytes) per caller contract.
        unsafe { apply_draw_scale(block, &s.opts, Some(scale)) };
        if first {
            ours.push(format!("draw_scale {}%", (scale * 100.0).round() as u32));
        }
    }
    if HDR_STEP.load(Ordering::Acquire) == STEP_GIVEN {
        if let Some(at) = black_level_at() {
            // SAFETY: the caller's block, writable; a field of the table.
            let level = unsafe { read(block, at, Kind::U32) as u32 };
            let from = STEP_FROM.load(Ordering::Relaxed);
            if let Some(to) = keep_hdr_step(level, from) {
                // The apply of our step: our own black level, if set, would undo it.
                // SAFETY: the caller's block, writable; a field of the table.
                unsafe { write(block, at, Kind::U32, f64::from(to)) };
                HDR_STEP.store(STEP_BACK, Ordering::Release);
            } else {
                HDR_STEP.store(STEP_DONE, Ordering::Release);
                println!(
                    "settings       HDR refresh left the title's changed black level ({level}) alone"
                );
            }
        } else {
            HDR_STEP.store(STEP_DONE, Ordering::Release);
        }
    }
    if first {
        println!(
            "settings       the title's first settings apply: {}",
            if ours.is_empty() {
                "nothing of ours in it".to_owned()
            } else {
                format!("ours put in: {}", ours.join(", "))
            }
        );
    }
}

/// The output this run's first settings apply made current.
struct RunOutput {
    /// The size the title makes its targets at, once (`(0, 0)` before it).
    size: (u32, u32),
    /// Whether that is the listed size put in place of one the title does
    /// not list ([`settle_output`]): kept so at every apply.
    fell_back: bool,
}

static RUN_OUTPUT: std::sync::Mutex<RunOutput> = std::sync::Mutex::new(RunOutput {
    size: (0, 0),
    fell_back: false,
});

/// The run's output size in `block` (its width and height at `at`): read at
/// the first apply into `run`. A size the title does not list (16:10: asked
/// for, or saved from a run that had `larp-ultrawide`'s any-resolution
/// patches) without such patches in (`patched`, asked then: none asked
/// for, or they declined) would leave the title on one of its own modes
/// while the budget was sized for this one, so the listed size inside it
/// takes its place; the budget follows (`ON_OUTPUT`). That stays so at every
/// later apply, which would otherwise put the environment's size back
/// (`applying`) for the next frame reset to build its targets at.
///
/// # Safety
/// `block` must be a writable settings block of [`BLOCK_SIZE`] bytes.
unsafe fn settle_output(
    block: *mut u8,
    (width_at, height_at): (usize, usize),
    first: bool,
    run: &mut RunOutput,
    patched: impl FnOnce() -> bool,
) {
    // SAFETY: inside the block (the table), by the caller.
    unsafe {
        if first {
            run.size = (
                read(block, width_at, Kind::U32) as u32,
                read(block, height_at, Kind::U32) as u32,
            );
            let (w, h) = run.size;
            if w != 0 && h != 0 && !larp_game::settings::title_lists(w, h) && !patched() {
                let (lw, lh) = listed_within(w, h);
                println!(
                    "ui layout      output {w}x{h} is not one of the title's sizes and no any-resolution patches are in (see the uw: lines): {lw}x{lh}"
                );
                run.size = (lw, lh);
                run.fell_back = true;
            }
        }
        if run.fell_back {
            write(block, width_at, Kind::U32, f64::from(run.size.0));
            write(block, height_at, Kind::U32, f64::from(run.size.1));
        }
    }
}

/// Called once with the run's output size at the first settings apply,
/// before the title makes its back buffers ([`on_output`]).
static ON_OUTPUT: std::sync::OnceLock<Box<dyn Fn(u32, u32) + Send + Sync>> = std::sync::OnceLock::new();

/// `f` is called once with the run's output size, at the title's first
/// settings apply: the size whichever way it was chosen (the environment,
/// or the title's own saved one), for what must be sized from it
/// before the title makes its back buffers (`apps/larp` hooks'
/// `backbuffer_budget`).
pub fn on_output(f: impl Fn(u32, u32) + Send + Sync + 'static) {
    let _ = ON_OUTPUT.set(Box::new(f));
}

/// Whether `larp-ultrawide`'s any-resolution patches are in the title this
/// run (`apps/larp` mods, before the title starts, give the question;
/// [`ui_layout`] asks it once, at the first settings apply): only then does
/// the title take an output size it does not list.
static ANY_SIZE: std::sync::OnceLock<Box<dyn Fn() -> bool + Send + Sync>> =
    std::sync::OnceLock::new();

/// Gives [`ANY_SIZE`]'s question: `patched` answers whether the
/// any-resolution patches are in, and from then on that they stay as they
/// are (`larp_ultrawide::settle`).
pub fn any_size_patches(patched: impl Fn() -> bool + Send + Sync + 'static) {
    let _ = ANY_SIZE.set(Box::new(patched));
}

fn any_size() -> bool {
    ANY_SIZE.get().is_some_and(|patched| patched())
}

type Dimensions = (u32, u32);
static MAP_PLANE: std::sync::OnceLock<(Dimensions, Dimensions)> = std::sync::OnceLock::new();

/// The plane used by the matching hosted map hooks. Keep the normal 4K
/// layout if the patches do not settle or the requested output falls back.
pub fn register_map_plane(output: Dimensions, plane: Dimensions) {
    let _ = MAP_PLANE.set((output, plane));
}

fn overlay_size(run: Dimensions, request: Option<(Dimensions, Dimensions)>, patched: impl FnOnce() -> bool) -> Dimensions {
    if let Some((output, plane)) = request
        && output == run && patched()
    {
        return plane;
    }
    (3840, 2160)
}

#[test]
fn wide_overlay_requires_matching_output_and_installed_hooks() {
    let wide = (3440, 1440);
    let plane = (5160, 2160);
    let request = Some((wide, plane));
    assert_eq!(overlay_size(wide, None, || panic!()), (3840, 2160));
    assert_eq!(overlay_size((2560, 1440), request, || panic!()), (3840, 2160));
    assert_eq!(overlay_size(wide, request, || false), (3840, 2160));
    assert_eq!(overlay_size(wide, request, || true), plane);
}

/// The largest of the title's own sizes inside `w` x `h` (the smallest of
/// them when none fits).
fn listed_within(w: u32, h: u32) -> (u32, u32) {
    larp_game::settings::TITLE_SIZES
        .iter()
        .copied()
        .filter(|&(lw, lh)| lw <= w && lh <= h)
        .max_by_key(|&(lw, lh)| u64::from(lw) * u64::from(lh))
        .unwrap_or((1280, 720))
}

/// `LARP_UI_PLANE_4K` (off unless asked for): the title's UI plane at a 4K
/// output too, as at every other; `1` always, `auto` where something asked for
/// at the start needs it (`larp_gpu::dlssfg::takes_the_interface_along`). The
/// interface is then no part of the picture that neural rendering works on
/// and frame generation moves, and frame warp, which leaves a picture with
/// the interface in it alone, works. The layer lays it over that picture
/// instead of the title, under HDR10 as `larp_gpu` planes' `in_light` says.
///
/// Settled when it is first asked: the title makes its back buffers once, so
/// what the menu switches on later finds the interface where it is then.
pub fn ui_plane_at_4k() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = std::env::var("LARP_UI_PLANE_4K").ok();
        let on = ui_plane_asked(asked.as_deref(), larp_gpu::dlssfg::takes_the_interface_along);
        if let Some(asked) = asked {
            tracing::info!(on, asked, "ui layout: the title's UI plane at a 4K output");
        }
        on
    })
}

fn ui_plane_asked(value: Option<&str>, needed: impl FnOnce() -> bool) -> bool {
    match value {
        Some(v) if v.trim().eq_ignore_ascii_case("auto") => needed(),
        _ => env_flag_on(value),
    }
}

/// Whether the block the title's back buffers are carved from has room for
/// its UI plane at a 4K output too ([`ui_room_at_4k`]).
static UI_ROOM_4K: AtomicBool = AtomicBool::new(false);

/// `apps/larp` hooks' `patch_backbuffer_budget` made that block for a 4K
/// output with the UI plane. The title stops at one that is not of the size
/// its buffers need, so without this the plane stays off.
pub fn ui_room_at_4k() {
    UI_ROOM_4K.store(true, Ordering::Release);
}

/// Retail b99f876b: the UI plane (the video settings' `uiOverlay` +0x638 and
/// `uiResolution` +0x63C, +0x640). With it on, the title makes a second set
/// of back buffers at that size, draws its interface into it and hands both
/// planes over (`larp_gpu` planes stretches each over the window). With an
/// output other than 4K the plane defaults to 3840x2160. With the optional
/// wide map, `larp-ultrawide` supplies the scaled dimensions used by both
/// its map hooks and the host's back-buffer budget. At 4K the plane is
/// off, as the stock budget expects (a flag the title saved from a run at
/// another size would otherwise stay on), unless [`ui_plane_at_4k`] has it
/// on. The size is the run's, from its
/// first apply: the title makes its back buffers once.
///
/// # Safety
/// `block` must be the title's settings block, writable.
unsafe fn ui_layout(block: *mut u8, first: bool) {
    let Some((width_at, height_at)) = SETTINGS.iter().find_map(|d| match d.target {
        Target::OutputSize { width_at, height_at } => Some((width_at, height_at)),
        _ => None,
    }) else {
        return;
    };
    let mut guard = RUN_OUTPUT.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: inside the block (the table), by the caller.
    unsafe {
        settle_output(block, (width_at, height_at), first, &mut guard, any_size);
        let run = &guard.size;
        if first {
            println!(
                "ui layout      output {}x{}; the title's UI plane as it came: on {}, {}x{}",
                run.0,
                run.1,
                read(block, 0x638, Kind::Bool),
                read(block, 0x63C, Kind::U32),
                read(block, 0x640, Kind::U32)
            );
            if let Some(f) = ON_OUTPUT.get() {
                f(run.0, run.1);
            }
        }
        match *run {
            (0, _) | (_, 0) => {}
            (3840, 2160) if !(ui_plane_at_4k() && UI_ROOM_4K.load(Ordering::Acquire)) => {
                write(block, 0x638, Kind::Bool, 0.0);
            }
            _ => {
                let (width, height) = overlay_size(*run, MAP_PLANE.get().copied(), any_size);
                if first && MAP_PLANE.get().is_some() {
                    tracing::info!("pause map overlay {width}x{height} for {}x{}", run.0, run.1);
                }
                write(block, 0x638, Kind::Bool, 1.0);
                write(block, 0x63C, Kind::U32, f64::from(width));
                write(block, 0x640, Kind::U32, f64::from(height));
            }
        }
    }
}

/// At the entry of `frame_settings_mgr_update(manager)`, in a diagnostics
/// build: counted.
///
/// # Safety
/// `manager` must be the title's settings manager.
#[cfg(feature = "diagnostics")]
pub unsafe fn updating(manager: usize) {
    // SAFETY: the caller's.
    unsafe { count::entered(manager) };
}

/// Queues `key` to be given to the title again, a value of ours for it having moved. One the player
/// gave stands, and a change already waiting carries the new value.
fn give_again(key: &str) {
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let Some(o) = s.opts.iter_mut().find(|o| o.def.key == key) else { return };
    if o.asks_again() {
        QUEUED.store(true, Ordering::Release);
    }
}

/// At the entry of `frame_settings_mgr_needs_update(manager)`: a change
/// waiting to take effect in this run goes to the manager's set in a copy
/// of its current block, unless the manager holds a pending or a
/// restart-pending block of its own (then at a later frame).
///
/// The place is the title's: the manager's update is a node of a job
/// graph the title begins every frame, and this function is the node's
/// condition. With the settings file idle and nothing pending it answers
/// no and the update is not entered, which is every frame of the world;
/// the update itself is no place to hand a change over. The condition is
/// asked every frame, after the frame before's run of the graph was waited
/// for and before this one's update can be queued, so the set races with
/// no update, and its answer then has the pending flag the set raised:
/// the update commits the change in the same frame. A change of the
/// restart list needs no update (`larp_game::settings::When::Reset`).
///
/// # Safety
/// `manager` must be the title's settings manager, at the entry of its
/// update's condition.
pub unsafe fn asking(manager: usize) {
    hold_lod_scale();
    #[cfg(feature = "diagnostics")]
    count::asked();
    if HDR_STEP.load(Ordering::Acquire) != STEP_DONE {
        // SAFETY: the caller's.
        unsafe { hdr_step(manager) };
    }
    if tex_upgrades::turns() {
        give_again(tex_upgrades::KEY);
    }
    if !QUEUED.load(Ordering::Acquire) {
        return;
    }
    #[cfg(feature = "diagnostics")]
    count::waiting();
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let Some(m) = s.manager else { return };
    // SAFETY: the manager's flag bytes (the caller; offsets of the table).
    let busy = unsafe {
        ((manager + m.pending_flag_at) as *const u8).read() != 0
            || ((manager + m.restart_flag_at) as *const u8).read() != 0
    };
    if busy {
        #[cfg(feature = "diagnostics")]
        count::held();
        return;
    }
    // Aligned as the title's own blocks; a copy the title only reads.
    let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
    let block = copy.as_mut_ptr().cast::<u8>();
    // SAFETY: the manager's current block, BLOCK_SIZE bytes; written only
    // on this thread (by the apply).
    unsafe {
        std::ptr::copy_nonoverlapping((manager + m.current_at) as *const u8, block, BLOCK_SIZE)
    };
    let mut given = Vec::new();
    let mut live_frame_rate = None;
    let mut recalc_draw_scale = false;
    for o in &mut s.opts {
        let Some(pick) = o.queued.take() else {
            continue;
        };
        o.running = pick;
        if o.def.key == "frame_rate" {
            live_frame_rate = Some((o.written(), o.title));
        }
        if o.def.target == Target::DrawScale {
            recalc_draw_scale = true;
            given.push(format!(
                "draw_scale={}",
                pick.map_or("default", |i| o.def.choices[i].text)
            ));
        } else if o.def.target.in_block() {
            let explicit = pick.map(|i| o.def.choices[i].value);
            if let Some(v) = effective_block_value(o.def.key, explicit, o.title).or(o.title) {
                // SAFETY: our copy, BLOCK_SIZE bytes.
                unsafe { put(block, o.def.target, v) };
                given.push(format!("{}={}", o.def.key, o.number(v)));
                if is_draw_scale_controlled(o.def.key) && pick.is_none() {
                    recalc_draw_scale = true;
                }
            }
        }
    }
    if recalc_draw_scale {
        let scale = draw_scale_value(&s.opts);
        // SAFETY: our copy, BLOCK_SIZE bytes.
        unsafe { apply_draw_scale(block, &s.opts, scale) };
    }
    QUEUED.store(false, Ordering::Release);
    drop(guard);
    // Clearing the cap also clears the clock override when the title has
    // supplied no value to write back to its settings block.
    if let Some((configured, title)) = live_frame_rate {
        note_frame_cap(configured.or(title));
        if let Some(fps) = configured {
            larp_gpu::frame::apply_live_fps(Some(fps.round() as u32));
        } else {
            larp_gpu::frame::restore_title_fps(title.map(|v| v.round() as u32));
        }
    }
    if given.is_empty() {
        return;
    }
    // SAFETY: the caller's manager and our aligned copy of its block.
    let changed = unsafe { give(manager, m, block) };
    #[cfg(feature = "diagnostics")]
    count::given(changed);
    println!(
        "settings       given at once to the title's settings manager ({}): {}{}",
        thread(),
        given.join(", "),
        if changed { "" } else { " (no change)" }
    );
    drop(copy);
}

/// Give the manager a settings block. Its set method copies the block
/// into pending storage and returns the change bit.
///
/// # Safety
/// As [`asking`]. `m` must describe this manager and `block` must point to
/// an aligned, readable copy of its current settings with our changes.
unsafe fn give(manager: usize, m: &SettingsManager, block: *const u8) -> bool {
    // SAFETY: the manager and vtable slot match the caller's build.
    unsafe {
        let vtable = *(manager as *const usize);
        let set: extern "system" fn(usize, usize) -> u8 =
            std::mem::transmute(*((vtable + m.set_slot) as *const usize));
        set(manager, block as usize) & 1 != 0
    }
}

/// Where the one-frame step of the title's HDR black level stands
/// ([`hdr_step`]).
static HDR_STEP: AtomicU8 = AtomicU8::new(STEP_WAITING);
/// For the world to draw.
const STEP_WAITING: u8 = 0;
/// Given with the level one step off; [`applying`] keeps the step.
const STEP_GIVEN: u8 = 1;
/// Applied; the level goes back at the next frame.
const STEP_BACK: u8 = 2;
const STEP_DONE: u8 = 3;
/// The black level the step went from.
static STEP_FROM: AtomicU32 = AtomicU32::new(0);

#[derive(Debug, PartialEq, Eq)]
enum PendingHdrStep {
    Applied,
    Restore(u32),
    Changed(u32),
    NotApplied(u32),
}

fn pending_hdr_step(step: u8, level: u32, from: u32) -> PendingHdrStep {
    let to = stepped(from);
    match (step, level) {
        (STEP_GIVEN, level) if level == to => PendingHdrStep::Applied,
        (STEP_GIVEN, level) if level == from => PendingHdrStep::NotApplied(level),
        (STEP_GIVEN, level) => PendingHdrStep::Changed(level),
        (STEP_BACK, level) if level == to => PendingHdrStep::Restore(from),
        (STEP_BACK, level) => PendingHdrStep::Changed(level),
        _ => PendingHdrStep::NotApplied(level),
    }
}

fn keep_hdr_step(level: u32, from: u32) -> Option<u32> {
    let to = stepped(from);
    (level == from || level == to).then_some(to)
}

fn hdr_title_level(was: f64, step: u8, from: u32) -> f64 {
    if matches!(step, STEP_GIVEN | STEP_BACK) && was == f64::from(stepped(from)) {
        f64::from(from)
    } else {
        was
    }
}

fn parse_hdr_refresh(value: &str) -> bool {
    !matches!(value.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
}

fn hdr_refresh_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        let enabled = std::env::var("LARP_HDR_REFRESH").map_or(true, |v| parse_hdr_refresh(&v));
        if !enabled {
            println!("settings       startup HDR refresh disabled by LARP_HDR_REFRESH");
        }
        enabled
    })
}

#[derive(Debug, PartialEq, Eq)]
enum HdrStartup {
    Unavailable,
    Wait,
    Ready,
}

fn hdr_startup(available: bool, active: bool) -> HdrStartup {
    if !available {
        HdrStartup::Unavailable
    } else if !active {
        HdrStartup::Wait
    } else {
        HdrStartup::Ready
    }
}

/// Startup workaround for intermittent dim HDR. The display query is cached,
/// but the title sometimes misses its first HDR settings apply. Replace this
/// step once the renderer's initialization or listener ordering is understood.
/// Setting unchanged values has no effect. After two seconds of world draws,
/// change black level for one frame, then restore it even if HDR goes inactive.
/// `LARP_HDR_REFRESH=0` disables the workaround for diagnosis.
///
/// # Safety
/// As [`asking`].
unsafe fn hdr_step(manager: usize) {
    let step = HDR_STEP.load(Ordering::Acquire);
    if step == STEP_DONE {
        return;
    }
    if step == STEP_WAITING {
        // The title's display info includes the HDR opt-in and turns empty once
        // the swap chain refused HDR10, so this does not wait for good.
        // Swap-chain activity can change on resize or Alt+Enter.
        let available = hdr_refresh_enabled() && larp_gpu::hdr::title_display_info().is_some();
        match hdr_startup(available, larp_gpu::hdr::hdr_active()) {
            HdrStartup::Unavailable => {
                HDR_STEP.store(STEP_DONE, Ordering::Release);
                return;
            }
            HdrStartup::Wait => return,
            HdrStartup::Ready if !world_drawn() => return,
            HdrStartup::Ready => {}
        }
    }
    let Some(at) = black_level_at() else {
        HDR_STEP.store(STEP_DONE, Ordering::Release);
        return;
    };
    let Some(m) = state().as_ref().and_then(|s| s.manager) else {
        return;
    };
    // SAFETY: the manager's flag bytes (the caller; offsets of the table).
    let busy = unsafe {
        ((manager + m.pending_flag_at) as *const u8).read() != 0
            || ((manager + m.restart_flag_at) as *const u8).read() != 0
    };
    if busy {
        return;
    }
    let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
    let block = copy.as_mut_ptr().cast::<u8>();
    // SAFETY: the manager's current block, BLOCK_SIZE bytes, as in `asking`.
    unsafe {
        std::ptr::copy_nonoverlapping((manager + m.current_at) as *const u8, block, BLOCK_SIZE)
    };
    // SAFETY: our copy.
    let level = unsafe { read(block, at, Kind::U32) } as u32;
    let from = STEP_FROM.load(Ordering::Relaxed);
    let to = if step == STEP_WAITING {
        STEP_FROM.store(level, Ordering::Relaxed);
        HDR_STEP.store(STEP_GIVEN, Ordering::Release);
        stepped(level)
    } else {
        match pending_hdr_step(step, level, from) {
            PendingHdrStep::Applied => {
                // The apply hook did not run, but the title now holds our
                // temporary value. Restore it on the next settings pass.
                HDR_STEP.store(STEP_BACK, Ordering::Release);
                println!(
                    "settings       HDR refresh apply was observed; restoring on the next pass"
                );
                return;
            }
            PendingHdrStep::Restore(value) => {
                HDR_STEP.store(STEP_DONE, Ordering::Release);
                value
            }
            PendingHdrStep::Changed(value) => {
                HDR_STEP.store(STEP_DONE, Ordering::Release);
                println!(
                    "settings       HDR refresh kept the title's changed black level ({value})"
                );
                return;
            }
            PendingHdrStep::NotApplied(value) => {
                HDR_STEP.store(STEP_DONE, Ordering::Release);
                println!("settings       HDR refresh was not applied; keeping black level {value}");
                return;
            }
        }
    };
    // SAFETY: our copy.
    unsafe { write(block, at, Kind::U32, f64::from(to)) };
    // SAFETY: the caller's manager and our aligned copy of its block.
    let changed = unsafe { give(manager, m, block) };
    if !changed {
        // Nothing pending, so no apply comes.
        HDR_STEP.store(STEP_DONE, Ordering::Release);
    }
    println!(
        "settings       the title's HDR picture: black level {level} -> {to} {}{}",
        if step == STEP_WAITING {
            "for a frame, so the picture takes its HDR settings"
        } else {
            "(back)"
        },
        if changed { "" } else { " (no change)" }
    );
    drop(copy);
}

/// The black level one step off, within 0 to 100.
fn stepped(level: u32) -> u32 {
    if level < 100 { level + 1 } else { level - 1 }
}

/// Where the title's settings block holds its HDR black level.
fn black_level_at() -> Option<usize> {
    SETTINGS.iter().find(|s| s.key == "hdr_black_level").and_then(|s| match s.target {
        Target::Field { at, .. } => Some(at),
        _ => None,
    })
}

/// Whether the title has drawn its world for two seconds without a break.
fn world_drawn() -> bool {
    larp_gpu::world_drawn_for().is_some_and(|t| t >= std::time::Duration::from_secs(2))
}

/// The calling thread, for the log.
fn thread() -> String {
    // SAFETY: a plain query.
    let id = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    format!("thread {id}")
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upscaler_mode_keeps_auto_distinct_from_every_explicit_choice() {
        let read = |text: &str| {
            let mut opts = options(Path::new("settings.ini"), &file::File::parse(text));
            let opt = opts.iter_mut().find(|o| o.def.target == Target::UpscalerScale).unwrap();
            opt.env = None;
            opt.written()
        };
        assert_eq!(read(""), None);
        assert_eq!(read(&file::default_text()), None);
        for reset in ["default", "Auto"] {
            assert_eq!(read(&format!("upscaler_mode = performance\nupscaler_mode = {reset}\n")), None);
        }
        let def = SETTINGS.iter().find(|d| d.target == Target::UpscalerScale).unwrap();
        for choice in def.choices {
            for value in [choice.text.to_string(), choice.value.to_string()] {
                assert_eq!(read(&format!("upscaler_mode = {value}\n")), Some(choice.value));
            }
        }
        let mut opts = options(Path::new("settings.ini"), &file::File::parse("upscaler = off\nupscaler_mode = quality"));
        let up = opts.iter_mut().find(|o| o.def.target == Target::Upscaler).unwrap();
        up.env = None;
        assert_eq!(up.written(), Some(f64::from(larp_gpu::dlss::OWN)));
        let mode = opts.iter_mut().find(|o| o.def.target == Target::UpscalerScale).unwrap();
        mode.env = Some(("0.5".into(), 0.5));
        assert_eq!(mode.written(), Some(0.5));
    }

    #[test]
    fn hdr_refresh_waits_for_transient_hdr_off() {
        assert_eq!(hdr_startup(false, false), HdrStartup::Unavailable);
        assert_eq!(hdr_startup(true, false), HdrStartup::Wait);
        assert_eq!(hdr_startup(true, true), HdrStartup::Ready);
    }

    #[test]
    fn hdr_refresh_is_enabled_unless_explicitly_disabled() {
        for value in ["0", " off ", "FaLsE", "NO"] {
            assert!(!parse_hdr_refresh(value), "{value:?}");
        }
        for value in ["", "1", "on", "true", "yes", "invalid"] {
            assert!(parse_hdr_refresh(value), "{value:?}");
        }
    }

    #[test]
    fn hdr_refresh_does_not_replace_the_title_default() {
        for step in [STEP_GIVEN, STEP_BACK] {
            assert_eq!(hdr_title_level(51.0, step, 50), 50.0);
            assert_eq!(hdr_title_level(99.0, step, 100), 100.0);
            assert_eq!(hdr_title_level(55.0, step, 50), 55.0);
        }
        assert_eq!(hdr_title_level(51.0, STEP_DONE, 50), 51.0);
    }

    #[test]
    fn hdr_refresh_preserves_changes_and_recovers_when_apply_is_missing() {
        assert_eq!(keep_hdr_step(50, 50), Some(51));
        assert_eq!(keep_hdr_step(51, 50), Some(51));
        assert_eq!(keep_hdr_step(55, 50), None);
        assert_eq!(keep_hdr_step(100, 100), Some(99));

        assert_eq!(
            pending_hdr_step(STEP_GIVEN, 50, 50),
            PendingHdrStep::NotApplied(50)
        );
        assert_eq!(
            pending_hdr_step(STEP_GIVEN, 51, 50),
            PendingHdrStep::Applied
        );
        assert_eq!(
            pending_hdr_step(STEP_GIVEN, 55, 50),
            PendingHdrStep::Changed(55)
        );
        assert_eq!(
            pending_hdr_step(STEP_BACK, 51, 50),
            PendingHdrStep::Restore(50)
        );
        assert_eq!(
            pending_hdr_step(STEP_BACK, 55, 50),
            PendingHdrStep::Changed(55)
        );
        assert_eq!(
            pending_hdr_step(STEP_BACK, 99, 100),
            PendingHdrStep::Restore(100)
        );
    }

    #[test]
    fn frame_rate_uses_the_effective_setting_and_keeps_the_title_default_separate() {
        let file = file::File::parse("[picture]\nframe_rate = 30\nframe_rate = 40\nframe_rate = 45\n");
        let mut opts = options(Path::new("settings.ini"), &file);
        let rate = opts.iter_mut().find(|o| o.def.key == "frame_rate").unwrap();
        rate.env = None;
        assert_eq!(rate.written(), Some(40.0));
        rate.env = Some(("60".to_owned(), 60.0));
        assert_eq!(rate.written(), Some(60.0));
        rate.env = Some(("40".to_owned(), 40.0));
        rate.running = parse(rate.def, "30").unwrap();
        assert_eq!(rate.written(), Some(40.0));
        rate.env = None;
        rate.title = Some(40.0);
        rate.running = parse(rate.def, "default").unwrap();
        assert_eq!(rate.written(), None);
        assert_eq!(rate.title, Some(40.0));
    }

    #[test]
    fn offline_screen_effects_use_the_runtime_file_and_override_precedence() {
        let file = file::File::parse(
            "[picture]\nvignette = on\nvignette = OFF\nvignette = typo\nheat_haze = off\nheat_haze = default\n",
        );
        let mut opts = options(Path::new("settings.ini"), &file);
        let vignette = opts.iter_mut().find(|o| o.def.key == "vignette").unwrap();
        vignette.env = None;
        assert_eq!(vignette.written(), Some(0.0));
        vignette.env = Some(("on".to_owned(), 1.0));
        assert_eq!(vignette.written(), Some(1.0));
        let haze = opts.iter_mut().find(|o| o.def.key == "heat_haze").unwrap();
        haze.env = None;
        assert_eq!(haze.written(), None);
    }

    #[test]
    fn frame_warp_and_its_reach_are_live_picture_options() {
        let picture: Vec<_> = SETTINGS
            .iter()
            .filter(|s| s.page == larp_game::settings::Page::Picture && !s.at_launch() && !s.ini_only())
            .map(|s| s.key)
            .collect();
        assert!(picture.contains(&"frame_warp") && picture.contains(&"frame_warp_reach"));
        let text = file::default_text();
        assert!(text.contains("frame_warp = default\n") && text.contains("frame_warp_reach = default\n"));
        let warp = SETTINGS.iter().find(|d| d.target == Target::FrameWarp).unwrap();
        assert_eq!(warp.when, When::Now);
        assert_eq!(parse(warp, "on"), Some(Some(1)));
        let reach = SETTINGS.iter().find(|d| d.target == Target::FrameWarpReach).unwrap();
        assert_eq!(reach.when, When::Now);
        assert_eq!(parse(reach, "default"), Some(None));
        assert_eq!(parse(reach, "1.9"), Some(Some(2)));
        assert_eq!(parse(reach, "2.50"), Some(Some(3)));
        assert_eq!(parse(reach, "2.2"), None);
        let file = file::File::parse("[picture]\nframe_warp_reach = 3.0\n");
        let mut opts = options(Path::new("settings.ini"), &file);
        let opt = opts.iter_mut().find(|o| o.def.target == Target::FrameWarpReach).unwrap();
        opt.env = None;
        assert_eq!(opt.written(), Some(3.0));
    }

    #[test]
    fn panel_scale_env_takes_a_percent_or_a_factor_within_bounds() {
        let def = SETTINGS.iter().find(|d| d.target == Target::PanelScale).unwrap();
        assert_eq!(parse(def, "50%"), None);
        assert_eq!(parse(def, "default"), Some(None));
        assert!(file::default_text().contains("panel_scale = default\n"));
        for (text, factor) in [
            ("120", 1.2), ("120%", 1.2), ("1.2", 1.2), (" 75 % ", 0.75),
            ("0.75", 0.75), ("200", 2.0), ("2", 2.0), ("200%", 2.0),
        ] {
            assert_eq!(parse_panel_scale_env(text), Some(factor), "{text}");
        }
        for text in ["50", "74.99%", "200.01", "0.5", "3", "1.2%", "big", "", "NaN", "inf"] {
            assert_eq!(parse_panel_scale_env(text), None, "{text}");
        }
    }

    #[test]
    fn the_advisor_knows_the_highest_frame_rate_cap_f10_offers() {
        let def = SETTINGS.iter().find(|d| d.key == "frame_rate").unwrap();
        let highest = def.choices.iter().map(|c| c.value).fold(f64::MIN, f64::max);
        assert_eq!(highest, f64::from(larp_gpu::overlay::advisor::HIGHEST_CAP));
    }

    #[test]
    fn perf_alerts_round_trips_the_file_and_switches_live_in_f10() {
        use larp_gpu::overlay::advisor::{self, Mode};
        use std::fs;

        let def = SETTINGS.iter().find(|d| d.target == Target::PerfAlerts).unwrap();
        assert_eq!(env(def), None);
        assert_eq!(parse(def, "Always"), Some(Some(1)));
        assert_eq!(parse(def, "0"), Some(Some(2)));
        assert_eq!(parse(def, "default"), Some(None));
        assert_eq!(parse(def, "sometimes"), None);
        assert!(file::default_text().contains("perf_alerts = default\n"));

        // The advisor's mode is global: check it in a child of its own.
        const CHILD: &str = "LARP_TEST_PERF_ALERTS";
        if std::env::var(CHILD).is_err() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
                .env(CHILD, "1")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("1 passed;"),
                "{stdout}{}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }

        let path = std::env::temp_dir().join(format!("larp-perf-alerts-{}.ini", std::process::id()));
        let text = "[picture]\nperf_alerts = always\n; keep\n";
        fs::write(&path, text).unwrap();
        load(path.clone());
        assert_eq!(advisor::mode(), Mode::Always);
        let press = |action| {
            assert!(input(action, true));
            input(0, false);
        };
        press(TOGGLE);
        // Interface is 2 steps back from Display (Display -> Controls -> Interface).
        // Rows: panel_scale, panel_opacity, panel_corner, perf_alerts, f10_style.
        press(PREV_PAGE);
        press(PREV_PAGE);
        press(UP);
        press(UP); // perf_alerts sits just above f10_style.
        // F10 offers default, auto, always, off; each applies at once.
        for (label, mode) in [("off", Mode::Off), ("default", Mode::Auto), ("auto", Mode::Auto), ("always", Mode::Always)] {
            press(CONFIRM);
            press(RIGHT);
            press(CONFIRM);
            assert_eq!(advisor::mode(), mode, "{label}");
            assert_eq!(fs::read_to_string(&path).unwrap(), text.replace("always", label));
            assert!(!QUEUED.load(Ordering::Acquire));
        }
        press(TOGGLE);
        // A file left at its default is auto.
        fs::write(&path, "[picture]\nperf_alerts = off\n").unwrap();
        load(path.clone());
        assert_eq!(advisor::mode(), Mode::Off);
        fs::write(&path, "[picture]\n").unwrap();
        load(path.clone());
        assert_eq!(advisor::mode(), Mode::Auto);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn panel_scale_menu_saves_resets_and_respects_the_environment() {
        use larp_gpu::overlay::panel_scale;
        use std::fs;

        // Isolate the menu state and environment from concurrent settings tests.
        const CHILD: &str = "LARP_TEST_PANEL_SCALE";
        let Ok(case) = std::env::var(CHILD) else {
            for value in ["50", "1.236"] {
                let output = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
                    .env(CHILD, value)
                    .env("LARP_PANEL_SCALE", value)
                    .output()
                    .unwrap();
                let stdout = String::from_utf8_lossy(&output.stdout);
                assert!(
                    output.status.success() && stdout.contains("1 passed;"),
                    "{stdout}{}",
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            return;
        };

        let path = std::env::temp_dir().join(format!("larp-panel-{}.ini", std::process::id()));
        let text = "[picture]\nfirst_person_fov = 91\npanel_scale = 75%\n";
        fs::write(&path, text).unwrap();
        load(path.clone());
        let press = |action| {
            assert!(input(action, true));
            input(0, false);
        };
        press(TOGGLE);
        // Interface is 2 steps back from Display (Display -> Controls -> Interface).
        // Rows: hud_placement (index 0), panel_scale (index 1), panel_opacity, panel_corner, perf_alerts, f10_style.
        press(PREV_PAGE);
        press(PREV_PAGE);
        press(DOWN);
        if case == "50" {
            // An invalid override leaves the saved choice editable.
            assert_eq!(panel_scale(), 75);
            for (label, percent) in [
                ("100%", 100), ("125%", 125), ("150%", 150), ("200%", 200), ("default", 100), ("75%", 75),
            ] {
                press(CONFIRM);
                press(RIGHT);
                press(CONFIRM);
                assert_eq!(panel_scale(), percent);
                assert_eq!(fs::read_to_string(&path).unwrap(), text.replace("75%", label));
                assert!(!QUEUED.load(Ordering::Acquire));
            }
        } else {
            assert_eq!(panel_scale(), 124);
            press(CONFIRM);
            press(RIGHT);
            press(CONFIRM);
            assert_eq!(panel_scale(), 124);
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
        press(TOGGLE);
        assert_eq!(first_person_fov(), Some(91.0));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn panel_corner_is_live_kept_and_yields_to_the_environment() {
        use larp_gpu::overlay::panel_corner;
        use std::fs;

        // Isolate the menu state and environment from concurrent settings tests.
        const CHILD: &str = "LARP_TEST_PANEL_CORNER";
        let Ok(case) = std::env::var(CHILD) else {
            // (What names no corner counts for nothing, as before.)
            for value in ["nonsense", "right"] {
                let output = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
                    .env(CHILD, value)
                    .env("LARP_PANEL_CORNER", value)
                    .output()
                    .unwrap();
                let stdout = String::from_utf8_lossy(&output.stdout);
                assert!(
                    output.status.success() && stdout.contains("1 passed;"),
                    "{stdout}{}",
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            return;
        };

        let path = std::env::temp_dir().join(format!("larp-panel-corner-{}.ini", std::process::id()));
        fs::write(&path, "[picture]\n").unwrap();
        load(path.clone());
        let fixed = case == "right";
        assert_eq!(panel_corner(), [fixed, false], "nothing chosen");
        let text = "[picture]\npanel_corner = bottom-right\n";
        fs::write(&path, text).unwrap();
        load(path.clone());
        assert_eq!(panel_corner(), if fixed { [true, false] } else { [true, true] });
        let press = |action| {
            assert!(input(action, true));
            input(0, false);
        };
        press(TOGGLE);
        // Interface is 2 steps back from Display. Rows: hud_placement, panel_scale, panel_opacity, panel_corner.
        press(PREV_PAGE);
        press(PREV_PAGE);
        for _ in 0..3 {
            press(DOWN);
        }
        press(CONFIRM);
        press(RIGHT);
        press(CONFIRM);
        if fixed {
            assert_eq!(panel_corner(), [true, false]);
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        } else {
            // From the last choice around to the default, then on from there.
            assert_eq!(panel_corner(), [false, false]);
            assert_eq!(fs::read_to_string(&path).unwrap(), text.replace("bottom-right", "default"));
            for (label, corner) in [("top-left", [false; 2]), ("top-right", [true, false]), ("bottom-left", [false, true])] {
                press(CONFIRM);
                press(RIGHT);
                press(CONFIRM);
                assert_eq!(panel_corner(), corner, "{label}");
                assert_eq!(fs::read_to_string(&path).unwrap(), text.replace("bottom-right", label));
            }
        }
        press(TOGGLE);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn env_value_accepts_unlisted_even_output_resolution_and_rejects_invalid() {
        let def = larp_game::settings::SETTINGS.iter().find(|d| d.key == "resolution").expect("resolution setting");
        assert_eq!(
            env_value(def, " 3200x1350 "),
            Some(larp_game::settings::size(3200, 1350))
        );
        assert_eq!(
            env_value(def, "1920x1080"),
            Some(larp_game::settings::size(1920, 1080))
        );
        assert_eq!(env_value(def, "3201x1350"), None);
        assert_eq!(env_value(def, "3200x1351"), None);
        assert_eq!(env_value(def, "0x0"), None);
        assert_eq!(env_value(def, "1920x0"), None);
        assert_eq!(env_value(def, "0x1080"), None);
        assert_eq!(env_value(def, "320x240"), None);
        assert_eq!(env_value(def, "not-a-size"), None);
    }

    #[test]
    fn the_ui_plane_at_4k_is_there_if_asked_for_or_where_something_needs_it() {
        for (value, on) in [(None, false), (Some(""), false), (Some("0"), false), (Some("1"), true), (Some("on"), true)] {
            assert_eq!(ui_plane_asked(value, || panic!("not to be asked")), on, "{value:?}");
        }
        for needed in [false, true] {
            assert_eq!(ui_plane_asked(Some(" Auto "), || needed), needed);
        }
    }

    #[test]
    fn hdr_paper_white_setting_reaches_the_hud_at_once() {
        let def = SETTINGS.iter().find(|d| d.target == Target::HdrPaperWhite).unwrap();
        assert!(file::default_text().contains("hdr_paper_white = default\n"));
        assert_eq!(parse(def, "190"), None);
        if std::env::var_os("LARP_HDR_PAPER_WHITE").is_some() || std::env::var_os("DARNER_HDR_PAPER_WHITE").is_some() {
            return;
        }
        for (text, nits) in [("203", 203.0), ("80", 80.0), ("default", 150.0)] {
            let pick = parse(def, text).unwrap();
            ours(def.target, pick.map(|i| def.choices[i].value));
            assert_eq!(larp_gpu::hdr::paper_white(), nits, "{text}");
        }
    }

    #[test]
    fn both_angles_have_a_native_default_and_whole_degree_choices() {
        for (key, target) in [("first_person_fov", Target::FirstPersonFov), ("third_person_fov", Target::ThirdPersonFov)] {
            let def = SETTINGS.iter().find(|s| s.key == key).unwrap();
            assert_eq!(def.target, target);
            assert!(!def.target.in_block());
            assert_eq!(def.when, When::Now);
            assert_eq!(parse(def, "default"), Some(None));
            assert!(file::default_text().contains(&format!("{key} = default\n")));
            assert_eq!(file::values(def), "default, 70 to 120");
            for (i, value) in (70..=120).enumerate() {
                assert_eq!(parse(def, &value.to_string()), Some(Some(i)));
                assert_eq!(def.choices[i].value, f64::from(value));
            }
            assert_eq!(parse(def, "90.0"), parse(def, "90"));
            for invalid in ["", "0", "69", "121", "90.5", "NaN", "inf"] {
                assert_eq!(parse(def, invalid), None);
            }
        }
        // Each one has its own.
        let def = |key| SETTINGS.iter().find(|s| s.key == key).unwrap();
        ours(def("third_person_fov").target, Some(100.0));
        assert_eq!(third_person_fov(), Some(100.0));
        assert_ne!(first_person_fov(), Some(100.0));
        ours(def("third_person_fov").target, None);
        assert_eq!(third_person_fov(), None);
    }

    fn frame_generator() -> &'static Setting {
        SETTINGS.iter().find(|d| d.target == Target::FrameGenerator).unwrap()
    }

    #[test]
    fn xess_is_the_third_frame_generator_by_name_and_number() {
        let def = frame_generator();
        assert_eq!(def.choices.iter().find(|c| c.text == "xess").map(|c| c.value), Some(XESS));
        assert_eq!(parse(def, "xess"), parse(def, "3"));
        for (text, value) in [("1", Some(1.0)), ("2", Some(2.0)), ("3", Some(XESS)), (" 3 ", Some(XESS)),
            ("dlss", Some(1.0)), ("FSR", Some(2.0)), ("XeSS", Some(XESS)), ("0", None), ("4", None), ("intel", None)]
        {
            assert_eq!(env_value(def, text), value, "LARP_FRAME_GENERATOR={text}");
        }
        let upscaler = SETTINGS.iter().find(|d| d.target == Target::Upscaler).unwrap();
        assert_eq!(env_value(upscaler, "0"), Some(0.0));
        assert_eq!(env_value(upscaler, "3"), Some(3.0));
        let version = SETTINGS.iter().find(|d| d.target == Target::FsrVersion).unwrap();
        for (text, value) in [("auto", Some(0.0)), (" Auto ", Some(0.0)), ("3.1", Some(3.1)), ("4", None), ("", None)] {
            assert_eq!(env_value(version, text), value, "LARP_FSR_VERSION={text}");
        }
    }

    #[test]
    fn the_fsr_version_of_the_file_is_read_and_an_unknown_one_is_left() {
        for (line, value) in [("", None), ("fsr_version = default", None), ("fsr_version = auto", Some(0.0)), ("fsr_version = 3.1", Some(3.1)), ("fsr_version = 9", None)] {
            let mut opts = options(Path::new("settings.ini"), &file::File::parse(line));
            let version = opts.iter_mut().find(|o| o.def.key == "fsr_version").unwrap();
            version.env = None;
            assert_eq!(version.written(), value, "{line}");
        }
    }

    #[test]
    fn xess_frame_generation_is_never_taken_live_where_it_cannot_run() {
        let (fg, count, other) = (Target::FrameGenerator, Target::FrameGeneration, Target::Reflex);
        let start = Some(When::Start(XESS_AT_START));
        let count_start = Some(When::Start(XESS_COUNT_AT_START));
        let idle = Xess { running: false, presents: false, startup_only: true };
        // DLSS running, XeSS picked in F10: saved for the next start; DLSS keeps generating meanwhile.
        assert_eq!(xess_when(fg, Some(XESS), idle), start);
        // Between DLSS and FSR: at once, as before.
        assert_eq!(xess_when(fg, Some(1.0), idle), None);
        assert_eq!(xess_when(fg, Some(2.0), idle), None);
        assert_eq!(xess_when(fg, None, idle), None);
        assert_eq!(xess_when(count, Some(1.0), idle), None);
        // Intel's swap chain presents: the generator waits for a start, the multiplier is live.
        let presents = Xess { running: true, presents: true, startup_only: false };
        for wanted in [Some(1.0), Some(2.0), Some(XESS), None] {
            assert_eq!(xess_when(fg, wanted, presents), start);
        }
        assert_eq!(xess_when(count, Some(2.0), presents), None);
        // XeSS chosen and not running (failed, or frame generation off at launch): a multiplier waits too ...
        let failed = Xess { running: true, presents: false, startup_only: true };
        assert_eq!(xess_when(count, Some(1.0), failed), count_start);
        assert_eq!(xess_when(fg, Some(2.0), failed), None);
        // ... unless FSR stands in for it.
        let fell_back = Xess { running: true, presents: false, startup_only: false };
        assert_eq!(xess_when(count, Some(1.0), fell_back), None);
        assert_eq!(xess_when(other, Some(XESS), presents), None);
    }

    #[test]
    fn picking_xess_in_f10_says_next_start_and_leaves_the_running_generator() {
        let def = frame_generator();
        let xess = def.choices.iter().position(|c| c.value == XESS).unwrap();
        let dlss = def.choices.iter().position(|c| c.value == 1.0).unwrap();
        // No Intel swap chain in tests: as a run that started with DLSS.
        assert!(!larp_gpu::xefg::presents());
        let opt = Opt { def, wanted: Some(xess), running: Some(dlss), queued: None, title: None, env: None };
        for live in [false, true] {
            assert_eq!(opt.when(live), When::Start(XESS_AT_START));
        }
        let opt = Opt { wanted: Some(dlss), ..opt };
        assert_eq!(opt.when(true), When::Now);
    }

    #[test]
    fn xess_status_comes_first_and_fsr_standing_in_says_both() {
        let layer = || "FSR generates 1 to each frame (2x).".to_owned();
        assert_eq!(join_status(None, false, layer), layer());
        assert_eq!(join_status(Some("Restart required: x.".into()), false, layer), "Restart required: x.");
        assert_eq!(
            join_status(Some("Restart required: x.".into()), true, layer),
            "Restart required: x. FSR generates 1 to each frame (2x)."
        );
        assert_eq!(join_status(Some("Restart required: x.".into()), true, String::new), "Restart required: x.");
        assert_eq!(join_status(None, true, String::new), "");
    }

    #[test]
    fn the_titles_sharpness_by_hand_goes_only_under_our_upscalers_and_never_the_players() {
        let left_out = |written, title, ours| title_mip_bias_left_out("manual_mip_bias", written, title, || ours);
        assert!(left_out(None, Some(-1.5), true)); // Series S
        assert!(!left_out(None, Some(-1.5), false)); // the title's own upscaler
        assert!(!left_out(None, Some(0.0), true)); // Series X
        assert!(!left_out(Some(-1.0), Some(-1.5), true)); // given by the player
        assert!(!left_out(None, None, true));
        assert!(!title_mip_bias_left_out("lod_scale", None, Some(-1.5), || true));
    }

    #[test]
    fn tex_upgrades_are_given_again_only_when_unset() {
        let def = SETTINGS.iter().find(|d| d.key == tex_upgrades::KEY).unwrap();
        let ten = def.choices.iter().position(|choice| choice.value == 10.0);
        let mut opt = Opt { def, wanted: None, running: None, queued: None, title: Some(5.0), env: None };
        assert!(opt.asks_again());
        assert_eq!(opt.queued, Some(None));
        // A choice made in the menu and not handed over yet is kept.
        opt.queued = Some(ten);
        assert!(opt.asks_again());
        assert_eq!(opt.queued, Some(ten));
        // The player's own value stands: nothing is queued.
        let mut opt = Opt { wanted: ten, running: ten, queued: None, ..opt };
        assert!(!opt.asks_again());
        assert_eq!(opt.queued, None);
    }

    #[test]
    fn game_default_is_a_display_label_only_for_the_upscaler() {
        for (key, expected) in [("upscaler", "Game Default (TAAU)"), ("reflex", "off")] {
            let def = SETTINGS.iter().find(|d| d.key == key).unwrap();
            let i = def.choices.iter().position(|choice| choice.text == "off").unwrap();
            let opt = Opt { def, wanted: Some(i), running: Some(i), queued: None, title: None, env: None };
            assert_eq!(opt.text(Some(i)), expected);
            assert_eq!(opt.def.choices[i].text, "off");
        }
    }

    #[test]
    fn the_output_settles_once_and_a_fallback_holds_at_later_applies() {
        let (width_at, height_at) = SETTINGS
            .iter()
            .find_map(|d| match d.target {
                Target::OutputSize {
                    width_at,
                    height_at,
                } => Some((width_at, height_at)),
                _ => None,
            })
            .unwrap();
        let mut block = vec![0u8; BLOCK_SIZE];
        let b = block.as_mut_ptr();
        let size = |b: *mut u8| unsafe {
            (
                read(b, width_at, Kind::U32) as u32,
                read(b, height_at, Kind::U32) as u32,
            )
        };
        let put = |b: *mut u8, (w, h): (u32, u32)| unsafe {
            write(b, width_at, Kind::U32, f64::from(w));
            write(b, height_at, Kind::U32, f64::from(h));
        };

        // 16:10 asked for, the patches declined: 2560x1440, and still at a
        // later apply that puts the environment's 2560x1600 back.
        let mut run = RunOutput {
            size: (0, 0),
            fell_back: false,
        };
        put(b, (2560, 1600));
        unsafe { settle_output(b, (width_at, height_at), true, &mut run, || false) };
        assert_eq!(
            (run.size, run.fell_back, size(b)),
            ((2560, 1440), true, (2560, 1440))
        );
        put(b, (2560, 1600));
        unsafe {
            settle_output(b, (width_at, height_at), false, &mut run, || {
                panic!("asked once")
            })
        };
        assert_eq!((run.size, size(b)), ((2560, 1440), (2560, 1440)));

        // The patches in: 16:10 stays.
        let mut run = RunOutput {
            size: (0, 0),
            fell_back: false,
        };
        put(b, (2560, 1600));
        unsafe { settle_output(b, (width_at, height_at), true, &mut run, || true) };
        assert_eq!(
            (run.size, run.fell_back, size(b)),
            ((2560, 1600), false, (2560, 1600))
        );

        // A listed size: the patches are not asked about.
        let mut run = RunOutput {
            size: (0, 0),
            fell_back: false,
        };
        put(b, (1920, 1080));
        unsafe {
            settle_output(b, (width_at, height_at), true, &mut run, || {
                panic!("not asked")
            })
        };
        assert_eq!(
            (run.size, run.fell_back, size(b)),
            ((1920, 1080), false, (1920, 1080))
        );
    }

    #[test]
    fn an_unlisted_size_without_the_patches_falls_back_to_the_listed_one_inside() {
        assert_eq!(listed_within(2560, 1600), (2560, 1440));
        assert_eq!(listed_within(3840, 2400), (3840, 2160));
        assert_eq!(listed_within(1920, 1200), (1920, 1080));
        assert_eq!(listed_within(1680, 1050), (1664, 936));
        assert_eq!(listed_within(1280, 800), (1280, 720));
        assert_eq!(listed_within(800, 600), (1280, 720));
    }

    #[test]
    fn bom_is_not_part_of_a_section_or_the_first_key() {
        use larp_game::settings::Page;
        let mut file = file::File::parse("\u{feff}hdr = on\n[picture]\nb = 1\n");
        let first = file.entries().next().unwrap();
        assert_eq!((first.line, first.key, first.value), (1, "hdr", "on"));
        file.set("hdr", "off", Page::Picture);
        assert_eq!(file.text(), "\u{feff}hdr = off\n[picture]\nb = 1\n");
        let mut file = file::File::parse("\u{feff}[picture]\r\na = 1\r\n");
        file.set("b", "2", Page::Picture);
        assert_eq!(file.text(), "\u{feff}[picture]\r\na = 1\r\nb = 2\r\n");
        assert_eq!(file::File::parse("\u{feff}; comment\n").strays().count(), 0);
        assert_eq!(file::File::parse("plain = text\n").text(), "plain = text\n");
    }

    #[test]
    fn menu_preserves_unreadable_settings_and_merges_after_recovery() {
        use std::fs;
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("larp-ini-{}-{unique}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("settings.ini");
        let def = SETTINGS.iter().find(|s| s.target == Target::FirstPersonFov).unwrap();
        let mut parsed = file::File::parse("");
        for bytes in [b"\xff\xfeh\0d\0r\0".as_slice(), b"h\0d\0r\0", b"; \xe9"] {
            fs::write(&path, bytes).unwrap();
            assert!(save_choice(&path, &mut parsed, def, "85").is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }

        let actual = "\u{feff}[picture]\r\n; keep this\r\nhdr = on\r\nfirst_person_fov = 80\r\n";
        fs::write(&path, actual).unwrap();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let lock = fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
            assert!(save_choice(&path, &mut parsed, def, "85").is_err());
            drop(lock);
            assert_eq!(fs::read_to_string(&path).unwrap(), actual);
        }
        save_choice(&path, &mut parsed, def, "85").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), actual.replace("80", "85"));
        assert!(save(&path, Some(actual), "stale").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), actual.replace("80", "85"));
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_file(&path).unwrap();
        save(&path, None, actual).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), actual);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn ray_reconstruction_changes_live_and_saves_from_picture_menu() {
        let def = SETTINGS.iter().find(|setting| setting.target == Target::RayReconstruction).unwrap();
        let path = std::env::temp_dir().join(format!("larp-rr-menu-{}.ini", std::process::id()));
        let contents = "[picture]\nray_reconstruction = off\n";
        let off = parse(def, "off").unwrap();
        let on = parse(def, "on").unwrap();
        *state() = Some(State {
            path: path.clone(),
            file: file::File::parse(contents),
            opts: vec![Opt { def, wanted: off, running: off, queued: None, title: None, env: None }],
            menu: menu::Menu::default(),
            manager: None,
            live: false,
            applied: false,
        });
        ours(def.target, Some(0.0));

        let press = |action| {
            assert!(input(action, true));
            input(0, false);
        };
        press(TOGGLE);
        // Ray Tracing is 2 steps forward from Display (Display -> Upscaling -> Ray Tracing).
        press(NEXT_PAGE);
        press(NEXT_PAGE);
        press(CONFIRM);
        press(RIGHT);
        press(CONFIRM);
        assert!(larp_gpu::rr::asked());
        assert_eq!(state().as_ref().unwrap().opts[0].running, on);
        assert!(!larp_gpu::rr::force_asked());
        assert!(std::fs::read_to_string(&path).unwrap().contains("ray_reconstruction = on"));

        press(CONFIRM);
        press(RIGHT);
        press(CONFIRM);
        assert!(larp_gpu::rr::asked() && larp_gpu::rr::force_asked());
        assert_eq!(state().as_ref().unwrap().opts[0].running, parse(def, "force on").unwrap());
        assert!(std::fs::read_to_string(&path).unwrap().contains("ray_reconstruction = force on"));

        press(CONFIRM);
        press(LEFT);
        press(LEFT);
        press(CONFIRM);
        assert!(!larp_gpu::rr::force_asked());
        assert!(!larp_gpu::rr::asked());
        assert_eq!(state().as_ref().unwrap().opts[0].running, off);
        assert!(std::fs::read_to_string(&path).unwrap().contains("ray_reconstruction = off"));

        press(TOGGLE);
        *state() = None;
        larp_gpu::rr::ask(None);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_variable_of_ray_reconstruction_can_force_it() {
        let def = SETTINGS.iter().find(|s| s.target == Target::RayReconstruction).unwrap();
        for (text, value) in [("0", Some(0.0)), ("1", Some(1.0)), ("on", Some(1.0)), ("force", Some(2.0)), (" Force on ", Some(2.0)), ("maybe", None)] {
            assert_eq!(env_value(def, text), value, "{text}");
        }
    }

    #[test]
    fn reno4_controls_round_trip_for_all_classic_fields() {
        let mut file = file::File::parse("[picture]\nhdr = renodx\nhdr_ui_nits = 178\n");
        let mut seen = 0;
        for def in SETTINGS.iter().filter(|d| matches!(d.target, Target::Reno4(_))) {
            seen += 1;
            let count = def.choices.len();
            for i in [0, count / 2, count - 1] {
                let c = &def.choices[i];
                assert_eq!(parse(def, c.text), Some(Some(i)), "{}", def.key);
                file.set(def.key, c.text, def.page);
                let opts = options(Path::new("settings.ini"), &file::File::parse(&file.text()));
                let active = opts.iter().find(|o| o.def.key == def.key).unwrap();
                assert_eq!(active.wanted, Some(i), "{}", def.key);
                let ui = opts.iter().find(|o| o.def.key == "hdr_ui_nits").unwrap();
                assert_eq!(ui.text(ui.wanted), "178");
            }
        }
        assert_eq!(seen, 20);
    }

    #[test]
    fn reno4_ui_shader_follows_hdr_precedence_before_cache_open() {
        let mode = "[picture]\nhdr = renodx\nhdr = invalid\n";
        assert!(reno4_in(mode, None));
        assert!(reno4_in("", Some("2")));
        assert!(!reno4_in(mode, Some("on")));
        assert!(!reno4_in(mode, Some("invalid")));
        assert!(!reno4_in("[picture]\nhdr = 2\nhdr = default\n", None));
        assert!(!reno4_in("[picture]\nhdr = hdr10\n", None));
    }

    #[test]
    fn the_beer_option_is_read_alone_before_the_settings() {
        assert!(!beer_in(""), "off by default");
        assert!(!beer_in("[picture]\nray_reconstruction = on\n"));
        assert!(beer_in("[picture]\nbeer_rr = on\n"));
        assert!(beer_in("[picture]\nbeer_rr = 1\n"));
        assert!(!beer_in("[picture]\nbeer_rr = on\nbeer_rr = off\n"), "the last valid choice wins");
        assert!(beer_in("[picture]\nbeer_rr = on\nbeer_rr = maybe\n"), "an unknown value is passed over");
        assert!(!beer_in("[picture]\nbeer_rr = default\n"));
        assert!(!beer_in("; beer_rr = on\n"));
    }

    #[test]
    fn the_beer_variable_names_the_mode_or_turns_it_off() {
        let def = SETTINGS.iter().find(|s| s.target == Target::BeerRr).unwrap();
        for (text, value) in [("beer", Some(1.0)), (" Beer ", Some(1.0)), ("off", Some(0.0)), ("0", Some(0.0)), ("hooks", None)] {
            assert_eq!(env_value(def, text), value, "{text}");
        }
    }

    #[test]
    fn neural_rendering_is_off_by_default() {
        let def = SETTINGS.iter().find(|setting| setting.target == Target::NeuralRendering).unwrap();
        assert_eq!(def.key, "neural_rendering");
        assert_eq!(def.target.layer_default(), Some("off"));
        assert_eq!(def.choices[0].text, "off");
        assert_eq!(def.choices[2].text, larp_game::settings::NR_FORCE);
        assert_eq!(def.env, Some("LARP_NEURAL_RENDERING"));
        assert_eq!(parse(def, "default"), Some(None));
        assert_eq!(parse(def, "off"), Some(Some(0)));
        assert_eq!(parse(def, "on"), Some(Some(1)));
        assert_eq!(parse(def, "force on"), Some(Some(2)));
        assert_eq!(parse(def, "2"), Some(Some(2)));
        assert_eq!(parse(def, "unknown"), None);
        assert_eq!(env_value(def, "off"), Some(0.0));
        assert_eq!(env_value(def, "on"), Some(1.0));
        assert_eq!(env_value(def, "force on"), Some(2.0));
        assert_eq!(env_value(def, "force"), Some(2.0));
        assert_eq!(env_value(def, "2"), Some(2.0));
        assert_eq!(env_value(def, "maybe"), None);
    }

    #[test]
    fn neural_rendering_resolution_defaults_to_70_percent() {
        let def = SETTINGS.iter().find(|setting| setting.target == Target::NeuralRenderingScale).unwrap();
        assert_eq!(def.key, "neural_rendering_scale");
        assert_eq!(def.target.layer_default(), Some("70%"));
        for (text, scale) in [("100%", 1.0), ("75%", 0.75), ("60%", 0.6), ("50%", 0.5), ("25%", 0.25)] {
            let pick = parse(def, text).unwrap().expect("one of the choices");
            assert_eq!(def.choices[pick].value, scale);
        }
        assert_eq!(parse(def, "0.75"), parse(def, "75%"), "a number names its choice too");
        assert_eq!(parse(def, "0.25"), Some(Some(0)));
        assert_eq!([parse(def, "20%"), parse(def, "62%")], [None, None]);
        let opts = options(Path::new("settings.ini"), &file::File::parse(""));
        let opt = opts.iter().find(|o| o.def.target == Target::NeuralRenderingScale).unwrap();
        let text = |percent| opt.text(parse(def, percent).unwrap());
        assert_eq!([opt.text(None), text("70%"), text("65%")], ["default (70% Quality)", "70% Quality", "65%"]);
    }

    #[test]
    fn draw_scale_defaults_to_100_percent_and_allows_explicit_overrides() {
        assert_eq!(DEFAULT_DRAW_SCALE, 1.0);
        let read = |text: &str| {
            let mut opts = options(Path::new("settings.ini"), &file::File::parse(text));
            if let Some(opt) = opts.iter_mut().find(|o| o.def.target == Target::DrawScale) {
                opt.env = None;
            }
            draw_scale_value(&opts)
        };
        assert_eq!(read(""), None);
        assert_eq!(read("draw_scale = default\n"), None);
        assert_eq!(read("draw_scale = 100%\n"), None);
        assert_eq!(read("draw_scale = 125%\n"), Some(1.25));
        assert_eq!(read("draw_scale = 150%\n"), Some(1.50));
        assert_eq!(read("draw_scale = 80%\n"), Some(0.80));
    }

    #[test]
    fn ultra_safety_clamps_hold_broken_tiers_and_honor_opt_outs() {
        // Hair is shadowed in the sun (`apps/larp` `hair.rs`): every level goes through
        assert_eq!(clamp_ultra_setting("rt_directional_shadows", Some(3.0), Some(0.0), false, false, false, false, false), Some(3.0));
        // shadow_soft_shadows and directional_shadow_quality pass through by default
        assert_eq!(clamp_ultra_setting("shadow_soft_shadows", None, Some(2.0), false, false, false, false, false), None);
        assert_eq!(clamp_ultra_setting("shadow_soft_shadows", Some(3.0), Some(2.0), false, false, false, false, false), Some(3.0));
        assert_eq!(clamp_ultra_setting("directional_shadow_quality", None, Some(2.0), false, false, false, false, false), None);
        assert_eq!(clamp_ultra_setting("directional_shadow_quality", Some(3.0), Some(2.0), false, false, false, false, false), Some(3.0));
        // Opt-in clamps hold shadow_soft_shadows at Low (0.0) and directional_shadow_quality at Medium (1.0)
        assert_eq!(clamp_ultra_setting("shadow_soft_shadows", None, Some(2.0), false, true, false, false, false), Some(0.0));
        assert_eq!(clamp_ultra_setting("shadow_soft_shadows", Some(3.0), Some(0.0), false, true, false, false, false), Some(0.0));
        assert_eq!(clamp_ultra_setting("directional_shadow_quality", None, Some(2.0), true, false, false, false, false), Some(1.0));
        assert_eq!(clamp_ultra_setting("directional_shadow_quality", Some(3.0), Some(1.0), true, false, false, false, false), Some(1.0));
        // tree_quality, imposter_quality, alpha_transmission held at retail title value
        assert_eq!(clamp_ultra_setting("tree_quality", Some(3.0), Some(1.0), false, false, false, false, false), Some(1.0));
        assert_eq!(clamp_ultra_setting("imposter_quality", Some(3.0), Some(1.0), false, false, false, false, false), Some(1.0));
        assert_eq!(clamp_ultra_setting("alpha_transmission", Some(3.0), Some(2.0), false, false, false, false, false), Some(2.0));
        // rt_local_shadows is mended (issue #2806): every level goes through
        assert_eq!(clamp_ultra_setting("rt_local_shadows", Some(3.0), Some(0.0), false, false, false, false, false), Some(3.0));
        // Opt-outs release each clamp
        assert_eq!(clamp_ultra_setting("tree_quality", Some(3.0), Some(1.0), false, false, true, false, false), Some(3.0));
        assert_eq!(clamp_ultra_setting("imposter_quality", Some(3.0), Some(1.0), false, false, true, false, false), Some(3.0));
        assert_eq!(clamp_ultra_setting("alpha_transmission", Some(3.0), Some(2.0), false, false, false, true, false), Some(3.0));
    }

    #[test]
    fn shadow_clamp_env_helpers_default_pass_through_and_honor_opt_ins() {
        assert!(!soft_shadows_clamped(None, None));
        assert!(!soft_shadows_clamped(Some("0"), Some("1")));
        assert!(soft_shadows_clamped(Some("1"), None));
        assert!(soft_shadows_clamped(Some(" true "), None));
        assert!(soft_shadows_clamped(None, Some("0")));
        assert!(soft_shadows_clamped(None, Some(" off ")));

        assert!(!sun_shadows_clamped(None, None));
        assert!(!sun_shadows_clamped(Some("0"), Some("1")));
        assert!(sun_shadows_clamped(Some("1"), None));
        assert!(sun_shadows_clamped(Some("on"), None));
        assert!(sun_shadows_clamped(None, Some("0")));
        assert!(sun_shadows_clamped(None, Some("false")));
    }

    #[test]
    fn better_trees_are_asked_for_by_high_and_above() {
        let asked = |text: &str| {
            let file = file::File::parse(&format!("[picture]\n{text}"));
            let mut opts = options(Path::new("settings.ini"), &file);
            opts.iter_mut().for_each(|o| o.env = None);
            trees_above(&opts)
        };
        assert!(!asked("") && !asked("tree_quality = medium\n") && !asked("imposter_quality = low\n"));
        assert!(asked("tree_quality = high\n") && asked("imposter_quality = ultra\n"));
    }

    #[test]
    fn the_object_distance_is_held_only_where_a_setting_asks_for_it() {
        let wanted = |text: &str, title: Option<f64>| {
            let file = file::File::parse(&format!("[picture]\n{text}"));
            let mut opts = options(Path::new("settings.ini"), &file);
            opts.iter_mut().for_each(|o| o.env = None);
            opts.iter_mut().find(|o| o.def.key == "lod_scale").unwrap().title = title;
            lod_scale_wanted(&opts, draw_scale_value(&opts))
        };
        // Nothing asked: the title's own, whatever it is.
        assert_eq!(wanted("", Some(1.0)), None);
        assert_eq!(wanted("draw_scale = 100%\n", Some(1.0)), None);
        // By the draw distance from the title's own value, never without one.
        assert_eq!(wanted("draw_scale = 150%\n", Some(1.0)), Some(1.5));
        assert_eq!(wanted("draw_scale = 80%\n", Some(1.0)), Some(0.8));
        // Not under half of its own, but where the title's own is less, or it is written so.
        assert_eq!(wanted("draw_scale = 40%\n", Some(1.0)), Some(0.5));
        assert_eq!(wanted("draw_scale = 50%\n", Some(0.75)), Some(0.5));
        assert_eq!(wanted("draw_scale = 40%\n", Some(0.4)), Some(0.4));
        assert_eq!(wanted("draw_scale = 40%\nlod_scale = 0.25\n", Some(1.0)), Some(0.25));
        assert_eq!(wanted("draw_scale = 150%\n", None), None);
        assert_eq!(wanted("draw_scale = 150%\n", Some(0.0)), None);
        // Written by itself it goes first.
        assert_eq!(wanted("draw_scale = 150%\nlod_scale = 2\n", Some(1.0)), Some(2.0));

        let [one, more, less] = [1.0f32, 1.5, 0.75].map(f32::to_bits);
        // Ours over the title's, again each time the title has put its own there.
        assert_eq!(lod_scale_step(more, one, 0, 0), (Some(more), one));
        assert_eq!(lod_scale_step(more, more, more, one), (None, one));
        assert_eq!(lod_scale_step(more, one, more, one), (Some(more), one));
        assert_eq!(lod_scale_step(more, 0, more, one), (Some(more), one));
        // Another of ours over ours: the title's own is still the one before.
        assert_eq!(lod_scale_step(less, more, more, one), (Some(less), one));
        // Nothing asked any more: the title's own again, once, and only over ours.
        assert_eq!(lod_scale_step(0, less, less, one), (Some(one), one));
        assert_eq!(lod_scale_step(0, more, less, one), (None, more));
        assert_eq!(lod_scale_step(0, one, 0, one), (None, one));
    }

    #[test]
    fn gi_ultra_clamps_to_high_unless_opted_in() {
        assert!(!gi_ultra_allowed(None));
        assert!(!gi_ultra_allowed(Some("0")));
        assert!(!gi_ultra_allowed(Some("false")));
        assert!(gi_ultra_allowed(Some("1")));
        assert!(gi_ultra_allowed(Some(" 1 ")));
        assert_eq!(clamp_gi_ultra(Some(3.0), Some(2.0), false), Some(2.0));
        assert_eq!(clamp_gi_ultra(None, Some(3.0), false), Some(2.0));
        assert_eq!(clamp_gi_ultra(Some(2.0), Some(2.0), false), Some(2.0));
        assert_eq!(clamp_ultra_setting("global_illumination_quality", Some(3.0), Some(2.0), false, false, false, false, false), Some(2.0));
        assert_eq!(clamp_gi_ultra(Some(3.0), Some(2.0), true), Some(3.0));
        assert_eq!(clamp_ultra_setting("global_illumination_quality", Some(3.0), Some(2.0), false, false, false, false, true), Some(3.0));
    }

    #[test]
    fn buggy_untested_graphics_settings_are_held_off_unless_opted_in() {
        // Screen-space sun shadows held at 0 by default (prevents shadow clipping on cars/peds/edges).
        assert_eq!(clamp_buggy_untested("directional_screen_space_shadow_quality", Some(2.0), Some(0.0), false, false, false, false), Some(0.0));
        assert_eq!(clamp_buggy_untested("directional_screen_space_shadow_quality", None, Some(2.0), false, false, false, false), Some(0.0));
        assert_eq!(clamp_buggy_untested("directional_screen_space_shadow_quality", Some(0.0), Some(0.0), false, false, false, false), Some(0.0));
        assert_eq!(clamp_buggy_untested("directional_screen_space_shadow_quality", None, Some(0.0), false, false, false, false), None);
        assert_eq!(clamp_buggy_untested("directional_screen_space_shadow_quality", Some(2.0), Some(0.0), true, false, false, false), Some(2.0));

        // VRS held at off by default.
        assert_eq!(clamp_buggy_untested("vrs_enabled", Some(1.0), Some(0.0), false, false, false, false), Some(0.0));
        assert_eq!(clamp_buggy_untested("vrs_enabled", None, Some(1.0), false, false, false, false), Some(0.0));
        assert_eq!(clamp_buggy_untested("vrs_enabled", Some(1.0), Some(0.0), false, true, false, false), Some(1.0));

        // Tree tessellation held at off by default, even if an older settings.ini requested on.
        assert_eq!(effective_block_value("tree_tessellation_enabled", None, Some(1.0)), Some(0.0));
        assert_eq!(effective_block_value("tree_tessellation_enabled", Some(1.0), Some(1.0)), Some(0.0));
        assert_eq!(effective_block_value("tree_tessellation_enabled", Some(0.0), Some(1.0)), Some(0.0));
        assert_eq!(clamp_buggy_untested("tree_tessellation_enabled", Some(1.0), Some(1.0), false, false, true, false), Some(1.0));

        // Unclamped volumetric raymarch held at off by default under DLSS.
        assert_eq!(clamp_buggy_untested("volumetrics_raymarch_resolution_unclamped", Some(1.0), Some(0.0), false, false, false, false), Some(0.0));
        assert_eq!(clamp_buggy_untested("volumetrics_raymarch_resolution_unclamped", Some(1.0), Some(0.0), false, false, false, true), Some(1.0));
    }

    #[test]
    fn force_async_compute_off_holds_block_field_off_when_expanded_workers_active() {
        assert_eq!(effective_block_value_with("async_compute_enabled", None, Some(1.0), false), None);
        assert_eq!(effective_block_value_with("async_compute_enabled", Some(1.0), Some(1.0), false), Some(1.0));
        assert_eq!(effective_block_value_with("async_compute_enabled", None, Some(1.0), true), Some(0.0));
        assert_eq!(effective_block_value_with("async_compute_enabled", Some(1.0), Some(1.0), true), Some(0.0));
        assert_eq!(effective_block_value_with("async_compute_enabled", Some(0.0), Some(1.0), true), Some(0.0));
    }

    #[test]
    fn lens_flares_min_div_matches_issue_129_table() {
        assert_eq!(lens_flares_min_div((1280, 720), true), 2);
        assert_eq!(lens_flares_min_div((1920, 1080), true), 2);
        assert_eq!(lens_flares_min_div((2560, 1440), true), 3);
        assert_eq!(lens_flares_min_div((3440, 1440), true), 3);
        assert_eq!(lens_flares_min_div((3840, 2160), true), 3);
        assert_eq!(lens_flares_min_div((1920, 1080), false), 2);
        assert_eq!(lens_flares_min_div((2560, 1440), false), 2);
        assert_eq!(lens_flares_min_div((3840, 2160), false), 3);
    }

    #[test]
    fn clamp_lens_flares_enforces_floor_relaxes_and_respects_opt_out() {
        let key = "lens_flares_screen_res_div_exponent";
        // Clamps engine default (None + title=2.0) and explicit lower choices up to min_div.
        assert_eq!(clamp_lens_flares(key, None, Some(2.0), Some((2560, 1440)), true, false), Some(3.0));
        assert_eq!(clamp_lens_flares(key, Some(0.0), Some(2.0), Some((3840, 2160)), true, false), Some(3.0));
        assert_eq!(clamp_lens_flares(key, Some(1.0), Some(2.0), Some((1920, 1080)), true, false), Some(2.0));
        // Preserves coarser user values.
        assert_eq!(clamp_lens_flares(key, Some(4.0), Some(2.0), Some((3840, 2160)), true, false), Some(4.0));
        // Relaxes cleanly when external upscaler is off at 1440p.
        assert_eq!(clamp_lens_flares(key, None, Some(2.0), Some((2560, 1440)), false, false), None);
        // Opt-out disables the dynamic floor completely.
        assert_eq!(clamp_lens_flares(key, Some(0.0), Some(2.0), Some((3840, 2160)), true, true), Some(0.0));
        assert_eq!(clamp_lens_flares(key, None, Some(2.0), Some((3840, 2160)), true, true), None);
        // Unknown output passes through unchanged.
        assert_eq!(clamp_lens_flares(key, None, Some(2.0), None, true, false), None);
    }
}
