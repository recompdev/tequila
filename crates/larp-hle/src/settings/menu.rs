// Adapted from VODKA v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later
//! The settings menu over the game: toggled with F10, driven by a pad's
//! d-pad or left stick, A and B and the shoulders, or by the keyboard's
//! arrows, Enter, Escape, Tab and the page keys (`crate::modules::gameinput`
//! gives the buttons held at each of its polls). The menu takes the input
//! while open and through release of the closing press. Other held inputs
//! can delay handoff only briefly. Drawn by `larp_gpu::overlay`.

mod click;
mod fov;

use std::time::{Duration, Instant};

use larp_game::settings::{
    Choice, LIVE_PICTURE, LiveControl, LivePicture, PRESENTATION_SETTINGS,
    PresentationTarget, Setting, Target, When,
};
use larp_gpu::dlss;
use larp_gpu::overlay::{self, Band, Panel, Row, Span, Tone, advisor};

use crate::modules::gameinput::{PadControl, mnk};
use crate::vehicle::AutoCenterMode;

use super::{Pick, QUEUED, State, file, save_choice, state};

/// The menu's actions, as bits of what is held.
pub const UP: u32 = 1;
pub const DOWN: u32 = 2;
pub const LEFT: u32 = 4;
pub const RIGHT: u32 = 8;
pub const CONFIRM: u32 = 0x10;
pub const BACK: u32 = 0x20;
pub const PREV_PAGE: u32 = 0x40;
pub const NEXT_PAGE: u32 = 0x80;
pub const TOGGLE: u32 = 0x100;
/// Its key (F7) switches the `first_person` option even when the menu is closed.
pub const FIRST_PERSON: u32 = 0x200;
/// Keep each host slot and the selected HID input distinct from Escape
/// until we compute navigation edges. Only the closing sources get a hold.
pub(crate) const PAD_BACK: u32 = 0x400;
pub(crate) const BACK_PADS: usize = 5;
pub(crate) const SCRIPT_BACK: u32 = PAD_BACK << BACK_PADS;
const BACK_SOURCES: u32 = BACK | SCRIPT_BACK | (((1 << BACK_PADS) - 1) * PAD_BACK);

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BackPads {
    pub held: u32,
    pub ids: [u64; BACK_PADS],
}

const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(90);
/// Bound the wait for neutral input after closing (#1078, @oVolkra's #1118).
const SWALLOW_MAX: Duration = Duration::from_secs(2);

const COLUMNS: u16 = 76;
/// Options shown at once; the list scrolls past them.
const VISIBLE: usize = 14;
const LABEL_AT: u16 = 2;
const VALUE_AT: u16 = 34;
const WHEN_AT: u16 = 60;
/// Rows of the selected option's description.
const ABOUT_ROWS: usize = 2;
/// Rows of when its change takes effect.
const EFFECT_ROWS: usize = 2;

const DISPLAY_PAGE: usize = 0;
const UPSCALING_PAGE: usize = 1;
const RAY_TRACING_PAGE: usize = 2;
/// The light and reflection estimates (`larp_gpu::estimate`).
const LIGHT_PAGE: usize = 3;
const HDR_FX_PAGE: usize = 4;
const CAMERA_WORLD_PAGE: usize = 5;
const QUALITY_PAGE: usize = 6;
const TEXTURES_LOD_PAGE: usize = 7;
const INTERFACE_PAGE: usize = 8;
const CONTROLS_PAGE: usize = 9;
const PAGE_COUNT: usize = 10;
const PAGE_NAMES: [&str; PAGE_COUNT] = [
    "Display",
    "Upscaling",
    "Ray Tracing",
    "Advanced Lighting",
    "HDR & FX",
    "Camera & World",
    "Quality",
    "Textures & LOD",
    "Interface",
    "Controls",
];

fn panel_tabs() -> Vec<String> {
    PAGE_NAMES.into_iter().map(str::to_owned).collect()
}

const AIM_SENS_STEPS: &[f32] = &[
    0.0004, 0.0006, 0.0008, 0.0010, 0.0012, 0.0015, 0.0018, 0.0022, 0.0026, 0.0030, 0.0040, 0.0050,
    0.0060,
];

const STICK_SENS_STEPS: &[f32] = &[0.045, 0.075, 0.100, 0.135, 0.175, 0.220, 0.280, 0.350];

#[derive(Clone, Copy, Debug)]
enum ControlRow {
    AimSensitivity,
    StickSensitivity,
    InvertY,
    SprintMode,
    KeyboardDriving,
    VehicleAutoCenter,
    NativeActions,
    WheelWeaponSwitch,
    AutoPadLayout,
    PromptStyle,
    Pad(PadControl),
    Bind(usize),
    ResetDefaults,
}

fn control_rows() -> Vec<ControlRow> {
    let mut rows = vec![
        ControlRow::AimSensitivity,
        ControlRow::StickSensitivity,
        ControlRow::InvertY,
        ControlRow::SprintMode,
        ControlRow::KeyboardDriving,
        ControlRow::VehicleAutoCenter,
        ControlRow::NativeActions,
        ControlRow::WheelWeaponSwitch,
        ControlRow::AutoPadLayout,
        ControlRow::PromptStyle,
    ];
    rows.extend(PadControl::ALL.map(ControlRow::Pad));
    for i in 0..mnk::CONTROLS.len() {
        rows.push(ControlRow::Bind(i));
    }
    rows.push(ControlRow::ResetDefaults);
    rows
}

fn nearest_idx(steps: &[f32], cur: f32) -> usize {
    steps
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - cur).abs().total_cmp(&(*b - cur).abs()))
        .map_or(0, |(i, _)| i)
}

#[derive(Debug)]
struct Rebind {
    control_idx: usize,
    /// Wait for the Enter/A press that started rebinding to be released first.
    wait_release: bool,
    /// A key already down when capture starts is not the player's next press.
    ignored: Vec<u8>,
}

impl Rebind {
    fn next_key(&mut self, raw_vks: &[u8]) -> Option<u8> {
        self.ignored.retain(|key| raw_vks.contains(key));
        let mut fresh = raw_vks.iter().copied().filter(|vk| *vk != 0 && !self.ignored.contains(vk));
        fresh.clone().find(|&vk| !matches!(vk, 0x10..=0x12 | 0xA0..=0xA5)).or_else(|| fresh.next())
    }
}

struct CloseHold {
    /// Only closing buttons held continuously since close can outlast the deadline.
    sources: u32,
    deadline: Instant,
}

// Adapted from larp-more-better v0.7.0, GPL-3.0-or-later (862f596).
// settings::install builds Menu after applying the saved screen effects.
// Keep the composite masks in the shader even for a launch with vignette=off.
// The first input poll has the installed options and can set their strength.
#[derive(PartialEq)]
enum Vignette {
    LaunchOnly,
    Pending,
    Live,
    Preview(f32),
}

fn picture() -> &'static LivePicture {
    LIVE_PICTURE.get_or_init(LivePicture::default)
}

impl Vignette {
    fn initial() -> Self {
        if picture().vignette.is_some() {
            larp_gpu::shader_cache::ask_vignette(true);
            Self::Pending
        } else {
            Self::LaunchOnly
        }
    }

    fn controls(&self, key: &str) -> bool {
        key == "vignette" && *self != Self::LaunchOnly
    }

    fn apply(choice: Option<f64>) {
        larp_gpu::reno4::master_vignette(choice != Some(0.0));
        if let Some(control) = picture().vignette {
            (control.write)(choice);
        }
    }

    fn strength() -> f32 {
        (picture().vignette.expect("live vignette").read)()
    }

    fn cancel(&mut self) {
        if let Self::Preview(original) = *self {
            Self::apply(Some(f64::from(original)));
            *self = Self::Live;
        }
    }
}

pub(super) struct Menu {
    open: bool,
    page: usize,
    /// Per page: the option the cursor is on and the first one shown.
    cursor: [usize; PAGE_COUNT],
    top: [usize; PAGE_COUNT],
    /// While a value is being chosen: its index in the option's picks
    /// (0 the default on settings pages).
    edit: Option<usize>,
    // Session-only choices have no Target in the settings.ini dispatcher.
    rr_mode: Pick,
    rr_preset: Pick,
    /// Original value, including off-grid launch overrides, until Enter.
    preview: Option<(Visual, f64)>,
    reno4_before_preview: Option<(Target, Option<f64>)>,
    vignette: Vignette,
    /// Present only while the FOV row is visible on HDR & FX.
    slider: Option<fov::Slider>,
    /// While listening for a key or Mouse1..Mouse5 click to rebind.
    rebind: Option<Rebind>,
    /// What was held at the last poll.
    held: u32,
    back_ids: [u64; BACK_PADS],
    /// The direction repeating and when it repeats next.
    repeat: Option<(u32, Instant)>,
    swallow: Option<CloseHold>,
    /// A line for the next panel (status / feedback note).
    note: Option<String>,
    /// The advisor's generation the `Limiter:` row was drawn at
    /// (`larp_gpu::overlay::advisor::generation`).
    limiter_seen: u64,
    /// Left and right mouse buttons at the last poll (clicks on rows and tabs).
    mouse_held: [bool; 2],
    /// The key for neural rendering (F3) was down at the last poll.
    neural_held: bool,
}

impl Default for Menu {
    fn default() -> Self {
        // settings::install runs before the first title block. Resolve the active
        // backend on every TAA apply so a later fallback restores the saved 0.
        larp_game::settings::set_external_upscaler_query(|| dlss::wanted() && dlss::answers());
        Self {
            open: false,
            page: DISPLAY_PAGE,
            cursor: [0; PAGE_COUNT],
            top: [0; PAGE_COUNT],
            edit: None,
            rr_mode: None,
            rr_preset: None,
            preview: None,
            reno4_before_preview: None,
            vignette: Vignette::initial(),
            slider: None,
            rebind: None,
            held: 0,
            back_ids: [0; BACK_PADS],
            repeat: None,
            swallow: None,
            note: None,
            limiter_seen: 0,
            mouse_held: [false; 2],
            neural_held: false,
        }
    }
}

/// Explicit category assignment for Classic F10. Returns `None` for unknown keys.
fn category_of_key(key: &str) -> Option<usize> {
    Some(match key {
        // Display
        "resolution" | "display_mode" | "frame_rate" | "sync_interval" | "scaling_mode" => DISPLAY_PAGE,
        // Upscaling
        "upscaler" | "upscaler_mode" | "fsr_version" | "upscaler_sharpener" | "upscaler_sharpening"
        | "frame_generation" | "frame_generator" | "reflex" | "frame_warp" | "frame_warp_reach"
        | "neural_rendering" | "neural_rendering_scale" | "nr_intensity" | "nr_structure"
        | "nr_tone" | "nr_skin" | "nr_preset" | "nr_style" => UPSCALING_PAGE,
        // Ray Tracing
        "ray_reconstruction" | "beer_rr" | "full_reflections" | "rt_directional_shadows"
        | "rt_local_shadows" | "rt_lod_light_shadows" | "rt_dynamic_shadows" => RAY_TRACING_PAGE,
        // HDR & FX
        "hdr" | "hdr_peak_brightness" | "hdr_black_level" | "hdr_brightness" | "hdr_paper_white"
        | "hdr_ui_nits" | "hdr_tonemap" | "reno4_peak_nits" | "hdr_game_nits" | "hdr_gamut_target"
        | "hdr_exposure" | "hdr_highlights" | "hdr_shadows" | "hdr_contrast" | "hdr_saturation"
        | "hdr_blowout" | "hdr_black_floor" | "hdr_grade_strength" | "hdr_scotopic_shift"
        | "hdr_local_exposure_shadow" | "hdr_local_exposure_highlight" | "hdr_local_exposure_detail"
        | "hdr_bloom" | "hdr_lens_flares" | "hdr_dynamic_gradient" | "hdr_vignette"
        | "gamma" | "depth_of_field" | "vignette" | "aim_vignette" | "dark_edges" | "heat_haze"
        | "yellow_filter" | "motion_blur" | "motion_blur_limit" | "motion_blur_scale" | "taa"
        | "rain_fix" => HDR_FX_PAGE,
        // Advanced Lighting
        "advanced_lighting" | "light_estimate" | "light_estimate_intensity" | "light_estimate_probes" | "light_estimate_stability"
        | "light_estimate_lamps" | "reflection_estimate" | "reflection_estimate_intensity"
        | "reflection_estimate_indoors" | "reflection_estimate_outdoors" | "reflection_estimate_fill"
        | "reflection_estimate_glass" | "reflection_estimate_glass_sky" | "reflection_estimate_misses" | "reflection_estimate_sky"
        | "light_limit_smoke" | "light_limit_fog" | "light_limit_dark_rooms" | "sun_shadow_layers" => LIGHT_PAGE,
        // Camera & World
        "first_person" | "first_person_fov" | "third_person_fov" | "draw_scale" | "crowd_density" | "traffic_density"
        | "texture_detail" => CAMERA_WORLD_PAGE,
        // Quality
        "desired_fps" | "graphics_quality_preset" | "directional_shadow_quality"
        | "global_illumination_quality" | "lighting_quality" | "local_shadow_quality"
        | "mirror_quality" | "particle_quality" | "reflection_quality"
        | "subsurface_scatter_quality" | "tessellation" | "volumetrics_quality" | "water_quality"
        | "async_compute_enabled" | "alpha_transmission" | "bvh_quality" | "decal_quality"
        | "deepsurface_quality" | "directional_screen_space_shadow_quality" | "pom_quality"
        | "shadow_alpha_shadow_quality" | "shadow_alpha_tinted_shadows" | "shadow_grass_shadows"
        | "shadow_long_shadows" | "shadow_particle_shadows" | "shadow_soft_shadows"
        | "sharpen_intensity" | "ssro_sample_count" | "transfer_queues_enabled"
        | "volumetrics_lighting_quality" | "volumetrics_raymarch_resolution_unclamped"
        | "water_lighting_quality" | "water_reflection_res_x" | "water_reflection_res_y"
        | "water_reflection_ssr" | "water_simulation_quality"
        | "water_surface_wave_sim_quality" | "water_tessellation_quality"
        | "world_height_shadow_quality" | "map_msaa" | "vrs_enabled" | "timecycle_quality"
        | "lens_flares_screen_res_div_exponent" => QUALITY_PAGE,
        // Textures & LOD
        "texture_quality" | "texture_streaming_quality" | "tex_lod_scale_global"
        | "tex_lod_scale_mat_high" | "tex_lod_scale_mat_med" | "tex_lod_scale_mat_low"
        | "tex_lod_scale_buildings" | "tex_lod_scale_objects" | "tex_lod_scale_hd"
        | "tex_lod_scale_orphan_hd" | "tex_lod_scale_lod" | "tex_lod_scale_slod1"
        | "tex_lod_scale_slod2" | "tex_lod_scale_slod3" | "tex_lod_scale_slod4"
        | "max_tex_upgrades_per_frame" | "manual_mip_bias" | "ped_max_texture_quality"
        | "ped_prop_max_texture_quality" | "vehicle_max_texture_quality" | "vehicle_hd_count"
        | "vehicle_lod_bias" | "weapon_max_texture_quality" | "hair_gpu_memory_budget"
        | "hair_simulation_quality" | "fur_display_quality" | "tree_quality"
        | "tree_tessellation_enabled" | "imposter_quality" | "grass_lod" | "lod_scale"
        | "small_cull_threshold" | "damage_models_enabled" | "decoration_resolution_shift" => TEXTURES_LOD_PAGE,
        // Interface
        "f10_style" | "panel_scale" | "panel_opacity" | "panel_corner" | "perf_alerts" | "hud_placement" => INTERFACE_PAGE,
        _ => return None,
    })
}

/// Split settings across the 10 Classic F10 categories. Unknown future keys default to Display.
fn category_page(key: &str) -> usize {
    category_of_key(key).unwrap_or(DISPLAY_PAGE)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Saved(usize),
    Visual(Visual),
    Reno4Reset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Visual {
    RrMode,
    RrPreset,
    Exposure,
    Peak,
    Brightness,
    Mapper,
}

const BRIGHTNESS: &[Choice] = &[
    Choice {
        text: "0.25x",
        value: 0.25,
    },
    Choice {
        text: "0.50x",
        value: 0.50,
    },
    Choice {
        text: "0.75x",
        value: 0.75,
    },
    Choice {
        text: "0.875x",
        value: 0.875,
    },
    Choice {
        text: "1.00x",
        value: 1.0,
    },
    Choice {
        text: "1.125x",
        value: 1.125,
    },
    Choice {
        text: "1.25x",
        value: 1.25,
    },
    Choice {
        text: "1.50x",
        value: 1.50,
    },
    Choice {
        text: "1.75x",
        value: 1.75,
    },
    Choice {
        text: "2.00x",
        value: 2.0,
    },
    Choice {
        text: "2.50x",
        value: 2.5,
    },
    Choice {
        text: "3.00x",
        value: 3.0,
    },
    Choice {
        text: "3.50x",
        value: 3.5,
    },
    Choice {
        text: "4.00x",
        value: 4.0,
    },
];

const MAPPERS: &[Choice] = &[
    Choice {
        text: "Bypass",
        value: -1.0,
    },
    Choice {
        text: "Game",
        value: 0.0,
    },
    Choice {
        text: "RenoDRT",
        value: 1.0,
    },
    Choice {
        text: "ACES",
        value: 2.0,
    },
    Choice {
        text: "DICE",
        value: 3.0,
    },
    Choice {
        text: "Reinhard",
        value: 4.0,
    },
    Choice {
        text: "RenoDX",
        value: 5.0,
    },
    Choice {
        text: "PsychoV-22",
        value: 6.0,
    },
];

const PEAKS: &[Choice] = &[
    Choice {
        text: "Display",
        value: 0.0,
    },
    Choice {
        text: "100",
        value: 100.0,
    },
    Choice {
        text: "200",
        value: 200.0,
    },
    Choice {
        text: "300",
        value: 300.0,
    },
    Choice {
        text: "400",
        value: 400.0,
    },
    Choice {
        text: "500",
        value: 500.0,
    },
    Choice {
        text: "600",
        value: 600.0,
    },
    Choice {
        text: "700",
        value: 700.0,
    },
    Choice {
        text: "800",
        value: 800.0,
    },
    Choice {
        text: "900",
        value: 900.0,
    },
    Choice {
        text: "1000",
        value: 1000.0,
    },
    Choice {
        text: "1200",
        value: 1200.0,
    },
    Choice {
        text: "1400",
        value: 1400.0,
    },
    Choice {
        text: "1500",
        value: 1500.0,
    },
    Choice {
        text: "1600",
        value: 1600.0,
    },
    Choice {
        text: "2000",
        value: 2000.0,
    },
    Choice {
        text: "3000",
        value: 3000.0,
    },
    Choice {
        text: "4000",
        value: 4000.0,
    },
    Choice {
        text: "10000",
        value: 10000.0,
    },
];

fn presentation(target: PresentationTarget) -> &'static Setting<PresentationTarget> {
    PRESENTATION_SETTINGS
        .iter()
        .find(|d| d.target == target)
        .expect("presentation setting")
}

impl Visual {
    fn details(self) -> (&'static str, &'static str, &'static [Choice]) {
        let (label, target) = match self {
            Self::RrMode => ("RR Mode", PresentationTarget::RrScale),
            Self::RrPreset => ("RR Preset", PresentationTarget::RrPreset),
            Self::Exposure => ("Exposure (EV)", PresentationTarget::Exposure),
            Self::Brightness => {
                return (
                    "HDR Brightness Multiplier",
                    "Scale HDR scene exposure from 0.25x to 4x. The highlight limit and HUD brightness stay the same.",
                    BRIGHTNESS,
                );
            }
            Self::Peak => {
                return (
                    "HDR Peak Nits",
                    "Set the highlight limit for HDR tone mapping. Display follows the reported peak.",
                    PEAKS,
                );
            }
            Self::Mapper => {
                return (
                    "HDR Tone Mapper",
                    "Choose a highlight curve for HDR10. Bypass uses the original picture without the HDR layer.",
                    MAPPERS,
                );
            }
        };
        let def = presentation(target);
        (label, def.about, def.choices)
    }

    // These two launch overrides win even over the live DLSS setters.
    fn locked(self) -> Option<(&'static str, &'static str)> {
        use std::sync::OnceLock;
        static MODE: OnceLock<Option<String>> = OnceLock::new();
        static PRESET: OnceLock<Option<String>> = OnceLock::new();
        let (slot, def) = match self {
            Self::RrMode => (&MODE, presentation(PresentationTarget::RrScale)),
            Self::RrPreset => (&PRESET, presentation(PresentationTarget::RrPreset)),
            _ => return None,
        };
        let key = def.env?;
        let value = slot.get_or_init(|| {
            let text = std::env::var(key).ok()?.trim().to_ascii_lowercase();
            if let Some(c) = def.choices.iter().find(|c| c.text == text) {
                return Some(c.text.to_owned());
            }
            match self {
                Self::RrMode => text
                    .parse::<f32>()
                    .ok()
                    .filter(|v| (0.33..=1.0).contains(v))
                    .map(|v| format!("{:.1}%", 100.0 * v)),
                Self::RrPreset => match text.as_str() {
                    "default" | "0" => Some("auto".into()),
                    "4" => Some("D".into()),
                    "5" => Some("E".into()),
                    "6" => Some("F".into()),
                    _ => None,
                },
                _ => None,
            }
        });
        Some((key, value.as_deref()?))
    }

    fn control(self) -> Option<LiveControl> {
        match self {
            Self::Exposure => picture().exposure,
            Self::Brightness => picture().brightness,
            Self::Peak => picture().peak,
            Self::Mapper => picture().mapper,
            _ => None,
        }
    }

    fn available(self) -> bool {
        match self {
            Self::RrMode => picture().rr_scale.is_some(),
            Self::RrPreset => picture().rr_preset.is_some(),
            _ => self.control().is_some(),
        }
    }

    fn live_value(self) -> Option<f64> {
        Some(f64::from((self.control()?.read)()))
    }

    fn current(self, menu: &Menu) -> Pick {
        match self {
            Self::RrMode => menu.rr_mode,
            Self::RrPreset => menu.rr_preset,
            _ => {
                let value = self.live_value()?;
                self.details().2.iter().position(|c| c.value == value)
            }
        }
    }

    fn hidden(self, at: usize) -> bool {
        self == Self::RrMode
            && pick(at).is_some_and(|i| self.details().2[i].value == 1.0)
            && !dlss::native_available()
    }

    fn text(self, menu: &Menu, edit: Option<usize>) -> String {
        let label = match edit {
            Some(e) if menu.preview.is_some() || matches!(self, Self::RrMode | Self::RrPreset) => {
                pick(e)
            }
            _ => self.current(menu),
        };
        if let Some(i) = label {
            let choice = self.details().2[i];
            return match self {
                Self::RrPreset if choice.value != 0.0 => choice.text.to_ascii_uppercase(),
                Self::Exposure => format!("{} EV", choice.text),
                Self::Peak if choice.value > 0.0 => format!("{} nits", choice.text),
                _ => choice.text.to_owned(),
            };
        }
        match self {
            Self::RrMode => "Follow upscaler".into(),
            Self::Exposure => format!("{:+.2} EV", self.live_value().expect("available control")),
            Self::Brightness if edit.is_none() || menu.preview.is_none() => {
                format!("{:.3}x", self.live_value().expect("available control"))
            }
            Self::Peak if edit.is_none() || menu.preview.is_none() => {
                format!("{:.0} nits", self.live_value().expect("available control"))
            }
            _ => "Launch default".into(),
        }
    }

    fn apply(self, menu: &mut Menu, choice: Pick) {
        let value = choice.map(|i| self.details().2[i].value);
        match self {
            Self::RrMode => {
                (picture().rr_scale.expect("RR mode"))(value);
                menu.rr_mode = choice;
            }
            Self::RrPreset => {
                (picture().rr_preset.expect("RR preset"))(value.map(|v| v as u32));
                menu.rr_preset = choice;
            }
            _ => self.preview(value),
        }
    }

    fn preview(self, value: Option<f64>) {
        (self.control().expect("only scalar controls preview").write)(value);
    }

    fn adjust(self, menu: &mut Menu, e: usize, act: u32) {
        let choices = self.details().2;
        if act & BACK != 0 {
            cancel_preview(menu);
            menu.edit = None;
        } else if act & CONFIRM != 0 {
            if matches!(self, Self::RrMode | Self::RrPreset) {
                if self.hidden(e) {
                    menu.note =
                        Some("Native mode is unavailable on this profile or backend.".into());
                } else {
                    self.apply(menu, pick(e));
                }
            }
            menu.preview = None;
            menu.edit = None;
        } else if act & DIRECTIONS != 0 {
            let n = choices.len() + 1;
            let back = act & (UP | LEFT) != 0;
            let step = if back { n - 1 } else { 1 };
            let original = self.live_value();
            let mut next = (e + step) % n;
            // A custom launch value may lie between stops. The first
            // arrow moves to the adjacent stop in the requested direction.
            if e == 0
                && menu.preview.is_none()
                && let Some(value) = original
            {
                let below = choices.partition_point(|c| c.value < value);
                next = (below + usize::from(!back)) % n;
            }
            if (self == Self::Exposure && next == 0) || self.hidden(next) {
                next = (next + step) % n;
            }
            menu.edit = Some(next);
            if let Some(old) = original {
                menu.preview.get_or_insert((self, old));
                self.apply(menu, pick(next));
            }
        }
    }
}

fn cancel_preview(menu: &mut Menu) {
    if let Some((target, old)) = menu.reno4_before_preview.take() {
        super::ours(target, old);
    }
    menu.vignette.cancel();
    if let Some((setting, original)) = menu.preview.take() {
        setting.preview(Some(original));
    }
}

/// Insert session controls beside their related settings without changing
/// the title's option indices or the pages' navigation model.
fn on_page(s: &State, page: usize) -> Vec<Entry> {
    let mut rows = Vec::with_capacity(s.opts.len());
    for (i, opt) in s.opts.iter().enumerate() {
        let def = opt.def;
        if def.at_launch() || def.ini_only() {
            continue;
        }
        let target_page = category_page(def.key);
        if target_page != page {
            continue;
        }
        rows.push(Entry::Saved(i));
        if def.target == Target::Reno4(14) {
            rows.push(Entry::Reno4Reset);
        }
        let extra: &[Visual] = match def.key {
            "ray_reconstruction" => &[Visual::RrMode, Visual::RrPreset],
            "hdr_ui_nits" if larp_gpu::hdr::mode() != larp_gpu::hdr::Mode::RenoDx => &[
                Visual::Peak,
                Visual::Mapper,
                Visual::Brightness,
                Visual::Exposure,
            ],
            _ => &[],
        };
        rows.extend(
            extra
                .iter()
                .copied()
                .filter(|v| v.available())
                .map(Entry::Visual),
        );
    }
    rows
}

fn index(pick: Pick) -> usize {
    pick.map_or(0, |i| i + 1)
}

fn pick(index: usize) -> Pick {
    index.checked_sub(1)
}

/// Hide Native when the active profile, output or backend cannot use it.
/// Recheck on confirmation too, in case the backend changed while editing.
fn hidden(def: &larp_game::settings::Setting, index: usize) -> bool {
    matches!(def.target, Target::UpscalerScale)
        && pick(index).is_some_and(|i| def.choices[i].value == 1.0)
        && !larp_gpu::dlss::native_available()
}

/// The next choice from `from` by `step` (1 or `n - 1`) of `n`, past those
/// the menu leaves out.
fn step_choice(def: &larp_game::settings::Setting, from: usize, step: usize, n: usize) -> usize {
    let mut at = from;
    for _ in 0..n {
        at = (at + step) % n;
        if !hidden(def, at) {
            break;
        }
    }
    at
}

/// The menu's share of a poll of the input (without raw keyboard keys).
pub fn input(held: u32, anything: bool) -> bool {
    input_with_keys(held, anything, &[])
}

/// The menu's share of a poll of the input: `held` actions, `anything` pressed,
/// and `raw_vks` (currently held keyboard virtual keys for live key rebinding).
/// Returns true if the title is to get no input from this poll.
pub fn input_with_keys(held: u32, anything: bool, raw_vks: &[u8]) -> bool {
    input_with_pad_ids(held, anything, raw_vks, [0; BACK_PADS]).0
}

/// Return full capture and the individual closing presses still hidden
/// from gameplay together, using the same poll and connection identities.
pub(crate) fn input_with_pad_ids(held: u32, anything: bool, raw_vks: &[u8], ids: [u64; BACK_PADS]) -> (bool, u32) {
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return (false, 0);
    };
    let taken = poll_with_pad_ids(s, held, anything, raw_vks, ids);
    (taken, s.menu.swallow.as_ref().map_or(0, |hold| hold.sources))
}

fn poll_with_pad_ids(s: &mut State, held: u32, anything: bool, raw_vks: &[u8], ids: [u64; BACK_PADS]) -> bool {
    if s.menu.vignette == Vignette::Pending {
        if let Some(opt) = s.opts.iter().find(|o| o.def.key == "vignette") {
            Vignette::apply(opt.written());
        }
        s.menu.vignette = Vignette::Live;
    }
    // Retire a replaced connection permanently, even if it returns during grace.
    // Leave the navigation mask alone so uninterrupted B is still one Back edge.
    if let Some(hold) = &mut s.menu.swallow {
        for (slot, (&old, &new)) in s.menu.back_ids.iter().zip(&ids).enumerate() {
            if old != new {
                hold.sources &= !(PAD_BACK << slot);
            }
        }
    }
    s.menu.back_ids = ids;
    // A press the menu had (a rebind takes any key) must not count once it closes.
    let neural = mnk::own_key_held(mnk::Own::NeuralRendering, raw_vks);
    let neural_pressed = !std::mem::replace(&mut s.menu.neural_held, neural) && neural;
    let taken = poll(s, held, anything, raw_vks);
    // Alt combinations are Windows' own.
    let alt = raw_vks.iter().any(|vk| matches!(vk, 0x12 | 0xA4 | 0xA5));
    if neural_pressed && !taken && !s.menu.open && !alt {
        toggle_neural_rendering(s);
    }
    taken
}

/// Its key: neural rendering on or off at once, saved like the menu's row.
fn toggle_neural_rendering(s: &mut State) {
    let Some(o) = s.opts.iter().position(|o| o.def.target == Target::NeuralRendering) else { return };
    let on = s.opts[o].written().is_none_or(|v| v == 0.0);
    change(s, o, Some(usize::from(on)));
    if (s.opts[o].written().is_some_and(|v| v != 0.0)) == on {
        tracing::info!(on, "settings: neural rendering toggled");
        let key = || mnk::own_keys(mnk::Own::NeuralRendering).first().map_or_else(|| "the key".to_owned(), |&vk| mnk::vk_name(vk));
        let body = if on { dlss::nr::status() } else { format!("Press {} to turn it on again.", key()) };
        neural_toast(if on { "ON" } else { "OFF" }, body);
    } else {
        // The menu is closed: its note would come up at a later, unrelated opening.
        let why = s.menu.note.take().unwrap_or_else(|| "It could not be changed.".to_owned());
        neural_toast("ERROR", why);
    }
}

/// A short notice at the top of the picture. A thread of its own paints it and
/// takes it away; the next one replaces it at once.
fn neural_toast(badge: &'static str, body: String) {
    use std::sync::{OnceLock, mpsc};
    const STAYS: Duration = Duration::from_millis(1800);
    type Said = (&'static str, String);
    static TOASTS: OnceLock<Option<mpsc::Sender<Said>>> = OnceLock::new();
    let toasts = TOASTS.get_or_init(|| {
        let (say, heard) = mpsc::channel::<Said>();
        let shows = move || {
            let mut next = heard.recv().ok();
            while let Some((badge, body)) = next {
                let shown = Panel::try_show_screenshot("NEURAL RENDERING", &body, badge, false);
                let newer = heard.recv_timeout(STAYS);
                drop(shown);
                next = newer.ok().or_else(|| heard.recv().ok());
            }
        };
        std::thread::Builder::new()
            .name("neural-toast".to_owned())
            .spawn(shows)
            .map_err(|error| tracing::warn!(%error, "settings: no notice for neural rendering"))
            .ok()
            .map(|_| say)
    });
    if let Some(toasts) = toasts {
        toasts.send((badge, body)).ok();
    }
}

fn poll(s: &mut State, held: u32, anything: bool, raw_vks: &[u8]) -> bool {
    // Switching between Escape and B without releasing both is still one
    // Back action, but a different button must not prolong the closing press.
    let escape_pressed = held & BACK != 0 && s.menu.held & BACK == 0;
    let mut pressed = held & !s.menu.held & !BACK_SOURCES;
    if held & BACK_SOURCES != 0 && s.menu.held & BACK_SOURCES == 0 {
        pressed |= BACK;
    }
    s.menu.held = held;

    // F10 is reserved even while waiting for Enter/A to go up or capturing
    // a new binding. Neither a stuck key nor a simultaneous click can trap it.
    if pressed & TOGGLE != 0 {
        if s.menu.open {
            close_with(s, TOGGLE);
        } else {
            s.menu.open = true;
            s.menu.swallow = None;
            show(s);
        }
        return true;
    }

    // While listening for a rebind, capture the next keyboard key or Mouse1..Mouse5 click.
    if s.menu.open
        && let Some(rb) = &mut s.menu.rebind
    {
        // A fresh Escape cancels even on the exact poll that releases
        // Enter/A. Otherwise it becomes an ignored key and a later click
        // or keystroke can silently save a binding.
        if rb.wait_release && !escape_pressed {
            mnk::set_capturing_rebind(false);
            let _ = mnk::take_rebind_mouse_vk();
            if held & CONFIRM == 0 {
                rb.wait_release = false;
                rb.ignored.extend_from_slice(raw_vks);
                mnk::set_capturing_rebind(true);
            }
            return true;
        }
        let mouse = mnk::take_rebind_mouse_vk();
        let key_vk = if escape_pressed { Some(0x1b) } else { mouse.or_else(|| rb.next_key(raw_vks)) };
        if let Some(vk) = key_vk {
            mnk::set_capturing_rebind(false);
            let meta = mnk::CONTROLS[rb.control_idx];
            // The next poll uses rising edges against this poll's held mask.
            // The captured key cannot navigate or repeat until pressed again.
            s.menu.rebind = None;
            s.menu.repeat = None;
            if vk == 0x1B /* Esc */ {
                s.menu.note = Some("Rebind cancelled.".to_owned());
            } else if vk == 0x2E /* Delete */ {
                s.menu.note = Some(match mnk::set_binding(meta.key, None) {
                    Ok(path) => format!(
                        "Cleared {} (saved {}).",
                        meta.label,
                        path.file_name().and_then(|n| n.to_str()).unwrap_or("bindings.ini")
                    ),
                    Err(e) => format!("Cleared {}, could not save ({e}).", meta.label),
                });
            } else {
                let name = mnk::vk_name(vk);
                s.menu.note = Some(match mnk::set_binding(meta.key, Some(vk)) {
                    Ok(path) => format!(
                        "Bound {} -> {name} ({}).",
                        meta.label,
                        path.file_name().and_then(|n| n.to_str()).unwrap_or("bindings.ini")
                    ),
                    Err(e) => format!("Could not bind {} -> {name} ({e}).", meta.label),
                });
            }
            show(s);
        }
        return true;
    }

    if pressed & FIRST_PERSON != 0
        && let Some(o) = s.opts.iter().position(|o| o.def.target == Target::FirstPerson)
    {
        change(s, o, Some(usize::from(!crate::firstperson::on())));
        if s.menu.open {
            show(s);
        }
    }
    if !s.menu.open {
        if let Some(hold) = &mut s.menu.swallow {
            hold.sources &= held;
            if anything && Instant::now() < hold.deadline {
                return true;
            }
            // The grace period is bounded even if Escape, F10 or a single
            // pad's B never comes up. GameInput filters just those sources.
            if hold.sources == 0 {
                s.menu.swallow = None;
            }
        }
        return false;
    }
    let now = Instant::now();
    let mut act = pressed;
    match s.menu.repeat {
        _ if pressed & DIRECTIONS != 0 => {
            let d = pressed & DIRECTIONS;
            s.menu.repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
        }
        Some((d, _)) if held & d == 0 => s.menu.repeat = None,
        Some((d, at)) if now >= at => {
            act |= d;
            s.menu.repeat = Some((d, now + REPEAT_EVERY));
        }
        _ => {}
    }
    if act != 0 {
        act_on(s, act);
        if s.menu.open {
            show(s);
        }
    } else if click::click(s) || fov::mouse(s) || s.menu.limiter_seen != advisor::generation() {
        // The `Limiter:` row follows the advisor's samples (twice a
        // second at most, only when its text changed).
        show(s);
    }
    true
}

fn close(s: &mut State) {
    close_with(s, BACK_SOURCES);
}

fn close_with(s: &mut State, sources: u32) {
    cancel_preview(&mut s.menu);
    fov::cancel(s);
    s.menu.slider = None;
    mnk::set_capturing_rebind(false);
    s.menu.open = false;
    s.menu.edit = None;
    s.menu.rebind = None;
    s.menu.repeat = None;
    s.menu.note = None;
    s.menu.swallow = Some(CloseHold {
        sources: s.menu.held & sources,
        deadline: Instant::now() + SWALLOW_MAX,
    });
    overlay::hide();
}

fn control_choice_count(row: ControlRow) -> usize {
    match row {
        ControlRow::Pad(control) => control.choices().len(),
        ControlRow::AimSensitivity => AIM_SENS_STEPS.len(),
        ControlRow::StickSensitivity => STICK_SENS_STEPS.len(),
        ControlRow::InvertY
        | ControlRow::KeyboardDriving
        | ControlRow::NativeActions
        | ControlRow::AutoPadLayout
        | ControlRow::WheelWeaponSwitch => 2,
        ControlRow::SprintMode => mnk::SprintMode::ALL.len(),
        ControlRow::VehicleAutoCenter => 3,
        ControlRow::PromptStyle => mnk::PromptMode::ALL.len(),
        ControlRow::Bind(_) | ControlRow::ResetDefaults => 0,
    }
}

fn control_current_idx(row: ControlRow) -> usize {
    match row {
        ControlRow::Pad(control) => control.current(),
        ControlRow::AimSensitivity => nearest_idx(AIM_SENS_STEPS, mnk::aim_sensitivity()),
        ControlRow::StickSensitivity => nearest_idx(STICK_SENS_STEPS, mnk::stick_sensitivity()),
        ControlRow::InvertY => usize::from(mnk::invert_y()),
        ControlRow::SprintMode => mnk::SprintMode::ALL
            .iter()
            .position(|&m| m == mnk::sprint_mode())
            .unwrap_or(0),
        ControlRow::KeyboardDriving => usize::from(mnk::keyboard_driving_setting()),
        ControlRow::VehicleAutoCenter => match mnk::vehicle_auto_center_mode() {
            AutoCenterMode::Off => 0,
            AutoCenterMode::Auto => 1,
            AutoCenterMode::On => 2,
        },
        ControlRow::NativeActions => usize::from(mnk::native_actions_enabled()),
        ControlRow::WheelWeaponSwitch => usize::from(mnk::wheel_weapon_switch_enabled()),
        ControlRow::AutoPadLayout => usize::from(mnk::auto_pad_layout_enabled()),
        ControlRow::PromptStyle => mnk::PromptMode::ALL
            .iter()
            .position(|&m| m == mnk::prompt_mode())
            .unwrap_or(0),
        ControlRow::Bind(_) | ControlRow::ResetDefaults => 0,
    }
}

fn control_choice_text(row: ControlRow, idx: usize) -> String {
    match row {
        ControlRow::Pad(control) => control.choices()[idx].to_owned(),
        ControlRow::AimSensitivity => {
            format!("{:.4}", AIM_SENS_STEPS[idx.min(AIM_SENS_STEPS.len() - 1)])
        }
        ControlRow::StickSensitivity => {
            format!("{:.3}", STICK_SENS_STEPS[idx.min(STICK_SENS_STEPS.len() - 1)])
        }
        ControlRow::InvertY
        | ControlRow::KeyboardDriving
        | ControlRow::NativeActions
        | ControlRow::AutoPadLayout
        | ControlRow::WheelWeaponSwitch => {
            if idx != 0 { "on" } else { "off" }.to_owned()
        }
        ControlRow::SprintMode => mnk::SprintMode::ALL
            .get(idx)
            .copied()
            .unwrap_or_default()
            .as_str()
            .to_owned(),
        ControlRow::VehicleAutoCenter => match idx {
            0 => "off",
            1 => "auto (1.5s)",
            _ => "on",
        }
        .to_owned(),
        ControlRow::PromptStyle => mnk::PromptMode::ALL
            .get(idx)
            .copied()
            .unwrap_or_default()
            .as_str()
            .to_owned(),
        ControlRow::Bind(_) | ControlRow::ResetDefaults => String::new(),
    }
}

fn apply_control_choice(s: &mut State, row: ControlRow, idx: usize) {
    let file_label = |p: &std::path::Path| {
        p.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("bindings.ini")
            .to_owned()
    };
    let res = match row {
        ControlRow::Pad(control) => {
            control.apply(idx);
            s.menu.note = Some("Applied for this session.".into());
            return;
        }
        ControlRow::AimSensitivity => {
            let v = AIM_SENS_STEPS[idx.min(AIM_SENS_STEPS.len() - 1)];
            mnk::set_aim_sensitivity(v).map(|p| format!("AimSensitivity -> {v:.4} ({})", file_label(&p)))
        }
        ControlRow::StickSensitivity => {
            let v = STICK_SENS_STEPS[idx.min(STICK_SENS_STEPS.len() - 1)];
            mnk::set_stick_sensitivity(v).map(|p| format!("Sensitivity -> {v:.3} ({})", file_label(&p)))
        }
        ControlRow::InvertY => {
            let on = idx != 0;
            mnk::set_invert_y(on).map(|p| {
                format!("InvertY -> {} ({})", if on { "on" } else { "off" }, file_label(&p))
            })
        }
        ControlRow::SprintMode => {
            let mode = mnk::SprintMode::ALL.get(idx).copied().unwrap_or_default();
            mnk::set_sprint_mode(mode)
                .map(|p| format!("SprintMode -> {} ({})", mode.as_str(), file_label(&p)))
        }
        ControlRow::KeyboardDriving => {
            let on = idx != 0;
            mnk::set_keyboard_driving(on).map(|p| {
                format!("KeyboardDriving -> {} ({})", if on { "on" } else { "off" }, file_label(&p))
            })
        }
        ControlRow::VehicleAutoCenter => {
            let mode = match idx {
                0 => AutoCenterMode::Off,
                1 => AutoCenterMode::Auto,
                _ => AutoCenterMode::On,
            };
            mnk::set_vehicle_auto_center_mode(mode)
                .map(|p| format!("VehicleAutoCenter -> {} ({})", mode.as_str(), file_label(&p)))
        }
        ControlRow::NativeActions => {
            let on = idx != 0;
            mnk::set_native_actions_enabled(on).map(|p| {
                format!("NativeActions -> {} ({})", if on { "on" } else { "off" }, file_label(&p))
            })
        }
        ControlRow::WheelWeaponSwitch => {
            let on = idx != 0;
            mnk::set_wheel_weapon_switch_enabled(on).map(|p| {
                format!(
                    "WheelWeaponSwitch -> {} ({})",
                    if on { "on" } else { "off" },
                    file_label(&p)
                )
            })
        }
        ControlRow::AutoPadLayout => {
            let on = idx != 0;
            mnk::set_auto_pad_layout(on).map(|p| {
                format!("AutoPadLayout -> {} ({})", if on { "on" } else { "off" }, file_label(&p))
            })
        }
        ControlRow::PromptStyle => {
            let mode = mnk::PromptMode::ALL.get(idx).copied().unwrap_or_default();
            mnk::set_prompt_mode(mode).map(|p| {
                format!("Prompts -> {} (next start, {})", mode.as_str(), file_label(&p))
            })
        }
        ControlRow::Bind(_) | ControlRow::ResetDefaults => return,
    };
    s.menu.note = Some(match res {
        Ok(msg) => msg,
        Err(e) => format!("Could not save bindings.ini ({e})."),
    });
}

fn act_on_controls(s: &mut State, act: u32) {
    let list = control_rows();
    let at = s.menu.cursor[CONTROLS_PAGE].min(list.len().saturating_sub(1));
    let Some(&row) = list.get(at) else { return };
    s.menu.note = None;

    if let Some(e) = s.menu.edit {
        let n = control_choice_count(row).max(1);
        if act & (UP | LEFT) != 0 {
            s.menu.edit = Some((e + n - 1) % n);
        } else if act & (DOWN | RIGHT) != 0 {
            s.menu.edit = Some((e + 1) % n);
        } else if act & CONFIRM != 0 {
            s.menu.edit = None;
            apply_control_choice(s, row, e);
        } else if act & BACK != 0 {
            s.menu.edit = None;
        }
        return;
    }

    if act & UP != 0 {
        s.menu.cursor[CONTROLS_PAGE] = (at + list.len() - 1) % list.len();
    } else if act & DOWN != 0 {
        s.menu.cursor[CONTROLS_PAGE] = (at + 1) % list.len();
    } else if act & (LEFT | PREV_PAGE) != 0 {
        s.menu.page = (s.menu.page + PAGE_COUNT - 1) % PAGE_COUNT;
    } else if act & (RIGHT | NEXT_PAGE) != 0 {
        s.menu.page = (s.menu.page + 1) % PAGE_COUNT;
    } else if act & CONFIRM != 0 {
        if !matches!(row, ControlRow::Pad(_)) && !mnk::enabled() {
            s.menu.note = Some("Mouse & Keyboard inactive (check Enabled=1 or bindings.ini syntax).".to_owned());
            return;
        }
        match row {
            ControlRow::Bind(i) => {
                s.menu.rebind = Some(Rebind { control_idx: i, wait_release: true, ignored: Vec::new() });
                return;
            }
            ControlRow::ResetDefaults => {
                s.menu.note = Some(match mnk::reset_defaults() {
                    Ok(p) => format!(
                        "Reset controls to defaults ({}).",
                        p.file_name().and_then(|n| n.to_str()).unwrap_or("bindings.ini")
                    ),
                    Err(e) => format!("Could not reset bindings.ini ({e})."),
                });
            }
            _ => s.menu.edit = Some(control_current_idx(row)),
        }
    } else if act & BACK != 0 {
        close(s);
        return;
    }

    let page = s.menu.page;
    let at = s.menu.cursor[page];
    let top = &mut s.menu.top[page];
    if at < *top {
        *top = at;
    } else if at >= *top + VISIBLE {
        *top = at + 1 - VISIBLE;
    }
}

// Reset the RenoDX block in one write. Keep the display mode, panel white,
// independently managed game settings and any launch overrides untouched.
// Field 1 at default re-enables automatic peak brightness.
fn reset_reno4(s: &mut State) -> std::io::Result<usize> {
    let previous = super::read_settings(&s.path)?;
    let mut next = match &previous {
        Some(text) => file::File::parse(text),
        None => file::File::parse(&s.file.text()),
    };
    let is_reno = |target| matches!(target, Target::Reno4(_) | Target::HdrUiNits);
    let mut locked = 0;
    for opt in &s.opts {
        if !is_reno(opt.def.target) {
            continue;
        }
        if opt.env.is_some() {
            locked += 1;
        } else {
            // Setting 2 otherwise falls back to the independent overlay white.
            let value = if opt.def.target == Target::Reno4(2) { "203" } else { "default" };
            next.set(opt.def.key, value, opt.def.page);
        }
    }
    super::save(&s.path, previous.as_deref(), &next.text())?;
    s.file = next;
    for opt in &mut s.opts {
        if is_reno(opt.def.target) && opt.env.is_none() {
            let value = if opt.def.target == Target::Reno4(2) {
                opt.def.choices.iter().position(|c| c.text == "203")
            } else {
                None
            };
            opt.wanted = value;
            opt.running = value;
            opt.queued = None;
            super::ours(opt.def.target, opt.written());
        }
    }
    Ok(locked)
}

fn act_on(s: &mut State, act: u32) {
    let page = s.menu.page;
    if page == CONTROLS_PAGE {
        act_on_controls(s, act);
        return;
    }
    let list = on_page(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    let Some(&entry) = list.get(at) else {
        if s.menu.edit.is_none() {
            if act & (LEFT | PREV_PAGE) != 0 {
                s.menu.page = (page + PAGE_COUNT - 1) % PAGE_COUNT;
            } else if act & (RIGHT | NEXT_PAGE) != 0 {
                s.menu.page = (page + 1) % PAGE_COUNT;
            }
        }
        return;
    };
    s.menu.note = None;
    if let Some(e) = s.menu.edit {
        let o = match entry {
            Entry::Reno4Reset => return, // An action never opens a choice editor.
            Entry::Visual(v) => return v.adjust(&mut s.menu, e, act),
            Entry::Saved(o) => o,
        };
        let def = s.opts[o].def;
        if fov::is(def.target) {
            fov::adjust(s, o, e, act);
            return;
        }
        if matches!(def.target, Target::HdrUiNits | Target::Reno4(_)) {
            if act & BACK != 0 {
                cancel_preview(&mut s.menu);
                s.menu.edit = None;
            } else if act & CONFIRM != 0 {
                s.menu.edit = None;
                s.menu.reno4_before_preview = None;
                change(s, o, pick(e));
            } else if act & DIRECTIONS != 0 {
                s.menu.reno4_before_preview.get_or_insert((def.target, s.opts[o].written()));
                let current = pick(e).unwrap_or_else(|| {
                    let usual = if def.target == Target::Reno4(1) { "1000" } else { def.target.layer_default().unwrap_or("") };
                    def.choices.iter().position(|c| c.text == usual).unwrap_or(0)
                });
                let next = if act & DOWN != 0 {
                    None
                } else if act & LEFT != 0 {
                    Some(current.saturating_sub(1))
                } else {
                    let step = if act & UP != 0 && def.target == Target::Reno4(1) { 100 } else { 1 };
                    Some((current + step).min(def.choices.len() - 1))
                };
                s.menu.edit = Some(index(next));
                super::ours(def.target, next.map(|i| def.choices[i].value));
            }
            return;
        }
        if s.menu.vignette.controls(def.key) {
            if act & BACK != 0 {
                s.menu.vignette.cancel();
                s.menu.edit = None;
            } else if act & CONFIRM != 0 {
                s.menu.edit = None;
                change(s, o, pick(e));
            } else if act & DIRECTIONS != 0 {
                if !matches!(s.menu.vignette, Vignette::Preview(_)) {
                    s.menu.vignette = Vignette::Preview(Vignette::strength());
                }
                let n = def.choices.len() + 1;
                let next = (e + if act & (UP | LEFT) != 0 { n - 1 } else { 1 }) % n;
                s.menu.edit = Some(next);
                Vignette::apply(pick(next).map(|i| def.choices[i].value));
            }
            return;
        }
        let n = def.choices.len() + 1;
        if act & (UP | LEFT) != 0 {
            s.menu.edit = Some(step_choice(def, e, n - 1, n));
        } else if act & (DOWN | RIGHT) != 0 {
            s.menu.edit = Some(step_choice(def, e, 1, n));
        } else if act & CONFIRM != 0 {
            s.menu.edit = None;
            if !hidden(def, e) {
                change(s, o, pick(e));
            }
        } else if act & BACK != 0 {
            s.menu.edit = None;
        }
        return;
    }
    if act & UP != 0 {
        s.menu.cursor[page] = (at + list.len() - 1) % list.len();
    } else if act & DOWN != 0 {
        s.menu.cursor[page] = (at + 1) % list.len();
    } else if act & (LEFT | PREV_PAGE) != 0 {
        s.menu.page = (page + PAGE_COUNT - 1) % PAGE_COUNT;
    } else if act & (RIGHT | NEXT_PAGE) != 0 {
        s.menu.page = (page + 1) % PAGE_COUNT;
    } else if act & CONFIRM != 0 {
        let o = match entry {
            Entry::Reno4Reset => {
                cancel_preview(&mut s.menu);
                let result = reset_reno4(s);
                s.menu.note = Some(match result {
                    Ok(0) => "RenoDX settings reset to defaults.".into(),
                    Ok(n) => format!("RenoDX reset. Kept {n} launch overrides."),
                    Err(error) => {
                        tracing::warn!(%error, "Could not reset RenoDX settings");
                        "Could not save settings.ini. No RenoDX settings changed.".into()
                    }
                });
                return;
            }
            Entry::Visual(v) => {
                if let Some((key, _)) = v.locked() {
                    s.menu.note = Some(format!("Fixed by {key} in the environment."));
                } else {
                    s.menu.edit = Some(index(v.current(&s.menu)));
                }
                return;
            }
            Entry::Saved(o) => o,
        };
        let opt = &s.opts[o];
        if s.menu.vignette.controls(opt.def.key) && opt.env.is_some() {
            // An explicit launch override makes F10 edits session-only.
            let on = Vignette::strength() > 0.0;
            s.menu.edit = Some(index(
                opt.def.choices.iter().position(|c| (c.value > 0.0) == on),
            ));
            return;
        }
        match opt.def.env.filter(|_| opt.env.is_some()) {
            Some(var) => {
                s.menu.note = Some(format!(
                    "Fixed by {var} in the environment: not changed here."
                ))
            }
            None => {
                let opt = &s.opts[o];
                let current = index(opt.wanted);
                // A saved Native may have come from a different profile.
                // Open on the effective choice without overwriting the file.
                s.menu.edit = Some(if hidden(opt.def, current) {
                    index(opt.def.choices.iter().position(|c| c.text == "quality"))
                } else {
                    current
                });
            }
        }
    } else if act & BACK != 0 {
        close(s);
        return;
    }
    let page = s.menu.page;
    let at = s.menu.cursor[page];
    let top = &mut s.menu.top[page];
    if at < *top {
        *top = at;
    } else if at >= *top + VISIBLE {
        *top = at + 1 - VISIBLE;
    }
}

fn dof_enabled() -> bool {
    (picture().dof.expect("live depth of field").read)() > 0.0
}

impl super::Opt {
    // A frame reset rebuilds render targets but does not guarantee fresh GI
    // probe state. Keep the running tier through unrelated settings applies.
    // Use this policy for both saving and every menu indication of timing.
    fn menu_when(&self, live: bool) -> When {
        if self.def.key == "global_illumination_quality" {
            When::Start("changing GI during play can cause moving lights")
        } else {
            self.when(live)
        }
    }

    fn running_text(&self) -> String {
        // A saved Ultra is held at High unless explicitly enabled at launch.
        if self.def.key == "global_illumination_quality"
            && let Some(tier) = super::effective_block_value(self.def.key, self.written(), self.title)
        {
            return self.number(tier);
        }
        self.text(self.running)
    }
}

/// The file's value of option `o` becomes `to`: written to the file at
/// once, and given to the title at once or at the next start.
fn change(s: &mut State, o: usize, to: Pick) {
    let opt = &mut s.opts[o];
    let vignette = s.menu.vignette.controls(opt.def.key);
    if vignette && (opt.env.is_some() || opt.wanted == to) {
        Vignette::apply(to.map(|i| opt.def.choices[i].value));
        s.menu.vignette = Vignette::Live;
        return;
    }
    let dof = picture().dof.filter(|_| opt.def.key == "depth_of_field");
    if opt.wanted == to {
        // The launch override may differ from the saved explicit choice.
        if let Some(dof) = dof {
            (dof.write)(to.map(|i| opt.def.choices[i].value));
        }
        return;
    }
    let (was, def) = (opt.text(opt.wanted), opt.def);
    let text = to.map_or("default", |i| def.choices[i].text);
    if let Err(e) = save_choice(&s.path, &mut s.file, def, text) {
        // Restore live previews on a failed save so retry stays possible.
        s.menu.vignette.cancel();
        if matches!(def.target, Target::FirstPersonFov | Target::ThirdPersonFov | Target::HdrUiNits | Target::Reno4(_)) {
            super::ours(def.target, opt.written());
        }
        s.menu.note = Some("Could not save settings.ini. Check file access and try again.".into());
        tracing::warn!(path = %s.path.display(), %e, "settings: menu choice not saved");
        return;
    }
    opt.wanted = to;
    let saved = format!("written to {}", s.path.display());
    let when_kind = opt.menu_when(s.live);
    let when = match (dof, when_kind) {
        _ if vignette => {
            opt.running = to;
            Vignette::apply(opt.written());
            s.menu.vignette = Vignette::Live;
            "at once, by the live vignette switch".to_owned()
        }
        // The saved setting still controls translation on the next launch.
        // Change only the draw/dispatch switch now, leaving the shader cache
        // and the record of which shaders were stripped at startup alone.
        (Some(dof), _) => {
            (dof.write)(to.map(|i| def.choices[i].value));
            "at once, by the live depth of field switch".to_owned()
        }
        (None, w @ (When::Now | When::Reset)) if !def.target.in_block() => {
            opt.running = to;
            super::ours(def.target, to.map(|i| def.choices[i].value));
            if w == When::Now { "at once, by the layer" } else { "at the title's frame reset, which the layer asks for" }
                .to_owned()
        }
        (None, w @ (When::Now | When::Reset)) => {
            opt.queued = Some(to);
            QUEUED.store(true, std::sync::atomic::Ordering::Release);
            if w == When::Now { "at once" } else { "at once, by the title's frame reset" }.to_owned()
        }
        (None, When::Start(why)) => format!("at the next start ({why})"),
    };
    let now_text = opt.text(to);
    if def.target == Target::Upscaler && matches!(when_kind, When::Now | When::Reset) {
        if let Some(lf) = s.opts.iter_mut().find(|o| o.def.key == "lens_flares_screen_res_div_exponent") {
            lf.queued.get_or_insert(lf.running);
            QUEUED.store(true, std::sync::atomic::Ordering::Release);
        }
    }
    println!(
        "settings       menu: {} {} -> {}, {when}; {saved}",
        def.key,
        was,
        now_text
    );
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("one line at least");
        if !line.is_empty() && line.len() + 1 + word.len() > width {
            lines.push(word.to_owned());
        } else {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines
}

fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
    Span { column, text: text.into(), tone }
}

fn row(band: Band, spans: Vec<Span>) -> Row {
    Row { band, spans }
}

fn rule() -> Row {
    row(Band::Rule, Vec::new())
}

fn when_text(when: When) -> (&'static str, Tone) {
    match when {
        When::Now => ("now", Tone::Now),
        When::Reset => ("now, resets", Tone::Now),
        When::Start(_) => ("next start", Tone::Later),
    }
}

fn title_bar(page: usize) -> Row {
    // Keep the legacy 76-col grid title bar compact; modern renderers use `Panel::tabs`.
    let name = PAGE_NAMES.get(page).copied().unwrap_or("Settings");
    let text = format!("[{name}]");
    let width = text.chars().count() as u16 + 1;
    let column = COLUMNS.saturating_sub(width);
    row(Band::Title, vec![span(1, "Settings", Tone::Heading), span(column, text, Tone::Value)])
}

/// Where the `Limiter:` row's text starts: after its label, the text has
/// [`advisor::SUMMARY_MOST`] columns.
const LIMITER_AT: u16 = 10;

/// What limits the frame rate now (`larp_gpu::overlay::advisor`), under
/// the title on every page, so opening F10 says what to change.
fn limiter_row() -> Row {
    let (text, tone) = advisor::limiter();
    row(Band::Plain, vec![span(1, "Limiter:", Tone::Dim), span(LIMITER_AT, text, tone)])
}

fn control_row_view(r: ControlRow) -> (&'static str, String, &'static str, &'static str) {
    match r {
        ControlRow::Pad(control) => {
            let (label, help) = match control {
                PadControl::XboxLed => (
                    "Other controllers LED",
                    "Auto runs Xbox Guide and GameSir/PadLights RGB when no DualSense is detected. Dynamic/color overrides always run.",
                ),
                PadControl::Lightbar => (
                    "PlayStation light bar",
                    "Dynamic follows game effects. Launch default restores the original light bar setting.",
                ),
                PadControl::TriggerStrength => (
                    "DualSense trigger strength",
                    "Change resistance and vibration on adaptive triggers. Requires DualSense trigger effects.",
                ),
            };
            (
                label,
                control.choices()[control.current()].into(),
                "now",
                help,
            )
        }
        ControlRow::AimSensitivity => (
            "Aim sensitivity",
            format!("{:.4}", mnk::aim_sensitivity()),
            "now",
            "1:1 native mouse sensitivity (rad/count). Hotkeys: [ / ] adjust live.",
        ),
        ControlRow::StickSensitivity => (
            "Stick sensitivity",
            format!("{:.3}", mnk::stick_sensitivity()),
            "now",
            "Mouse-to-right-stick speed (used on weapon wheel and Alt RightStickMouse).",
        ),
        ControlRow::InvertY => (
            "Invert Y",
            if mnk::invert_y() { "on" } else { "off" }.to_owned(),
            "now",
            "Invert vertical 1:1 mouse aiming.",
        ),
        ControlRow::SprintMode => (
            "Sprint mode",
            mnk::sprint_mode().as_str().to_owned(),
            "now",
            "Optional Auto-Sprint mode: tap (auto-tap A), holda (hold A), click/hold (LS for Standard FPS).",
        ),
        ControlRow::KeyboardDriving => (
            "Keyboard driving",
            if mnk::keyboard_driving_setting() { "on" } else { "off" }.to_owned(),
            "now",
            "W/S gas/brake or throttle, Shift/Ctrl lean or pitch, Space handbrake/boat jump, Q/E yaw, G gear. F5 toggles.",
        ),
        ControlRow::VehicleAutoCenter => (
            "Vehicle auto-center",
            match mnk::vehicle_auto_center_mode() {
                AutoCenterMode::Off => "off",
                AutoCenterMode::Auto => "auto (1.5s)",
                AutoCenterMode::On => "on",
            }
            .to_owned(),
            if crate::vehicle::auto_center_hook_active() { "now" } else { "next start" },
            "Vehicle follow camera: auto (1.5s mouse hold), off (never), or on (stock). F8 cycles live.",
        ),
        ControlRow::NativeActions => (
            "Native PC actions",
            if mnk::native_actions_enabled() { "on" } else { "off" }.to_owned(),
            "now",
            "Direct PC native controls: wheel weapon switch, H headlights, G quick-throw, X shoulder, Ctrl dive, RMB car aim.",
        ),
        ControlRow::WheelWeaponSwitch => (
            "Wheel weapon switch",
            if mnk::wheel_weapon_switch_enabled() { "on" } else { "off" }.to_owned(),
            "now",
            "Scroll wheel cycles weapons on foot and items inside Weapon Wheel (Map zoom and Menus unaffected).",
        ),
        ControlRow::AutoPadLayout => (
            "Automatic controller layout",
            if mnk::auto_pad_layout_enabled() { "on" } else { "off" }.to_owned(),
            "now",
            "Adapt on-foot keys to the controller layout. Turn off to send the buttons you mapped.",
        ),
        ControlRow::PromptStyle => (
            "Button prompts",
            mnk::prompt_mode().as_str().to_owned(),
            "next start",
            "On-screen icon style: auto (PC key caps with bindings.ini), keys, xbox, or playstation.",
        ),
        ControlRow::Bind(i) => {
            let m = mnk::CONTROLS[i];
            (m.label, mnk::format_binding(m.key), "rebind", m.about)
        }
        ControlRow::ResetDefaults => (
            "Reset controls to defaults",
            "press Enter".to_owned(),
            "now",
            "Restore all default Mouse & Keyboard settings and bindings in bindings.ini.",
        ),
    }
}

fn show_controls(s: &State) {
    let list = control_rows();
    let at = s.menu.cursor[CONTROLS_PAGE].min(list.len().saturating_sub(1));
    let top = s.menu.top[CONTROLS_PAGE];
    let mut rows = Vec::new();
    rows.push(title_bar(CONTROLS_PAGE));
    rows.push(limiter_row());
    rows.push(row(
        Band::Plain,
        vec![
            span(
                1,
                "Controller and mouse & keyboard (use Classic for bindings).",
                Tone::Dim,
            ),
            span(WHEN_AT + 6, format!("{}/{}", at + 1, list.len()), Tone::Dim),
        ],
    ));
    rows.push(rule());

    for slot in 0..VISIBLE {
        let Some(&item) = list.get(top + slot) else {
            rows.push(row(Band::Plain, Vec::new()));
            continue;
        };
        let selected = top + slot == at;
        let (label, value, when, _) = control_row_view(item);
        let label_tone = if selected { Tone::Heading } else { Tone::Text };
        let when_tone = match when {
            "next start" => Tone::Later,
            "rebind" => Tone::Dim,
            _ => Tone::Now,
        };
        let mut spans = vec![span(LABEL_AT, label, label_tone)];
        if selected && s.menu.rebind.is_some() {
            spans.push(span(VALUE_AT, "[ Press key... ]", Tone::Later));
            spans.push(span(WHEN_AT, "listening", Tone::Later));
        } else if let Some(e) = s.menu.edit.filter(|_| selected) {
            spans.push(span(VALUE_AT, format!("< {} >", control_choice_text(item, e)), Tone::Value));
            spans.push(span(WHEN_AT, when, when_tone));
        } else {
            spans.push(span(VALUE_AT, value, Tone::Value));
            spans.push(span(WHEN_AT, when, when_tone));
        }
        rows.push(row(if selected { Band::Selected } else { Band::Plain }, spans));
    }

    rows.push(rule());
    let about_text = list.get(at).map_or("", |&item| control_row_view(item).3);
    let mut about = wrap(about_text, (COLUMNS - 2) as usize);
    about.resize(ABOUT_ROWS, String::new());
    for line in about.into_iter().take(ABOUT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, Tone::Text)]));
    }

    let effect_text = if s.menu.rebind.is_some() {
        "Press any keyboard key or Mouse1..Mouse5 to bind. Esc cancels; Delete clears.".to_owned()
    } else if matches!(list.get(at), Some(ControlRow::Pad(_))) {
        "Confirm to apply for this session. Launch settings are unchanged.".to_owned()
    } else if let Some(ControlRow::Bind(i)) = list.get(at).copied() {
        format!("Default: {}. Applies immediately and saves to bindings.ini.", mnk::CONTROLS[i].default_text)
    } else {
        "Applies immediately and saves to bindings.ini. Hotkeys: [/] sens., and those at the end of this list.".to_owned()
    };
    let mut effect = wrap(&effect_text, (COLUMNS - 2) as usize);
    effect.resize(EFFECT_ROWS, String::new());
    for line in effect.into_iter().take(EFFECT_ROWS) {
        rows.push(row(
            Band::Plain,
            vec![span(1, line, if s.menu.rebind.is_some() { Tone::Later } else { Tone::Now })],
        ));
    }

    let status = s.menu.note.clone().unwrap_or_else(|| match mnk::bindings_path() {
        _ if matches!(list.get(at), Some(ControlRow::Pad(_))) => String::new(),
        Some(p) => format!("File: {}", p.display()),
        None => "Inactive: Mouse & Keyboard disabled (LARP_MNK=0, Enabled=0, or invalid bindings.ini).".to_owned(),
    });
    let max_status = (COLUMNS - 2) as usize;
    let status = if status.chars().count() > max_status {
        let tail: String = status
            .chars()
            .rev()
            .take(max_status - 3)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        format!("...{tail}")
    } else {
        status
    };
    rows.push(row(Band::Plain, vec![span(1, status, Tone::Later)]));
    rows.push(rule());
    let hints = if s.menu.rebind.is_some() {
        "Press key or Mouse1-5   Esc cancel   Delete clear"
    } else if s.menu.edit.is_some() {
        "Left/Right choose   A/Enter set   B/Esc cancel"
    } else {
        "Up/Down move  Left/Right tab  Enter edit/rebind  Esc close  F10 hide"
    };
    rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
    overlay::show(Panel { columns: COLUMNS, rows, tabs: panel_tabs(), active_tab: CONTROLS_PAGE });
}

impl Visual {
    fn row(self, menu: &Menu, selected: bool) -> Row {
        let label = span(
            LABEL_AT,
            self.details().0,
            if selected { Tone::Heading } else { Tone::Text },
        );
        let (value, when) = if let Some((_, text)) = self.locked() {
            (
                span(VALUE_AT, text, Tone::Fixed),
                span(WHEN_AT, "environment", Tone::Fixed),
            )
        } else {
            let edit = menu.edit.filter(|_| selected);
            let text = self.text(menu, edit);
            let value = if edit.is_some() {
                format!("< {text} >")
            } else {
                text
            };
            let timing = match self {
                Self::RrMode => span(WHEN_AT, "now, resets", Tone::Now),
                Self::Peak | Self::Mapper | Self::Brightness if !larp_gpu::hdr::hdr_active() => {
                    span(WHEN_AT, "HDR only", Tone::Dim)
                }
                _ => span(WHEN_AT, "now", Tone::Now),
            };
            (span(VALUE_AT, value, Tone::Value), timing)
        };
        row(
            if selected {
                Band::Selected
            } else {
                Band::Plain
            },
            vec![label, value, when],
        )
    }

    fn inspector(self) -> (String, Tone, String) {
        if let Some((key, text)) = self.locked() {
            return (
                format!("Fixed by {key}={text} at launch."),
                Tone::Fixed,
                larp_gpu::rr::status(),
            );
        }
        let (effect, status) = match self {
            Self::RrMode => (
                "Applies this session at the next DLSS frame reset when RR is active.",
                larp_gpu::rr::status(),
            ),
            Self::RrPreset => (
                "Applies this session on the next RR dispatch.",
                larp_gpu::rr::status(),
            ),
            Self::Exposure => (
                "Preview live. Confirm to keep this exposure for this session.",
                String::new(),
            ),
            Self::Peak | Self::Mapper | Self::Brightness if !larp_gpu::hdr::hdr_active() => {
                return (
                    "Requires HDR10 output and tone mapping enabled at launch.".into(),
                    Tone::Dim,
                    "HDR10 is inactive.".into(),
                );
            }
            Self::Peak | Self::Mapper | Self::Brightness => (
                "Preview live. Confirm to keep this setting for this session.",
                larp_gpu::hdr::status(),
            ),
        };
        (effect.into(), Tone::Now, status)
    }
}

/// The panel for the menu as it stands, shown from the next present.
fn show(s: &mut State) {
    let page = s.menu.page;
    s.menu.limiter_seen = advisor::generation();
    let mut previous = s.menu.slider.take();
    if page == CONTROLS_PAGE {
        show_controls(s);
        return;
    }
    let list = on_page(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    let top = s.menu.top[page];
    let mut rows = Vec::new();
    rows.push(title_bar(page));
    rows.push(limiter_row());
    let about_page = match page {
        DISPLAY_PAGE => "Window mode, frame rate, and display scaling.",
        UPSCALING_PAGE => "Upscalers, frame generation, latency, and neural rendering.",
        RAY_TRACING_PAGE => "Ray reconstruction, full reflections, and ray-traced shadows.",
        LIGHT_PAGE => "Light, reflections, smoke and fog on a card without ray tracing.",
        HDR_FX_PAGE => "HDR tone mapping, gamma, and screen effects.",
        CAMERA_WORLD_PAGE => "Camera views, draw distance, and world density.",
        QUALITY_PAGE => "Engine lighting, shadows, reflections, water, and volumetrics.",
        TEXTURES_LOD_PAGE => "Texture streaming, LOD scales, and per-asset limits.",
        INTERFACE_PAGE => "F10 menu style, panel scale, opacity, position, and perf alerts.",
        _ => unreachable!("Controls has its own panel"),
    };
    rows.push(row(
        Band::Plain,
        vec![
            span(1, about_page, Tone::Dim),
            span(WHEN_AT + 6, format!("{}/{}", at + 1, list.len()), Tone::Dim),
        ],
    ));
    rows.push(rule());
    // One of the angles is a slider at a time, for there is one mouse: the selected one, or the first that is seen. The other is a row like any.
    let is_angle = |row: usize| matches!(list.get(row), Some(Entry::Saved(o)) if fov::is(s.opts[*o].def.target));
    let slider = Some(at).filter(|&row| is_angle(row)).or_else(|| (top..top + VISIBLE).find(|&row| is_angle(row)));
    for slot in 0..VISIBLE {
        let selected = top + slot == at;
        let o = match list.get(top + slot) {
            Some(Entry::Saved(o)) => *o,
            Some(Entry::Reno4Reset) => {
                rows.push(row(
                    if selected { Band::Selected } else { Band::Plain },
                    vec![
                        span(LABEL_AT, "Reset RenoDX settings", if selected { Tone::Heading } else { Tone::Text }),
                        span(VALUE_AT, "Reset", Tone::Value),
                    ],
                ));
                continue;
            }
            Some(Entry::Visual(v)) => {
                rows.push(v.row(&s.menu, selected));
                continue;
            }
            None => {
                rows.push(row(Band::Plain, Vec::new()));
                continue;
            }
        };
        let opt = &s.opts[o];
        if slider == Some(top + slot) {
            let edit = s.menu.edit.filter(|_| selected);
            rows.push(fov::row(opt, selected, edit));
            if selected || s.menu.edit.is_none() {
                s.menu.slider = Some(previous.take().filter(|slider| slider.is_of(o)).unwrap_or_else(|| fov::Slider::new(top + slot, o)));
            }
            continue;
        }
        let label_tone = if selected { Tone::Heading } else { Tone::Text };
        let vignette = s.menu.vignette.controls(opt.def.key);
        let label = if vignette {
            "Vignette (Dark Edges)"
        } else {
            opt.def.label
        };
        let mut spans = vec![span(LABEL_AT, label, label_tone)];
        match (&opt.env, s.menu.edit.filter(|_| selected)) {
            (_, edit) if vignette => {
                let state = if Vignette::strength() > 0.0 {
                    "on"
                } else {
                    "off"
                };
                let text = match edit {
                    Some(0) => format!("< default ({state}) >"),
                    Some(e) => format!("< {} >", opt.text(pick(e))),
                    None if opt.wanted.is_none() && opt.env.is_none() => {
                        format!("default ({state})")
                    }
                    None => state.to_owned(),
                };
                spans.push(span(VALUE_AT, text, Tone::Value));
                spans.push(span(WHEN_AT, "now", Tone::Now));
            }
            (Some((text, _)), _) => {
                spans.push(span(VALUE_AT, text.clone(), Tone::Fixed));
                spans.push(span(WHEN_AT, "environment", Tone::Fixed));
            }
            (None, edit) if opt.def.key == "depth_of_field" && picture().dof.is_some() => {
                let text = if let Some(e) = edit {
                    format!("< {} >", opt.text(pick(e)))
                } else {
                    let state = if dof_enabled() { "on" } else { "off" };
                    if opt.wanted.is_none() {
                        format!("default ({state})")
                    } else {
                        state.to_owned()
                    }
                };
                spans.push(span(VALUE_AT, text, Tone::Value));
                spans.push(span(WHEN_AT, "now", Tone::Now));
            }
            (None, Some(e)) => {
                spans.push(span(
                    VALUE_AT,
                    format!("< {} >", opt.text(pick(e))),
                    Tone::Value,
                ));
                let (w, t) = when_text(opt.menu_when(s.live));
                spans.push(span(WHEN_AT, w, t));
            }
            (None, None) => {
                spans.push(span(VALUE_AT, opt.text(opt.wanted), Tone::Value));
                let (w, t) = when_text(opt.menu_when(s.live));
                spans.push(span(WHEN_AT, w, t));
            }
        }
        rows.push(row(
            if selected {
                Band::Selected
            } else {
                Band::Plain
            },
            spans,
        ));
    }
    rows.push(rule());
    let (selected, visual, description) = match list.get(at) {
        Some(Entry::Saved(i)) if s.menu.vignette.controls(s.opts[*i].def.key) => (
            Some(&s.opts[*i]),
            None,
            "Darken the corners in SDR and HDR. The screen gradient and aim vignette have separate controls.",
        ),
        Some(Entry::Saved(i)) => (Some(&s.opts[*i]), None, s.opts[*i].def.about),
        Some(Entry::Visual(v)) => (None, Some(*v), v.details().1),
        Some(Entry::Reno4Reset) => (None, None, "Restore PhotopicDRT, automatic peak, 203-nit UI and default grading. Keeps HDR mode, overlay white and launch overrides."),
        None => (None, None, ""),
    };
    let mut about = wrap(description, (COLUMNS - 2) as usize);
    about.resize(ABOUT_ROWS, String::new());
    for line in about.into_iter().take(ABOUT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, Tone::Text)]));
    }
    let (effect, effect_tone, state_line) = match selected {
        Some(o) => match (&o.env, o.def.env) {
            _ if s.menu.vignette.controls(o.def.key) => {
                let help = if o.env.is_some() {
                    "Preview live. LARP_VIGNETTE sets the launch value. Changes last for this session."
                } else {
                    "Preview live. Confirm to save to settings.ini."
                };
                (help.into(), Tone::Now, String::new())
            }
            (Some((text, _)), Some(var)) => (
                format!("Fixed by {var}={text} in the environment; the file's value is not used."),
                Tone::Fixed,
                if o.def.target == Target::UpscalerScale {
                    super::ours_status(o.def)
                } else {
                    String::new()
                },
            ),
            _ if o.def.key == "depth_of_field" && picture().dof.is_some() => {
                let status = if o.written() == Some(0.0) && dof_enabled() {
                    "Started with blur stripped. Restart with depth of field on to restore it."
                } else {
                    "Off skips the depth of field blur passes."
                };
                ("Applies now and saves to settings.ini. Launch overrides still take priority.".into(), Tone::Now, status.into())
            }
            _ => {
                let when = o.menu_when(s.live);
                let tone = if matches!(when, When::Now | When::Reset) {
                    Tone::Now
                } else {
                    Tone::Later
                };
                let running = if o.wanted != o.running && !matches!(when, When::Now | When::Reset) {
                    format!("This run: {}.", o.running_text())
                } else {
                    super::ours_status(o.def)
                };
                (file::when(when), tone, running)
            }
        },
        None => visual.map_or_else(|| (String::new(), Tone::Dim, String::new()), Visual::inspector),
    };
    let mut effect = wrap(&effect, (COLUMNS - 2) as usize);
    effect.resize(EFFECT_ROWS, String::new());
    for line in effect.into_iter().take(EFFECT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, effect_tone)]));
    }
    let line = s.menu.note.clone().unwrap_or(state_line);
    rows.push(row(Band::Plain, vec![span(1, line, Tone::Later)]));
    if s.menu.note.is_none() && s.manager.is_none() && selected.is_some_and(|o| o.def.target.in_block()) {
        let last = rows.len() - 1;
        rows[last] = row(
            Band::Plain,
            vec![span(
                1,
                "No hooks for this build: the title's settings are not changed.",
                Tone::Fixed,
            )],
        );
    }
    rows.push(rule());
    let live_preview = matches!(
        visual,
        Some(Visual::Exposure | Visual::Peak | Visual::Mapper | Visual::Brightness)
    ) || selected.is_some_and(|o| s.menu.vignette.controls(o.def.key));
    let hints = if list.get(at) == Some(&Entry::Reno4Reset) {
        "A/Enter reset now   B/Esc close"
    } else if s.menu.edit.is_some() && live_preview {
        "Left/Right preview   A/Enter keep   B/Esc cancel"
    } else if s.menu.edit.is_some()
        && selected.is_some_and(|o| matches!(o.def.target, Target::FirstPersonFov | Target::ThirdPersonFov | Target::HdrUiNits | Target::Reno4(_)))
    {
        "Left/Right adjust   Down reset   A/Enter save   B/Esc cancel"
    } else if s.menu.edit.is_some() {
        "Left/Right choose   A/Enter set   B/Esc cancel"
    } else {
        "Up/Down move   Left/Right page   A/Enter change   B/Esc close   F10 hide"
    };
    rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
    overlay::show(Panel {
        columns: COLUMNS,
        rows,
        tabs: panel_tabs(),
        active_tab: page,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_menu() -> State {
        State {
            path: Default::default(),
            file: file::File::parse(""),
            opts: Vec::new(),
            menu: Menu { open: true, ..Menu::default() },
            manager: None,
            live: false,
            applied: false,
        }
    }

    fn menu_with_options() -> State {
        let mut s = open_menu();
        s.opts = crate::settings::options(&s.path, &s.file);
        s
    }

    #[test]
    fn absent_renderer_controls_leave_saved_effects_and_title_rows_alone() {
        let s = menu_with_options();
        assert!(matches!(s.menu.vignette, Vignette::LaunchOnly));
        for page in [DISPLAY_PAGE, UPSCALING_PAGE, RAY_TRACING_PAGE, LIGHT_PAGE, HDR_FX_PAGE, CAMERA_WORLD_PAGE, INTERFACE_PAGE] {
            assert!(
                on_page(&s, page)
                    .iter()
                    .all(|row| matches!(row, Entry::Saved(_) | Entry::Reno4Reset))
            );
        }
    }

    #[test]
    fn picture_and_hdr_fx_partition_the_visible_picture_settings() {
        let s = menu_with_options();
        let keys = |page| {
            on_page(&s, page)
                .into_iter()
                .filter_map(|item| match item {
                    Entry::Saved(i) => Some(s.opts[i].def.key),
                    Entry::Visual(_) | Entry::Reno4Reset => None,
                })
                .collect::<Vec<_>>()
        };
        let visible_all: Vec<_> = larp_game::settings::SETTINGS
            .iter()
            .filter(|def| !def.at_launch() && !def.ini_only())
            .map(|def| def.key)
            .collect();
        let mut actual = Vec::new();
        for page in 0..CONTROLS_PAGE {
            actual.extend(keys(page));
        }
        let mut expected = visible_all.clone();
        actual.sort_unstable();
        expected.sort_unstable();
        assert_eq!(actual, expected);
        assert!(actual.windows(2).all(|pair| pair[0] != pair[1]));
        assert!(keys(CONTROLS_PAGE).is_empty());

        // No visible setting is unmapped.
        let unmapped: Vec<_> = visible_all
            .iter()
            .copied()
            .filter(|k| category_of_key(k).is_none())
            .collect();
        assert!(unmapped.is_empty(), "unmapped Classic settings: {unmapped:?}");

        assert!(keys(DISPLAY_PAGE).contains(&"display_mode"));
        assert!(keys(UPSCALING_PAGE).contains(&"upscaler_mode"));
        assert!(keys(RAY_TRACING_PAGE).contains(&"ray_reconstruction"));
        assert!(keys(HDR_FX_PAGE).starts_with(&[
            "hdr", "hdr_peak_brightness", "hdr_black_level", "hdr_brightness", "hdr_paper_white", "hdr_ui_nits",
        ]));
        let reno4 = larp_game::settings::SETTINGS.iter().filter(|def| matches!(def.target, Target::Reno4(_)));
        assert!(reno4.clone().count() == 20 && reno4.clone().all(|def| category_page(def.key) == HDR_FX_PAGE));
        assert!(keys(CAMERA_WORLD_PAGE).contains(&"first_person_fov") && keys(CAMERA_WORLD_PAGE).contains(&"third_person_fov"));
        assert!(keys(QUALITY_PAGE).contains(&"lighting_quality"));
        assert!(keys(TEXTURES_LOD_PAGE).contains(&"texture_streaming_quality"));
        assert!(keys(INTERFACE_PAGE).contains(&"f10_style"));
        assert_eq!(category_page("future_picture_option"), DISPLAY_PAGE);
        // The estimates' page has all of theirs, in the table's order, and nothing else.
        let estimates: Vec<&str> =
            larp_game::settings::SETTINGS.iter().filter(|s| matches!(s.target, Target::Estimate(_))).map(|s| s.key).collect();
        let light = keys(LIGHT_PAGE);
        assert_eq!(light, estimates);
        assert_eq!(light.len(), 19);
    }

    fn visual_controls_fit_beside_their_saved_settings() {
        let s = menu_with_options();
        for (page, key, visuals) in [
            (
                RAY_TRACING_PAGE,
                "ray_reconstruction",
                &[Visual::RrMode, Visual::RrPreset][..],
            ),
            (
                HDR_FX_PAGE,
                "hdr_ui_nits",
                &[
                    Visual::Peak,
                    Visual::Mapper,
                    Visual::Brightness,
                    Visual::Exposure,
                ][..],
            ),
        ] {
            let entries = on_page(&s, page);
            let anchor = s.opts.iter().position(|o| o.def.key == key).unwrap();
            let at = entries
                .iter()
                .position(|e| *e == Entry::Saved(anchor))
                .unwrap();
            for (offset, &v) in visuals.iter().enumerate() {
                assert!(at + 1 + offset < VISIBLE);
                assert_eq!(entries[at + 1 + offset], Entry::Visual(v));
                let (label, about, choices) = v.details();
                assert!(label.len() < usize::from(VALUE_AT - LABEL_AT));
                assert!(wrap(about, (COLUMNS - 2) as usize).len() <= ABOUT_ROWS);
                assert!(
                    choices
                        .iter()
                        .all(|c| c.text.len() + 4 < usize::from(WHEN_AT - VALUE_AT))
                );
            }
        }
    }

    #[test]
    fn visual_controls_preview_cancel_and_commit_without_touching_sr_or_title_options() {
        // GPU switches and their launch defaults are process-global.
        const CHILD: &str = "LARP_TEST_VISUAL_MENU";
        if std::env::var_os(CHILD).is_none() {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    std::thread::current().name().unwrap(),
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env_remove("LARP_DLSS_RR_SCALE")
                .env_remove("LARP_DLSS_RR_PRESET")
                .env_remove("LARP_DEPTH_OF_FIELD")
                .env_remove("LARP_VIGNETTE")
                .env_remove("LARP_NO_VIGNETTE")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success() && stdout.contains("1 passed;"),
                "{stdout}{}",
                String::from_utf8_lossy(&out.stderr)
            );
            return;
        }

        // Run against isolated renderer callbacks, including custom launch values.
        macro_rules! control {
            ($default:expr) => {{
                use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
                const DEFAULT: f32 = $default;
                static VALUE: AtomicU32 = AtomicU32::new(DEFAULT.to_bits());
                Some(LiveControl {
                    read: || f32::from_bits(VALUE.load(Relaxed)),
                    write: |v| VALUE.store(v.map_or(DEFAULT, |n| n as f32).to_bits(), Relaxed),
                })
            }};
        }
        assert!(
            LIVE_PICTURE
                .set(LivePicture {
                    rr_scale: Some(|scale| assert_eq!(scale, Some(1.0 / 3.0))),
                    rr_preset: Some(|p| assert!(matches!(p, Some(0 | 4..=6) | None))),
                    exposure: control!(0.13),
                    brightness: control!(1.17),
                    peak: control!(975.0),
                    mapper: control!(2.0),
                    vignette: control!(0.625),
                    dof: control!(1.0),
                })
                .is_ok()
        );
        visual_controls_fit_beside_their_saved_settings();
        let mut s = menu_with_options();
        let select = |s: &mut State, page, entry| {
            s.menu.page = page;
            s.menu.cursor[page] = on_page(s, page)
                .iter()
                .position(|&row| row == entry)
                .unwrap();
            act_on(s, CONFIRM);
            assert!(s.menu.edit.is_some());
            show(s);
        };
        select(&mut s, HDR_FX_PAGE, Entry::Visual(Visual::Exposure));
        assert_eq!(Visual::Exposure.live_value().unwrap() as f32, 0.13);
        act_on(&mut s, RIGHT);
        assert_eq!(Visual::Exposure.live_value().unwrap() as f32, 0.25);
        act_on(&mut s, BACK);
        assert_eq!(Visual::Exposure.live_value().unwrap() as f32, 0.13);
        act_on(&mut s, CONFIRM);
        act_on(&mut s, LEFT);
        act_on(&mut s, CONFIRM);
        assert_eq!(Visual::Exposure.live_value().unwrap() as f32, 0.0);

        select(&mut s, HDR_FX_PAGE, Entry::Visual(Visual::Brightness));
        assert_eq!(Visual::Brightness.live_value().unwrap() as f32, 1.17);
        act_on(&mut s, RIGHT);
        assert_eq!(Visual::Brightness.live_value().unwrap() as f32, 1.25);
        act_on(&mut s, BACK);
        assert_eq!(Visual::Brightness.live_value().unwrap() as f32, 1.17);
        act_on(&mut s, CONFIRM);
        act_on(&mut s, LEFT);
        act_on(&mut s, CONFIRM);
        assert_eq!(Visual::Brightness.live_value().unwrap() as f32, 1.125);
        assert_eq!(Visual::Exposure.live_value().unwrap() as f32, 0.0);

        Visual::Peak.preview(Some(975.0));
        select(&mut s, HDR_FX_PAGE, Entry::Visual(Visual::Peak));
        act_on(&mut s, LEFT);
        assert_eq!(Visual::Peak.live_value().unwrap() as f32, 900.0);
        act_on(&mut s, BACK);
        assert_eq!(Visual::Peak.live_value().unwrap() as f32, 975.0);
        Visual::Peak.preview(Some(1000.0));
        select(&mut s, HDR_FX_PAGE, Entry::Visual(Visual::Peak));
        act_on(&mut s, RIGHT);
        assert_eq!(Visual::Peak.live_value().unwrap() as f32, 1200.0);
        act_on(&mut s, CONFIRM);
        assert_eq!(Visual::Peak.live_value().unwrap() as f32, 1200.0);
        select(&mut s, HDR_FX_PAGE, Entry::Visual(Visual::Mapper));
        act_on(&mut s, RIGHT);
        assert_eq!(Visual::Mapper.live_value().unwrap() as f32, 3.0);
        close_with(&mut s, TOGGLE);
        assert_eq!(Visual::Mapper.live_value().unwrap() as f32, 2.0);
        s.menu.open = true;

        let sr = s
            .opts
            .iter()
            .find(|o| o.def.target == Target::UpscalerScale)
            .unwrap()
            .wanted;
        select(&mut s, RAY_TRACING_PAGE, Entry::Visual(Visual::RrMode));
        act_on(&mut s, LEFT);
        assert_eq!(s.menu.rr_mode, None);
        act_on(&mut s, CONFIRM);
        assert_eq!(Visual::RrMode.text(&s.menu, None), "ultra performance");
        for label in ["auto", "D", "E", "F", "Launch default"] {
            select(&mut s, RAY_TRACING_PAGE, Entry::Visual(Visual::RrPreset));
            act_on(&mut s, RIGHT);
            act_on(&mut s, CONFIRM);
            assert_eq!(Visual::RrPreset.text(&s.menu, None), label);
        }
        assert_eq!(
            s.opts
                .iter()
                .find(|o| o.def.target == Target::UpscalerScale)
                .unwrap()
                .wanted,
            sr
        );
        assert!(s.file.text().trim().is_empty());

        let dof = s
            .opts
            .iter()
            .position(|o| o.def.key == "depth_of_field")
            .unwrap();
        s.path = std::env::temp_dir().join(format!("larp-visual-menu-{}.ini", std::process::id()));
        std::fs::write(&s.path, "[picture]\ndepth_of_field = default\n").unwrap();
        for enabled in [false, true] {
            select(&mut s, HDR_FX_PAGE, Entry::Saved(dof));
            act_on(&mut s, RIGHT);
            act_on(&mut s, CONFIRM);
            assert_eq!(dof_enabled(), enabled);
            assert_eq!(s.opts[dof].queued, None);
            let text = std::fs::read_to_string(&s.path).unwrap();
            assert!(text.contains(if enabled {
                "depth_of_field = on"
            } else {
                "depth_of_field = off"
            }));
        }
        let vignette = s.opts.iter().position(|o| o.def.key == "vignette").unwrap();
        let row = Entry::Saved(vignette);
        select(&mut s, HDR_FX_PAGE, row);
        act_on(&mut s, RIGHT);
        assert_eq!(Vignette::strength(), 0.0);
        close_with(&mut s, TOGGLE);
        assert_eq!(Vignette::strength(), 0.625);
        s.menu.open = true;
        select(&mut s, HDR_FX_PAGE, row);
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert_eq!(Vignette::strength(), 0.0);
        assert_eq!(s.opts[vignette].written(), Some(0.0));
        assert!(
            std::fs::read_to_string(&s.path)
                .unwrap()
                .contains("vignette = off")
        );

        // The next run keeps both mask sites, even with a saved off choice.
        s.menu = Menu {
            open: true,
            ..Menu::default()
        };
        Vignette::apply(Some(1.0));
        poll_with_pad_ids(&mut s, 0, false, &[], [0; BACK_PADS]);
        assert_eq!(Vignette::strength(), 0.0);
        select(&mut s, HDR_FX_PAGE, row);
        act_on(&mut s, RIGHT);
        assert_eq!(Vignette::strength(), 1.0);
        act_on(&mut s, BACK);
        assert_eq!(Vignette::strength(), 0.0);
        select(&mut s, HDR_FX_PAGE, row);
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert_eq!(Vignette::strength(), 1.0);
        assert!(
            std::fs::read_to_string(&s.path)
                .unwrap()
                .contains("vignette = on")
        );
        std::fs::remove_file(s.path).unwrap();
    }

    #[test]
    fn title_tabs_fit_with_room_between_spans_on_every_page() {
        for page in 0..PAGE_COUNT {
            let title = title_bar(page);
            assert_eq!(title.spans.len(), 2);
            assert_eq!(title.spans[0].text, "Settings");
            assert_eq!(title.spans[1].text, format!("[{}]", PAGE_NAMES[page]));
            assert_eq!(title.spans[1].tone, Tone::Value);
            let mut end = 0;
            for span in &title.spans {
                assert!(span.column > end, "{span:?}");
                end = span.column + span.text.chars().count() as u16;
                assert!(end < COLUMNS, "{span:?}");
            }
        }
        assert_eq!(panel_tabs().len(), PAGE_COUNT);
    }

    #[test]
    fn page_keys_and_arrows_wrap_and_preserve_scroll_positions() {
        let mut s = menu_with_options();
        assert_eq!(s.menu.page, 0);
        for page in 0..PAGE_COUNT {
            assert_eq!(s.menu.page, page);
            assert_eq!((s.menu.cursor[page], s.menu.top[page]), (0, 0));
            let count = if page == CONTROLS_PAGE { control_rows().len() } else { on_page(&s, page).len() };
            act_on(&mut s, UP);
            if count > VISIBLE {
                assert!(s.menu.top[page] > 0, "page {page} ({}) should scroll", PAGE_NAMES[page]);
            }
            act_on(&mut s, NEXT_PAGE);
        }
        assert_eq!(s.menu.page, 0);
        let positions = (s.menu.cursor, s.menu.top);
        let prev_order: Vec<_> = (0..PAGE_COUNT).rev().collect();
        let next_order: Vec<_> = (1..PAGE_COUNT).chain([0]).collect();
        for (action, order) in [
            (PREV_PAGE, prev_order.as_slice()),
            (RIGHT, next_order.as_slice()),
            (LEFT, prev_order.as_slice()),
        ] {
            for &page in order {
                act_on(&mut s, action);
                assert_eq!(s.menu.page, page);
                assert_eq!((s.menu.cursor, s.menu.top), positions);
            }
        }
    }

    #[test]
    fn the_selected_angle_is_the_slider_and_the_other_a_row() {
        let mut s = menu_with_options();
        s.menu.page = CAMERA_WORLD_PAGE;
        let list = on_page(&s, CAMERA_WORLD_PAGE);
        let row = |target| list.iter().position(|&item| matches!(item, Entry::Saved(i) if s.opts[i].def.target == target)).unwrap();
        let (first, third, other) = (row(Target::FirstPersonFov), row(Target::ThirdPersonFov), row(Target::DrawScale));
        let option = |row: usize| match list[row] {
            Entry::Saved(o) => o,
            _ => unreachable!(),
        };
        for (cursor, slider) in [(other, first), (first, first), (third, third), (other, first)] {
            s.menu.cursor[CAMERA_WORLD_PAGE] = cursor;
            show(&mut s);
            let shown = s.menu.slider.as_ref().unwrap();
            assert!(shown.row == slider && shown.is_of(option(slider)), "at {cursor}");
        }
        // What is tried out on one leaves the other alone, and goes again.
        s.menu.cursor[CAMERA_WORLD_PAGE] = third;
        show(&mut s);
        act_on(&mut s, CONFIRM);
        act_on(&mut s, RIGHT);
        act_on(&mut s, RIGHT);
        assert!(crate::settings::third_person_fov().is_some());
        act_on(&mut s, BACK);
        assert_eq!(crate::settings::third_person_fov(), None);
        overlay::hide();
    }

    #[test]
    fn fov_slider_activates_only_on_camera_world_while_its_row_is_visible() {
        let mut s = menu_with_options();
        show(&mut s);
        assert!(s.menu.slider.is_none());
        s.menu.page = CAMERA_WORLD_PAGE;
        show(&mut s);
        assert_eq!(s.menu.page, CAMERA_WORLD_PAGE);
        assert!(s.menu.slider.is_some());
        let row = on_page(&s, CAMERA_WORLD_PAGE)
            .iter()
            .position(|&item| matches!(item, Entry::Saved(i) if s.opts[i].def.target == Target::FirstPersonFov))
            .unwrap();
        // Navigating away from Camera & World deactivates the slider.
        s.menu.cursor[CAMERA_WORLD_PAGE] = row;
        act_on(&mut s, CONFIRM);
        show(&mut s);
        assert!(s.menu.slider.is_some() && s.menu.edit.is_some());
        act_on(&mut s, CONFIRM);
        act_on(&mut s, NEXT_PAGE);
        show(&mut s);
        assert!(s.menu.slider.is_none());
        act_on(&mut s, PREV_PAGE);
        show(&mut s);
        assert_eq!(s.menu.cursor[CAMERA_WORLD_PAGE], row);
        assert!(s.menu.slider.is_some());
        overlay::hide();
    }

    #[test]
    fn pad_controls_are_live_without_keyboard_bindings_and_cancel_is_inert() {
        // The hardware settings are shared with the device threads.
        const CHILD: &str = "LARP_TEST_PAD_CONTROLS";
        if std::env::var_os(CHILD).is_none() {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    std::thread::current().name().unwrap(),
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env("LARP_MNK", "0")
                .env("LARP_DS_TRIGGER_STRENGTH", "strong")
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success() && log.contains("1 passed"),
                "{log}{}",
                String::from_utf8_lossy(&out.stderr)
            );
            return;
        }
        let mut s = open_menu();
        s.menu.page = CONTROLS_PAGE;
        for setting in PadControl::ALL {
            let at = control_rows()
                .iter()
                .position(|row| matches!(row, ControlRow::Pad(p) if *p == setting))
                .unwrap();
            s.menu.cursor[CONTROLS_PAGE] = at;
            assert_eq!(setting.current(), 0);
            for action in [CONFIRM, RIGHT, BACK] {
                act_on(&mut s, action);
            }
            assert_eq!(setting.current(), 0);
            for i in 1..=setting.choices().len() {
                for action in [CONFIRM, RIGHT, CONFIRM] {
                    act_on(&mut s, action);
                }
                let selected = i % setting.choices().len();
                assert_eq!(setting.current(), selected);
                assert_eq!(
                    control_row_view(ControlRow::Pad(setting)).1,
                    setting.choices()[selected]
                );
            }
        }
        assert!(s.file.text().trim().is_empty());
    }

    #[test]
    fn automatic_pad_layout_is_one_switch_outside_the_action_list() {
        let rows = control_rows();
        assert_eq!(rows.iter().filter(|r| matches!(r, ControlRow::AutoPadLayout)).count(), 1);
        assert_eq!(control_choice_count(ControlRow::AutoPadLayout), 2);
        assert_eq!(control_choice_text(ControlRow::AutoPadLayout, 0), "off");
        assert_eq!(control_choice_text(ControlRow::AutoPadLayout, 1), "on");
        assert!(!mnk::CONTROLS.iter().any(|m| m.key == "AutoPadLayout"));
    }

    #[test]
    fn close_returns_gameplay_at_the_deadline_and_tracks_only_the_original_press() {
        for (action, keys) in [(TOGGLE, &[0x79][..]), (BACK, &[0x1b][..]), (PAD_BACK, &[][..])] {
            let mut s = open_menu();
            // Controls accepts Back without a settings file or picture rows.
            s.menu.page = CONTROLS_PAGE;
            assert!(poll(&mut s, action, true, keys));
            assert!(!s.menu.open);
            assert!(poll(&mut s, action, true, keys));
            s.menu.swallow.as_mut().unwrap().deadline = Instant::now();
            let mut moving = keys.to_vec();
            moving.push(b'W');
            assert!(!poll(&mut s, action | UP, true, &moving));
            assert_eq!(s.menu.swallow.as_ref().unwrap().sources, action);
            assert!(!poll(&mut s, UP, true, b"W"));
            assert!(s.menu.swallow.is_none());
            assert!(!poll(&mut s, 0, false, &[]));
            assert!(!poll(&mut s, BACK, true, &[0x1b]));
        }
    }

    #[test]
    fn closing_back_follows_only_continuous_visible_connections() {
        use crate::modules::gameinput::back_sample;
        let sample = |reports: &[(u64, bool)]| back_sample(true, Some((1, true)), true, reports);
        let hid = sample(&[(8, true)]);
        let replaced = sample(&[(7, true), (8, false)]);
        let disconnected = sample(&[(7, true)]);
        let overlap = back_sample(false, Some((1, true)), false, &[(8, true)]);
        let host = back_sample(false, Some((1, true)), false, &[]);
        let script = back_sample(false, None, true, &[]);
        let script_on_idle_pad = back_sample(false, Some((1, false)), true, &[]);
        assert_eq!(script_on_idle_pad.held, SCRIPT_BACK);
        let both = back_sample(false, Some((1, true)), true, &[]);
        assert_eq!(hid.held, PAD_BACK << 4);
        assert_eq!(sample(&[(7, false), (8, true)]).held, 0);
        assert_eq!(both.held, PAD_BACK | SCRIPT_BACK);
        assert_eq!(overlap.held, PAD_BACK | (PAD_BACK << 4));
        let read = |s: &mut State, b: BackPads| poll_with_pad_ids(s, b.held, b.held != 0, &[], b.ids);
        for (first, next, last, taken) in [
            (hid, hid, hid, true),
            (hid, replaced, replaced, false),
            (hid, replaced, hid, false),
            (hid, disconnected, disconnected, false),
            (overlap, host, host, true),
            (overlap, hid, hid, true),
            (host, both, script, false),
            (script, both, host, false),
            (script_on_idle_pad, both, host, false),
            (both, script, script, true),
            (host, host, back_sample(false, Some((2, true)), false, &[]), false),
            (both, hid, hid, false),
        ] {
            let mut s = open_menu();
            s.menu.page = CONTROLS_PAGE;
            assert!(read(&mut s, first));
            assert!(!s.menu.open);
            s.menu.swallow.as_mut().unwrap().deadline = Instant::now() + Duration::from_secs(3600);
            assert!(read(&mut s, next));
            s.menu.swallow.as_mut().unwrap().deadline = Instant::now();
            assert!(!read(&mut s, last));
            assert_eq!(s.menu.swallow.is_some(), taken, "{first:?} -> {next:?} -> {last:?}");
        }
    }

    fn poll_back(s: &mut State, sources: u32) -> bool {
        let keys: &[u8] = if sources & BACK != 0 { &[0x1b] } else { &[] };
        poll(s, sources, sources != 0, keys)
    }

    #[test]
    fn back_handoff_without_a_neutral_poll_keeps_only_the_grace_period() {
        for (first, second) in [(BACK, PAD_BACK), (PAD_BACK, BACK), (PAD_BACK, PAD_BACK << 1)] {
            let mut s = open_menu();
            s.menu.page = CONTROLS_PAGE;
            assert!(poll_back(&mut s, first));
            assert!(!s.menu.open);
            assert!(poll_back(&mut s, second));
            s.menu.swallow.as_mut().unwrap().deadline = Instant::now();
            assert!(!poll_back(&mut s, second));
            assert!(s.menu.swallow.is_none());
        }
    }

    #[test]
    fn back_handoff_during_overlap_waits_only_for_continuous_closing_presses() {
        for (first, second) in [(BACK, PAD_BACK), (PAD_BACK, BACK), (PAD_BACK << 4, PAD_BACK << 1)] {
            let mut s = open_menu();
            s.menu.page = CONTROLS_PAGE;
            assert!(poll_back(&mut s, first));
            s.menu.swallow.as_mut().unwrap().deadline = Instant::now();
            assert!(!poll_back(&mut s, first | second));
            assert_eq!(s.menu.swallow.as_ref().unwrap().sources, first);
            assert!(!poll_back(&mut s, second));
            assert!(s.menu.swallow.is_none());

            // Both closed together. Once released, the first button cannot
            // take over again when the second is finally released.
            let mut s = open_menu();
            s.menu.page = CONTROLS_PAGE;
            assert!(poll_back(&mut s, first | second));
            s.menu.swallow.as_mut().unwrap().deadline = Instant::now();
            assert!(!poll_back(&mut s, second));
            assert!(!poll_back(&mut s, first | second));
            assert_eq!(s.menu.swallow.as_ref().unwrap().sources, second);
            assert!(!poll_back(&mut s, first));
            assert!(s.menu.swallow.is_none());
        }
    }

    #[test]
    fn back_handoff_does_not_turn_edit_cancel_into_a_second_navigation_press() {
        let mut s = open_menu();
        // Redraw an in-memory settings row without loading live bindings.
        s.opts = crate::settings::options(&s.path, &s.file);
        s.opts.retain(|o| o.def.key == "reflection_quality");
        s.menu.page = QUALITY_PAGE;
        s.menu.edit = Some(0);
        assert!(poll_back(&mut s, PAD_BACK));
        assert!(s.menu.open && s.menu.edit.is_none());
        let mut ids = [0; BACK_PADS];
        ids[0] = 7;
        assert!(poll_with_pad_ids(&mut s, PAD_BACK, true, &[], ids));
        assert!(s.menu.open);
        assert!(poll_back(&mut s, PAD_BACK | BACK));
        assert!(poll_back(&mut s, BACK));
        assert!(s.menu.open);
        assert!(poll_back(&mut s, 0));
        assert!(poll_back(&mut s, BACK));
        assert!(!s.menu.open);
    }

    #[test]
    fn a_neutral_poll_releases_immediately_but_drift_and_unrelated_holds_are_bounded() {
        let mut s = open_menu();
        assert!(poll(&mut s, TOGGLE, true, &[0x79]));
        assert!(!poll(&mut s, 0, false, &[]));
        assert!(!poll(&mut s, 0, true, b"W"));

        // A trigger or mild drift contributes only to "anything". Larger
        // left-stick drift also contributes a menu direction.
        for (held, keys) in [(0, &[][..]), (UP, &[][..]), (0, &b"W"[..]), (BACK, &[0x1b][..])] {
            let mut s = open_menu();
            assert!(poll(&mut s, TOGGLE | held, true, &[0x79]));
            assert!(poll(&mut s, held, true, keys));
            s.menu.swallow.as_mut().unwrap().deadline = Instant::now();
            assert!(!poll(&mut s, held, true, keys));
            assert!(s.menu.swallow.is_none());
            assert!(!poll(&mut s, held, true, keys));
        }
    }

    #[test]
    fn reopening_cancels_the_previous_hold_and_a_new_back_press_is_not_the_old_one() {
        let mut s = open_menu();
        assert!(poll(&mut s, TOGGLE, true, &[0x79]));
        assert!(poll(&mut s, 0, true, &[]));
        assert!(poll(&mut s, TOGGLE, true, &[0x79]));
        assert!(s.menu.open && s.menu.swallow.is_none());
        assert!(poll(&mut s, 0, false, &[]));
        s.menu.page = CONTROLS_PAGE;
        assert!(poll(&mut s, PAD_BACK, true, &[]));
        assert!(poll(&mut s, 0, true, &[]));
        s.menu.swallow.as_mut().unwrap().deadline = Instant::now();
        assert!(!poll(&mut s, PAD_BACK, true, &[]));
    }

    #[test]
    fn escape_cancels_even_when_confirm_releases_in_the_same_poll() {
        for confirm in [0, CONFIRM] {
            let mut s = open_menu();
            s.menu.rebind = Some(Rebind { control_idx: 0, wait_release: true, ignored: Vec::new() });
            assert!(poll(&mut s, CONFIRM, true, &[0x0d]));
            assert!(poll(&mut s, confirm | BACK, true, &[0x1b]));
            assert!(s.menu.open && s.menu.rebind.is_none());
            assert_eq!(s.menu.note.as_deref(), Some("Rebind cancelled."));
            assert!(poll(&mut s, BACK, true, &[0x1b, b'K']));
            assert!(s.menu.open && s.menu.rebind.is_none());
        }
    }

    #[test]
    fn escape_beats_a_fresh_key_and_click_on_release_or_during_rebind() {
        use windows_sys::Win32::UI::WindowsAndMessaging::WM_LBUTTONDOWN;

        // The bindings store and mouse queue are process-wide. An empty file
        // loads built-in defaults. Block the atomic writer even on regression.
        const CHILD: &str = "LARP_TEST_REBIND_ESCAPE";
        let Some(root) = std::env::var_os(CHILD) else {
            let root = std::env::temp_dir().join(format!("larp-rebind-{}", std::process::id()));
            std::fs::create_dir(&root).unwrap();
            let path = root.join("bindings.ini");
            std::fs::File::create_new(&path).unwrap();
            let blocker = path.with_extension("ini.new");
            std::fs::create_dir(&blocker).unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
                .env(CHILD, &root)
                .env("LARP_MNK", "1")
                .env("LARP_MNK_BINDINGS", &path)
                .env("LARP_DATA_DIR", &path)
                .output();
            std::fs::remove_dir(blocker).unwrap();
            std::fs::remove_file(path).unwrap();
            std::fs::remove_dir(root).unwrap();
            let output = output.unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("1 passed;"),
                "{stdout}{}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        };
        let root = std::path::PathBuf::from(root);
        let path = root.join("bindings.ini");
        assert_eq!(root.parent(), Some(std::env::temp_dir().as_path()));
        assert_eq!(std::env::var_os("LARP_MNK_BINDINGS").as_deref(), Some(path.as_os_str()));
        assert!(path.is_file() && path.with_extension("ini.new").is_dir());
        assert_eq!(mnk::bindings_path(), Some(path));

        for (capturing, click) in [(false, false), (true, false), (true, true)] {
            let mut s = open_menu();
            s.menu.page = CONTROLS_PAGE;
            s.menu.cursor[CONTROLS_PAGE] = control_rows()
                .iter()
                .position(|r| matches!(r, ControlRow::Bind(0)))
                .unwrap();
            assert!(poll(&mut s, CONFIRM, true, &[0x0d, b'W']));
            assert!(s.menu.rebind.as_ref().unwrap().wait_release);
            if capturing {
                assert!(poll(&mut s, 0, true, b"W"));
                assert!(!s.menu.rebind.as_ref().unwrap().wait_release);
            }
            if click {
                assert_eq!(mnk::window_message(std::ptr::null_mut(), WM_LBUTTONDOWN, 0, 0), Some(0));
            }
            // K precedes Escape so ordinary first-key selection would try to save.
            assert!(poll(&mut s, BACK, true, &[b'W', b'K', 0x1b]));
            assert!(s.menu.open && s.menu.rebind.is_none());
            // A save attempt, including a failed one, reports a different note.
            assert_eq!(s.menu.note.as_deref(), Some("Rebind cancelled."));
            assert_eq!(mnk::take_rebind_mouse_vk(), None);
            assert!(poll(&mut s, BACK, true, &[b'W', b'K', 0x1b]));
            assert!(s.menu.open);

            // Start another edit without releasing W or K. Neither key nor
            // the cancelled click may complete it, even after both keys lift.
            assert!(poll(&mut s, CONFIRM, true, &[0x0d, b'W', b'K']));
            assert!(poll(&mut s, 0, true, b"WK"));
            assert!(poll(&mut s, 0, true, b"WK"));
            assert!(poll(&mut s, 0, false, &[]));
            let rb = s.menu.rebind.as_mut().unwrap();
            assert!(!rb.wait_release);
            assert_eq!(rb.next_key(b"K"), Some(b'K'));
            assert!(poll(&mut s, BACK, true, &[0x1b]));
            assert_eq!(s.menu.note.as_deref(), Some("Rebind cancelled."));
        }
    }

    #[test]
    fn rebind_ignores_preexisting_keys_and_f10_can_always_close() {
        let mut s = open_menu();
        s.menu.rebind = Some(Rebind { control_idx: 0, wait_release: true, ignored: Vec::new() });
        assert!(poll(&mut s, CONFIRM, true, &[0x0d, b'W']));
        assert!(poll(&mut s, 0, true, b"W"));
        let rb = s.menu.rebind.as_mut().unwrap();
        assert!(!rb.wait_release);
        assert_eq!(rb.next_key(b"W"), None);
        assert_eq!(rb.next_key(&[b'W', 0x10, b'K']), Some(b'K'));
        assert_eq!(rb.next_key(&[]), None);
        assert_eq!(rb.next_key(b"W"), Some(b'W'));
        // Escape cancels the rebind. A held Escape must not close the menu too.
        assert!(poll(&mut s, BACK, true, &[0x1b]));
        assert!(s.menu.open && s.menu.rebind.is_none());
        assert!(poll(&mut s, BACK, true, &[0x1b]));
        assert!(s.menu.open);
        assert!(poll(&mut s, BACK | TOGGLE, true, &[0x1b, 0x79]));
        assert!(!s.menu.open);
        for wait_release in [false, true] {
            let mut s = open_menu();
            s.menu.rebind = Some(Rebind { control_idx: 0, wait_release, ignored: Vec::new() });
            assert!(poll(&mut s, CONFIRM | TOGGLE, true, &[0x0d, 0x79]));
            assert!(!s.menu.open && s.menu.rebind.is_none());
            s.menu.swallow.as_mut().unwrap().deadline = Instant::now();
            assert!(!poll(&mut s, TOGGLE, true, &[0x79]));
            assert_eq!(s.menu.swallow.as_ref().unwrap().sources, TOGGLE);
            assert!(!poll(&mut s, CONFIRM, true, &[0x0d]));
        }
    }

    #[test]
    fn reflection_quality_waits_for_restart_in_both_directions() {
        check_restart_quality("reflection_quality", 0x4c4, 3);
    }

    #[test]
    fn local_shadows_wait_for_restart_in_both_directions() {
        check_restart_quality("rt_local_shadows", 0x58c, 3);
    }

    #[test]
    fn gi_quality_waits_for_restart_in_both_directions() {
        check_restart_quality("global_illumination_quality", 0x4a8, 3);
    }

    #[test]
    fn gi_restart_preserves_the_default_ultra_clamp() {
        check_restart_quality("global_illumination_quality", 0x4a8, 2);
    }

    fn check_restart_quality(key: &str, offset: usize, ultra: i32) {
        use crate::settings::{BLOCK_SIZE, applying, load};
        use std::sync::atomic::Ordering;

        // load and applying touch process-wide settings shared with other tests.
        const CHILD: &str = "LARP_TEST_QUALITY_RESTART";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
                .env(CHILD, "1")
                .env("LARP_RT_GI_ULTRA", if ultra == 3 { "1" } else { "0" })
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

        let root = std::env::temp_dir().join(format!("larp-quality-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("settings.ini");
        std::fs::write(&path, format!("[untested]\n{key} = default\n")).unwrap();
        let apply = |title: i32| {
            let mut block = [0u8; BLOCK_SIZE];
            block[offset..offset + 4].copy_from_slice(&title.to_le_bytes());
            // SAFETY: this test owns a complete, writable settings block.
            unsafe { applying(block.as_mut_ptr()) };
            i32::from_le_bytes(block[offset..offset + 4].try_into().unwrap())
        };
        load(path.clone());
        assert_eq!(apply(0), 0);
        for (actions, saved, title, current, next) in [
            (&[LEFT][..], "ultra", 0, 0, ultra),
            (&[LEFT][..], "high", 1, ultra, 2),
            (&[RIGHT, RIGHT, RIGHT][..], "low", 1, 2, 0),
            (&[LEFT][..], "default", 1, 0, 1),
        ] {
            {
                let mut guard = state();
                let s = guard.as_mut().unwrap();
                s.live = true;
                let page = category_page(key);
                s.menu.page = page;
                let rows = on_page(s, page);
                let row = rows.iter()
                    .position(|&item| matches!(item, Entry::Saved(i) if s.opts[i].def.key == key))
                    .unwrap();
                s.menu.cursor[page] = row;
                act_on(s, CONFIRM);
                for &action in actions {
                    act_on(s, action);
                }
                act_on(s, CONFIRM);
                let Entry::Saved(i) = rows[row] else {
                    unreachable!()
                };
                let opt = &s.opts[i];
                assert_eq!(when_text(opt.menu_when(s.live)).0, "next start");
                assert_ne!(opt.wanted, opt.running);
                if opt.running.is_some() {
                    assert_eq!(opt.running_text(), opt.number(f64::from(current)));
                }
                assert_eq!(opt.queued, None);
                assert!(!QUEUED.load(Ordering::Acquire));
            }
            assert_eq!(apply(title), current);
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                format!("[untested]\n{key} = {saved}\n")
            );
            load(path.clone());
            assert_eq!(apply(1), next);
        }

        let mut guard = state();
        let s = guard.as_mut().unwrap();
        s.live = true;
        for (key, when) in [("mirror_quality", When::Reset), ("particle_quality", When::Now)] {
            let i = s.opts.iter().position(|o| o.def.key == key).unwrap();
            assert_eq!(s.opts[i].menu_when(s.live), when);
            change(s, i, Some(1));
            assert_eq!(s.opts[i].queued, Some(Some(1)));
            assert!(QUEUED.swap(false, Ordering::AcqRel));
        }
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn the_limiter_row_fits_and_follows_the_advisor() {
        let r = limiter_row();
        assert_eq!(r.band, Band::Plain);
        assert_eq!(r.spans[0].text, "Limiter:");
        assert!(1 + r.spans[0].text.len() < usize::from(LIMITER_AT));
        assert_eq!(r.spans[1].column, LIMITER_AT);
        // Every summary the advisor makes fits the menu's width.
        assert!(usize::from(LIMITER_AT) + advisor::SUMMARY_MOST <= usize::from(COLUMNS));
        assert!(r.spans[1].text.chars().count() <= advisor::SUMMARY_MOST);
        // Drawing records the advisor's generation, so the menu redraws
        // only when the summary moves.
        let mut s = open_menu();
        s.menu.limiter_seen = u64::MAX;
        show(&mut s);
        assert_ne!(s.menu.limiter_seen, u64::MAX);
        s.menu.page = CONTROLS_PAGE;
        s.menu.limiter_seen = u64::MAX;
        show(&mut s);
        assert_ne!(s.menu.limiter_seen, u64::MAX);
        overlay::hide();
    }

    #[test]
    fn upscaler_mode_default_fits_and_resets_without_baking_in_the_profile() {
        use crate::console::{self, Console};
        // The profile and frame-reset hooks are process-wide.
        const CHILD: &str = "LARP_TEST_F10_UPSCALER";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
                .env(CHILD, "1")
                .output().unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && stdout.contains("1 passed;"), "{stdout}{}", String::from_utf8_lossy(&output.stderr));
            return;
        }
        let mut s = open_menu();
        s.path = std::env::temp_dir().join(format!("larp-upscaler-menu-{}.ini", std::process::id()));
        let contents = "[picture]\nupscaler = off\nupscaler_mode = performance\n";
        std::fs::write(&s.path, contents).unwrap();
        s.file = file::File::parse(contents);
        s.opts = crate::settings::options(&s.path, &s.file);
        let i = s.opts.iter().position(|o| o.def.target == Target::UpscalerScale).unwrap();
        s.opts[i].env = None;
        let def = s.opts[i].def;
        assert!(on_page(&s, UPSCALING_PAGE).contains(&Entry::Saved(i)));
        assert!(wrap(def.about, (COLUMNS - 2) as usize).len() <= ABOUT_ROWS);
        assert!(def.label.len() < usize::from(VALUE_AT - LABEL_AT));
        for (profile, label) in [
            (Console::SeriesX, "default (quality)"),
            (Console::SeriesS, "default (quality)"),
            (Console::SeriesX, "default (quality)"),
        ] {
            console::set(profile);
            assert_eq!(s.opts[i].text(None), label);
            assert!(format!("< {label} >").len() < usize::from(WHEN_AT - VALUE_AT));
            assert_eq!(s.opts[i].text(s.opts[i].wanted), "performance");
        }
        console::set(Console::SeriesS);
        let mut request = 0_u8;
        larp_gpu::dlss::reset_hooked(&raw mut request as usize);
        larp_gpu::dlss::render_thread_hooked();
        assert_eq!(s.opts[i].menu_when(s.live), When::Reset);
        let performance = s.opts[i].wanted;
        for choice in [None, performance, None] {
            change(&mut s, i, choice);
            assert_eq!(s.opts[i].running, choice);
            assert_eq!(s.opts[i].text(choice), if choice.is_some() { "performance" } else { "default (quality)" });
            let saved = std::fs::read_to_string(&s.path).unwrap();
            assert!(saved.contains("upscaler = off"));
            assert_eq!(crate::settings::options(&s.path, &file::File::parse(&saved))[i].running, choice);
        }
        std::fs::remove_file(s.path).unwrap();
    }

    static RENO4_MENU_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn reno4_reset_single_activation_preserves_display_and_reloads_defaults() {
        let _lock = RENO4_MENU_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = open_menu();
        s.path = std::env::temp_dir().join(format!("larp-reno4-reset-{}.ini", std::process::id()));
        let text = "[picture]\nhdr = renodx\nhdr_peak_brightness = 1000\nhdr_paper_white = 150\nhdr_ui_nits = 178\nhdr_game_nits = 420\nhdr_tonemap = psychov\nreno4_peak_nits = 446\nhdr_bloom = 30\nvignette = off\n";
        s.file = file::File::parse(text);
        s.opts = crate::settings::options(&s.path, &s.file);
        for o in &mut s.opts {
            o.env = None;
            if matches!(o.def.target, Target::Reno4(_) | Target::HdrUiNits) {
                super::super::ours(o.def.target, o.written());
            }
        }
        let newer = format!("{text}; launcher edit\nframe_rate = 60\n");
        std::fs::write(&s.path, &newer).unwrap();
        s.menu.page = HDR_FX_PAGE;
        let rows = on_page(&s, HDR_FX_PAGE);
        let reset = rows.iter().position(|row| *row == Entry::Reno4Reset).unwrap();
        assert!(matches!(rows[reset-1], Entry::Saved(i) if s.opts[i].def.key == "hdr_vignette"));
        s.menu.cursor[HDR_FX_PAGE] = reset - 1;
        s.menu.top[HDR_FX_PAGE] = reset - 1;
        assert_eq!(larp_gpu::hdr::ui_nits(), 178.0);
        assert!(click::apply(&mut s, overlay::MenuHit::Row(1), click::Press::Left));
        assert!(s.menu.edit.is_none());
        assert_eq!(larp_gpu::hdr::ui_nits(), 203.0);
        let words = larp_gpu::reno4::constants(true, 997.0, 150.0, larp_gpu::hdr::ui_nits()).map(f32::from_bits);
        assert_eq!([words[0], words[1], words[2], words[13], words[28]], [0.0, 997.0, 203.0, 203.0, 1.0]);
        let saved = std::fs::read_to_string(&s.path).unwrap();
        for line in ["hdr = renodx", "hdr_peak_brightness = 1000", "hdr_paper_white = 150", "vignette = off", "frame_rate = 60", "; launcher edit", "hdr_game_nits = 203"] {
            assert!(saved.lines().any(|l| l == line), "{line}");
        }
        let reload = crate::settings::options(&s.path, &file::File::parse(&saved));
        let mut count = 0;
        for o in &reload {
            if matches!(o.def.target, Target::Reno4(_) | Target::HdrUiNits) {
                assert_eq!(o.wanted.is_some(), o.def.target == Target::Reno4(2), "{}", o.def.key);
                count += 1;
            }
        }
        assert_eq!(count, 21);
        larp_gpu::reno4::set(2, None);
        std::fs::remove_file(s.path).unwrap();
    }

    #[test]
    fn reno4_reset_respects_locks_and_invalid_ini() {
        let _lock = RENO4_MENU_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = open_menu();
        s.path = std::env::temp_dir().join(format!("larp-reno4-reset-locked-{}.ini", std::process::id()));
        let text = "[picture]\nhdr_tonemap = psychov\nhdr_ui_nits = 178\n";
        s.file = file::File::parse(text);
        s.opts = crate::settings::options(&s.path, &s.file);
        for opt in &mut s.opts {
            opt.env = (opt.def.target == Target::HdrUiNits).then(|| ("250".to_owned(), 250.0));
        }
        std::fs::write(&s.path, b"invalid\0file").unwrap();
        assert!(reset_reno4(&mut s).is_err());
        assert_eq!(s.file.text(), text);
        assert_eq!(std::fs::read(&s.path).unwrap(), b"invalid\0file");
        std::fs::write(&s.path, text).unwrap();
        s.menu.page = HDR_FX_PAGE;
        s.menu.cursor[HDR_FX_PAGE] = on_page(&s, HDR_FX_PAGE).iter().position(|row| *row == Entry::Reno4Reset).unwrap();
        act_on(&mut s, CONFIRM);
        assert!(s.menu.edit.is_none());
        assert!(s.menu.note.as_deref().unwrap().contains("Kept 1"));
        assert!(std::fs::read_to_string(&s.path).unwrap().contains("hdr_ui_nits = 178"));
        assert_eq!(s.opts.iter().find(|o| o.def.target == Target::HdrUiNits).unwrap().written(), Some(250.0));
        larp_gpu::reno4::set(2, None);
        std::fs::remove_file(s.path).unwrap();
    }

    #[test]
    fn reno4_ui_preview_cancel_save_and_reset() {
        let _lock = RENO4_MENU_TEST.lock().unwrap_or_else(|e| e.into_inner());
        use larp_gpu::hdr::{ask_ui_nits, ui_nits};
        let mut s = open_menu();
        s.path = std::env::temp_dir().join(format!("larp-reno4-menu-{}.ini", std::process::id()));
        let text = "[picture]\nhdr = renodx\nhdr_paper_white = 150\nhdr_ui_nits = 178\n";
        std::fs::write(&s.path, text).unwrap();
        s.file = file::File::parse(text);
        s.opts = crate::settings::options(&s.path, &s.file);
        let i = s.opts.iter().position(|o| o.def.target == Target::HdrUiNits).unwrap();
        s.opts[i].env = None;
        s.menu.page = HDR_FX_PAGE;
        s.menu.cursor[HDR_FX_PAGE] = on_page(&s, HDR_FX_PAGE).iter().position(|e| *e == Entry::Saved(i)).unwrap();
        crate::settings::ours(Target::HdrUiNits, s.opts[i].written());
        assert_eq!(ui_nits(), 178.0);
        act_on(&mut s, CONFIRM);
        act_on(&mut s, LEFT);
        assert_eq!(ui_nits(), 177.0);
        act_on(&mut s, BACK);
        assert_eq!(ui_nits(), 178.0);
        assert_eq!(std::fs::read_to_string(&s.path).unwrap(), text);
        act_on(&mut s, CONFIRM);
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert_eq!(ui_nits(), 179.0);
        let saved = std::fs::read_to_string(&s.path).unwrap();
        assert!(saved.contains("hdr_ui_nits = 179"));
        assert!(saved.contains("hdr_paper_white = 150"));
        act_on(&mut s, CONFIRM);
        act_on(&mut s, DOWN);
        act_on(&mut s, CONFIRM);
        assert_eq!(ui_nits(), 203.0);
        assert_eq!(s.opts[i].wanted, None);
        for (input, expected) in [(0.0, 48.0), (5000.0, 500.0), (f32::NAN, 203.0)] {
            ask_ui_nits(Some(input));
            assert_eq!(ui_nits(), expected);
        }
        std::fs::remove_file(s.path).unwrap();
    }

    #[test]
    fn rain_fix_changes_live_and_reset_restores_the_launcher_default() {
        let mut s = open_menu();
        s.path = std::env::temp_dir().join(format!("larp-rain-menu-{}.ini", std::process::id()));
        let contents = "[picture]\nrain_fix = default\n; keep\n";
        std::fs::write(&s.path, contents).unwrap();
        s.file = file::File::parse(contents);
        s.opts = crate::settings::options(&s.path, &s.file);
        let i = s.opts.iter().position(|o| o.def.target == Target::RainFix).unwrap();
        assert!(on_page(&s, HDR_FX_PAGE).contains(&Entry::Saved(i)));
        assert_eq!(s.opts[i].when(false), When::Now);
        assert_eq!(s.opts[i].written(), None);
        for (pick, expected) in [(Some(1), Some(true)), (Some(0), Some(false)), (None, None)] {
            change(&mut s, i, pick);
            assert_eq!(crate::settings::rain_fix(), expected);
            let saved = std::fs::read_to_string(&s.path).unwrap();
            assert!(saved.contains("; keep"));
            let reread = crate::settings::options(&s.path, &file::File::parse(&saved));
            assert_eq!(reread[i].running, pick);
        }
        std::fs::remove_file(s.path).unwrap();
    }

    /// Every choice of the lighting page reaches `larp_gpu::estimate`, changes something there, and is in the file for the next start.
    #[test]
    fn each_choice_of_the_lighting_page_counts_and_is_kept() {
        use crate::settings::{ours, sun_shadow_layers};
        let mut s = open_menu();
        s.path = std::env::temp_dir().join(format!("larp-light-menu-{}.ini", std::process::id()));
        // As the first ports of the estimates leave them.
        let contents = "[picture]\nlight_estimate = 1.0\nreflection_estimate = 1.0\nlight_limit_smoke = 5x\n; keep\n";
        std::fs::write(&s.path, contents).unwrap();
        s.file = file::File::parse(contents);
        s.opts = crate::settings::options(&s.path, &s.file);
        for o in s.opts.iter().filter(|o| matches!(o.def.target, Target::Estimate(_))) {
            ours(o.def.target, o.written());
        }
        let now = || (larp_gpu::estimate::chosen(), sun_shadow_layers());
        let usual = now();
        assert_eq!(usual, ([1.0, 1.0, 1.0, 0.5, 3.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 5.0, 5.0, 1.0], true));
        for entry in on_page(&s, LIGHT_PAGE) {
            let Entry::Saved(i) = entry else { panic!("{entry:?}") };
            let def = s.opts[i].def;
            let mut seen = Vec::new();
            for pick in 0..def.choices.len() {
                let was = now();
                change(&mut s, i, Some(pick));
                if matches!(def.when, larp_game::settings::When::Start(_)) {
                    // Not in this run: as the next start reads it.
                    assert_eq!(now(), was, "{} is changed at once", def.key);
                    ours(def.target, s.opts[i].written().or(Some(def.choices[pick].value)));
                }
                let is = now();
                assert!(!seen.contains(&is), "{} = {} changes nothing", def.key, def.choices[pick].text);
                seen.push(is);
                let saved = std::fs::read_to_string(&s.path).unwrap();
                assert!(saved.contains(&format!("{} = {}\n", def.key, def.choices[pick].text)) && saved.contains("; keep"), "{saved}");
                assert_eq!(crate::settings::options(&s.path, &file::File::parse(&saved))[i].written(), Some(def.choices[pick].value));
            }
            assert!(seen.contains(&usual), "{}: none is as it was", def.key);
            change(&mut s, i, None);
            if matches!(def.when, larp_game::settings::When::Start(_)) {
                ours(def.target, None);
            }
            assert_eq!(now(), usual, "{} = default", def.key);
        }
        // Off is off whatever the share, and the share is there again after it.
        let find = |of| s.opts.iter().position(|o| o.def.target == Target::Estimate(of)).unwrap();
        use larp_game::settings::EstimateOption;
        let (on, share) = (find(EstimateOption::Light), find(EstimateOption::LightIntensity));
        let (all, smoke) = (find(EstimateOption::All), find(EstimateOption::Smoke));
        change(&mut s, on, Some(0));
        change(&mut s, share, Some(4));
        assert_eq!(larp_gpu::estimate::chosen()[1], 0.0);
        change(&mut s, on, Some(1));
        assert_eq!(larp_gpu::estimate::chosen()[1], 0.8);
        change(&mut s, share, None);
        change(&mut s, on, None);
        assert_eq!(now(), usual);
        // The switch over all of them: nothing is left while it is off, what is chosen meanwhile is kept, and counts after it.
        change(&mut s, all, Some(0));
        assert!(larp_gpu::estimate::nothing_runs() && !sun_shadow_layers());
        change(&mut s, share, Some(4));
        change(&mut s, smoke, Some(3));
        assert!(larp_gpu::estimate::nothing_runs());
        change(&mut s, all, Some(1));
        let (chosen, layers) = now();
        assert_eq!((chosen[0], chosen[1], chosen[13], layers), (1.0, 0.8, 2.0, true));
        change(&mut s, share, None);
        change(&mut s, smoke, None);
        change(&mut s, all, None);
        assert_eq!(now(), usual);
        std::fs::remove_file(s.path).unwrap();
    }

    #[test]
    fn neural_rendering_round_trips_launcher_and_f10_choices() {
        use crate::settings::options;
        use larp_gpu::dlss::nr;

        let mut s = open_menu();
        s.path = std::env::temp_dir().join(format!("larp-nr-menu-{}.ini", std::process::id()));
        let launcher = "[picture]\nneural_rendering = off\nneural_rendering_scale = 75%\n; keep\n";
        std::fs::write(&s.path, launcher).unwrap();
        s.file = file::File::parse(launcher);
        s.opts = options(&s.path, &s.file);
        let find = |target| s.opts.iter().position(|o| o.def.target == target).unwrap();
        let on = find(Target::NeuralRendering);
        let scale = find(Target::NeuralRenderingScale);
        for index in [on, scale] {
            let opt = &s.opts[index];
            assert!(on_page(&s, UPSCALING_PAGE).contains(&Entry::Saved(index)));
            assert!(wrap(opt.def.about, (COLUMNS - 2) as usize).len() <= ABOUT_ROWS);
            assert!(opt.def.label.chars().count() < usize::from(VALUE_AT - LABEL_AT));
            assert_eq!(opt.when(false), When::Now);
            crate::settings::ours(opt.def.target, opt.written());
        }
        assert!(!nr::asked());
        assert_eq!(nr::scale(), 0.75);
        change(&mut s, on, Some(1));
        let step = |text| s.opts[scale].def.choices.iter().position(|c| c.text == text);
        let (sixty, half) = (step("60%"), step("50%"));
        change(&mut s, scale, sixty);
        assert_eq!(nr::scale(), 0.6);
        change(&mut s, scale, half);
        assert!(nr::asked());
        assert_eq!(nr::scale(), 0.5);
        assert!(nr::status().chars().count() <= usize::from(COLUMNS - 2));
        let saved = std::fs::read_to_string(&s.path).unwrap();
        assert!(saved.contains("; keep"));
        let reread = options(&s.path, &file::File::parse(&saved));
        assert_eq!(reread[on].written(), Some(1.0));
        assert_eq!(reread[scale].written(), Some(0.5));
        // F3 switches the same option and saves it.
        toggle_neural_rendering(&mut s);
        assert!(!nr::asked());
        assert!(std::fs::read_to_string(&s.path).unwrap().contains("neural_rendering = off"));
        toggle_neural_rendering(&mut s);
        assert!(nr::asked());
        assert!(std::fs::read_to_string(&s.path).unwrap().contains("neural_rendering = on"));
        change(&mut s, on, Some(2));
        assert!(nr::asked() && nr::force_asked());
        assert!(std::fs::read_to_string(&s.path).unwrap().contains("neural_rendering = force on"));
        // F3 from force on turns it off cleanly.
        toggle_neural_rendering(&mut s);
        assert!(!nr::asked() && !nr::force_asked());
        assert!(std::fs::read_to_string(&s.path).unwrap().contains("neural_rendering = off"));
        // The key itself, while the menu is closed and without Alt.
        let press = |s: &mut State, keys: &[u8]| {
            for held in [keys, &[]] {
                poll_with_pad_ids(s, 0, !held.is_empty(), held, [0; BACK_PADS]);
            }
        };
        press(&mut s, &[0x72]);
        assert!(!nr::asked());
        close(&mut s);
        s.menu.swallow = None;
        press(&mut s, &[0x72, 0xA4]);
        assert!(!nr::asked());
        press(&mut s, &[b'W', 0x72]);
        assert!(nr::asked());
        press(&mut s, &[0x72]);
        assert!(!nr::asked());
        change(&mut s, on, None);
        change(&mut s, scale, None);
        assert!(!nr::asked());
        assert_eq!(nr::scale(), 0.7);
        std::fs::remove_file(s.path).unwrap();
    }

    /// Without the option in the state nothing switches: only who sees the press is looked at.
    #[test]
    fn a_press_of_f3_in_the_menu_does_not_count_after_it_closes() {
        let mut s = open_menu();
        assert!(poll_with_pad_ids(&mut s, 0, true, &[0x72], [0; BACK_PADS]));
        assert!(s.menu.neural_held);
        close(&mut s);
        poll_with_pad_ids(&mut s, 0, true, &[0x72], [0; BACK_PADS]);
        assert!(s.menu.neural_held);
        poll_with_pad_ids(&mut s, 0, false, &[], [0; BACK_PADS]);
        assert!(!s.menu.neural_held);
    }

    /// The screen effects' help texts carry their warnings: each is shown whole in the
    /// panel's rows for it, and each label fits before the value's column.
    #[test]
    fn the_screen_effects_help_fits_the_panel() {
        for key in ["depth_of_field", "vignette", "aim_vignette", "dark_edges", "heat_haze"] {
            let def = larp_game::settings::SETTINGS.iter().find(|s| s.key == key).expect(key);
            let about = wrap(def.about, (COLUMNS - 2) as usize);
            assert!(about.len() <= ABOUT_ROWS, "{key}: {about:?}");
            assert!(def.about.starts_with("Experimental"), "{key}");
            assert!(def.label.chars().count() < usize::from(VALUE_AT - LABEL_AT), "{key}");
        }
    }

    #[test]
    fn changing_upscaler_live_queues_lens_flares_reclamp() {
        let mut s = open_menu();
        s.path = std::env::temp_dir().join(format!("larp-upscaler-lf-{}.ini", std::process::id()));
        let contents = "[picture]\nupscaler = off\n";
        std::fs::write(&s.path, contents).unwrap();
        s.file = file::File::parse(contents);
        s.opts = crate::settings::options(&s.path, &s.file);
        let up = s.opts.iter().position(|o| o.def.target == Target::Upscaler).unwrap();
        let lf = s.opts.iter().position(|o| o.def.key == "lens_flares_screen_res_div_exponent").unwrap();
        s.opts[up].env = None;
        let dlss = s.opts[up].def.choices.iter().position(|c| c.text == "dlss").unwrap();
        let mut request = 0_u8;
        larp_gpu::dlss::reset_hooked(&raw mut request as usize);
        larp_gpu::dlss::render_thread_hooked();
        s.live = true;
        if matches!(s.opts[up].menu_when(s.live), When::Now | When::Reset) {
            QUEUED.store(false, std::sync::atomic::Ordering::Release);
            change(&mut s, up, Some(dlss));
            assert!(s.opts[lf].queued.is_some());
            assert!(QUEUED.swap(false, std::sync::atomic::Ordering::AcqRel));
        }
        let _ = std::fs::remove_file(&s.path);
    }
}
