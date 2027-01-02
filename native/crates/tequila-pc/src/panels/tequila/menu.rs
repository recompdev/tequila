//! Tequila's settings menu (F10): the four pages it has in the other way to run the game, and those for what only this way has.
//!
//! The rows, their order and words, what the keys, a pad and the mouse do, and how the panel is put together are those of
//! `crates/larp-hle/src/settings/menu.rs` (adapted there from VODKA v0.8.0 and larp-more-better v0.7.0, GPL-3.0-or-later). What a choice does goes
//! through [`crate::settings`]; the picture of it is made by `tequila-overlay`.
use crate::settings::when_of;
use std::time::{Duration, Instant};

use larp_game::settings::{Ours, Setting, Target, When};
use tequila_input::mnk;
use tequila_overlay::overlay::{self, Band, MenuHit, Panel, Row, Span, Tone, advisor};

use super::controls;
use super::mods_page::ModsPage;
use super::tune_page::TunePage;
use crate::panels::f1;
use crate::render;
use crate::settings::{self, Shown};

pub(super) const UP: u32 = f1::UP;
pub(super) const DOWN: u32 = f1::DOWN;
pub(super) const LEFT: u32 = f1::LEFT;
pub(super) const RIGHT: u32 = f1::RIGHT;
pub(super) const CONFIRM: u32 = f1::CONFIRM;
pub(super) const BACK: u32 = f1::BACK;
pub(super) const PREV_PAGE: u32 = f1::PREV_PAGE;
pub(super) const NEXT_PAGE: u32 = f1::NEXT_PAGE;
const TOGGLE: u32 = f1::TOGGLE;
const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(90);
/// The game gets no input until what closed the menu is let go, for this long at the most.
const SWALLOW_MAX: Duration = Duration::from_secs(2);

pub(super) const COLUMNS: u16 = 76;
/// Options shown at once; the list scrolls past them.
pub(super) const VISIBLE: usize = 14;
pub(super) const LABEL_AT: u16 = 2;
pub(super) const VALUE_AT: u16 = 34;
/// Where the Neural Rendering resolution's value begins: its names are long, and end before [`VALUE_AT`].
pub(super) const SCALE_AT: u16 = 18;
pub(super) const WHEN_AT: u16 = 60;
pub(super) const ABOUT_ROWS: usize = 2;
pub(super) const EFFECT_ROWS: usize = 2;

pub(super) const DISPLAY_PAGE: usize = 0;
pub(super) const UPSCALING_PAGE: usize = 1;
/// Who makes the extra pictures, how many, and what keeps the delay low with them.
pub(super) const FRAME_GEN_PAGE: usize = 2;
pub(super) const RAY_TRACING_PAGE: usize = 3;
pub(super) const HDR_FX_PAGE: usize = 4;
pub(super) const CAMERA_WORLD_PAGE: usize = 5;
pub(super) const QUALITY_PAGE: usize = 6;
pub(super) const TEXTURES_LOD_PAGE: usize = 7;
/// "Tune my PC": finds the settings for a frame rate (`tune_page`).
pub(super) const TUNE_PAGE: usize = 8;
pub(super) const AUDIO_PAGE: usize = 9;
pub(super) const INTERFACE_PAGE: usize = 10;
pub(super) const CONTROLS_PAGE: usize = 11;
/// The installed mods, to be looked at (`mods_page`).
pub(super) const MODS_PAGE: usize = 12;
pub(super) const PAGE_COUNT: usize = 13;

pub(super) fn page_names() -> [&'static str; PAGE_COUNT] {
    let t = larp_core::i18n::text;
    [
        t("menu.f10.tab.display"),
        t("menu.f10.tab.upscaling"),
        t("menu.f10.tab.frame_generation"),
        t("menu.f10.tab.ray_tracing"),
        t("menu.f10.tab.hdr_fx"),
        t("menu.f10.tab.camera_world"),
        t("menu.f10.tab.quality"),
        t("menu.f10.tab.textures_lod"),
        t("menu.f10.tune.tab"),
        t("menu.f10.tab.audio"),
        t("menu.f10.tab.interface"),
        t("menu.f10.tab.controls"),
        t("menu.f10.mods.tab"),
    ]
}

pub(super) fn panel_tabs() -> Vec<String> {
    page_names().into_iter().map(str::to_owned).collect()
}

type Pick = Option<usize>;

/// All sliders share the same horizontal track and reset button.
const START: u16 = VALUE_AT;
const END: u16 = WHEN_AT - 3;
const RESET: &str = "[Reset]";

#[derive(Default)]
pub(super) struct Menu {
    pub(super) open: bool,
    pub(super) page: usize,
    /// Per page: the option the cursor is on and the first one shown.
    pub(super) cursor: [usize; PAGE_COUNT],
    pub(super) top: [usize; PAGE_COUNT],
    /// While a value is being chosen: its index in the option's picks (0 the default).
    pub(super) edit: Option<usize>,
    /// While that is tried out at once: what stands in the file.
    tried: Option<(&'static str, Pick)>,
    dragging: bool,
    pub(super) rebind: Option<controls::Rebind>,
    pub(super) capture: Option<controls::Capture>,
    pub(super) held: u32,
    repeat: Option<(u32, Instant)>,
    swallow: Option<(u32, Instant)>,
    /// A line for the next panel.
    pub(super) note: Option<String>,
    limiter_seen: u64,
    raw_seen: &'static str,
    rr_paused: bool,
    vipt_seen: String,
    exit_pending: bool,
    pub(super) mods: ModsPage,
    pub(super) tune: TunePage,
}

/// Explicit category assignment for every setting key. Returns `None` only
/// for unknown keys (caught by `every_shown_setting_lands_in_a_category`).
pub(super) fn page_of_key(key: &str) -> Option<usize> {
    Some(match key {
        // 1. Display
        "resolution" | "display_mode" | "frame_rate" | "sync_interval" | "scaling_mode" | "supersampling"
        | "aspect_ratio" | "stretch" | "pace" | "pause_bars" | "cutscene_bars" | "pause_idle"
        | "skip_intro" | "skip_start" | "dark_title" | "keep_awake" | "record_side"
        | "screenshot_folder" | "photo_mode" | "preload_workers" | "adapter" => DISPLAY_PAGE,

        // 2. Upscaling
        "upscaler" | "upscaler_mode" | "fsr_version" | "upscaler_sharpener" | "upscaler_sharpening" | "dlss_preset"
        | "fsr4_int8" | "neural_rendering" | "neural_rendering_scale" | "nr_passes"
        | "nr_preset" | "nr_style" | "nr_intensity" | "nr_structure" | "nr_tone" | "nr_skin" | "nr_color_tone" => UPSCALING_PAGE,

        // 3. Frame generation & latency
        "frame_generator" | "frame_generation" | "cutscene_gate" | "reflex" | "amd_anti_lag2" | "frame_warp" | "frame_warp_reach" => FRAME_GEN_PAGE,

        // 4. Ray Tracing
        "ray_tracing" | "ray_reconstruction" | "rr_preset" | "beer_rr" | "water_steady" | "water_brightness" | "water_sharpness" | "path_tracing"
        | "standalone_rtao" | "vipt" | "vipt_profile" | "vipt_split"
        | "vipt_vanilla_sun" | "vipt_bounces" | "vipt_half_paths" | "vipt_cells"
        | "vipt_fused_guides" | "rt_high_detail" | "vipt_local_shadows" | "vipt_local_shadow_cap"
        | "distant_rt_shadows" | "hw_rt_host" | "hw_rt_positions"
        | "hw_rt_compact" | "full_reflections" | "reflection_estimate" | "light_estimate"
        | "mirror_light" | "water_light" | "neutral_probe" | "fog_cap" | "shadow_lift"
        | "rt_directional_shadows" | "rt_local_shadows" | "rt_lod_light_shadows"
        | "rt_dynamic_shadows" | "steady_indirect_light" => RAY_TRACING_PAGE,

        // 5. HDR & FX
        "hdr" | "dolby_vision" | "hdr_peak_brightness" | "hdr_peak_nits" | "hdr_black_level" | "hdr_brightness"
        | "hdr_paper_white" | "hdr_ui_nits" | "hdr_brightness_multiplier" | "exposure" | "gamma"
        | "hdr_tonemap" | "reno4_peak_nits" | "hdr_game_nits" | "hdr_gamut_target"
        | "hdr_exposure" | "hdr_highlights" | "hdr_shadows" | "hdr_contrast"
        | "hdr_saturation" | "hdr_blowout" | "hdr_black_floor" | "hdr_grade_strength"
        | "hdr_scotopic_shift" | "hdr_local_exposure_shadow" | "hdr_local_exposure_highlight" | "hdr_local_exposure_detail"
        | "hdr_bloom" | "hdr_lens_flares" | "hdr_dynamic_gradient" | "hdr_vignette"
        | "color_temperature" | "depth_of_field" | "vignette" | "aim_vignette" | "dark_edges"
        | "darkening_strength" | "heat_haze" | "yellow_filter" | "lens_flare" | "motion_blur"
        | "motion_blur_limit" | "motion_blur_scale" | "taa" | "rain_fix" | "weather" => HDR_FX_PAGE,

        // 6. Camera & World
        "first_person" | "first_person_fov" | "third_person_fov" | "pad_first_person" | "first_person_key" | "first_person_prompt"
        | "camera_notice" | "draw_scale" | "crowd_density" | "traffic_density" | "texture_detail"
        | "sharper_textures" | "mip_bias" | "leave_out" | "nvapi_cvv" => CAMERA_WORLD_PAGE,

        // 7. Quality (untested engine lighting / shadows / reflections / water / volumetrics / etc.)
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

        // 8. Textures & LOD (untested streaming, LODs, per-asset limits)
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

        // 9. Audio
        "audio_device" | "audio_volume" | "audio_mute_background" | "audio_speakers"
        | "audio_latency" | "audio_cores" | "audio_realtime" | "dsp_gain" => AUDIO_PAGE,

        // 10. Interface
        "menu_key" => INTERFACE_PAGE,
        "f10_style" | "overlay_mode" | "overlay_key" | "panel_scale" | "panel_opacity"
        | "panel_corner" | "perf_alerts" | "hud_placement" | "hud_scale" | "screen_overlay" => INTERFACE_PAGE,

        _ => return None,
    })
}

/// Category page for a setting; unknown future keys default to Display so nothing disappears.
fn page_of(def: &Setting) -> usize {
    page_of_key(def.key).unwrap_or(DISPLAY_PAGE)
}

/// Curated ordering within each category so related controls sit together.
const DISPLAY_ORDER: &[&str] = &[
    "display_mode", "frame_rate", "sync_interval", "scaling_mode", "supersampling",
    "aspect_ratio", "stretch", "pace", "pause_bars", "cutscene_bars", "pause_idle",
    "skip_intro", "skip_start", "dark_title", "keep_awake", "record_side",
    "screenshot_folder", "photo_mode", "preload_workers", "adapter",
];
const UPSCALING_ORDER: &[&str] = &[
    "upscaler", "upscaler_mode", "fsr_version", "upscaler_sharpener", "upscaler_sharpening", "dlss_preset",
    "fsr4_int8", "neural_rendering", "neural_rendering_scale", "nr_passes",
    "nr_preset", "nr_style", "nr_intensity", "nr_structure", "nr_tone", "nr_skin", "nr_color_tone",
];
/// Who makes them, how many, when they rest, then the delay.
const FRAME_GEN_ORDER: &[&str] = &["frame_generator", "frame_generation", "cutscene_gate", "reflex", "amd_anti_lag2", "frame_warp", "frame_warp_reach"];
const RAY_TRACING_ORDER: &[&str] = &[
    "ray_tracing", "ray_reconstruction", "rr_preset", "beer_rr", "water_steady", "water_brightness", "water_sharpness",
    "vipt", "vipt_profile", "vipt_split",
    "vipt_vanilla_sun", "vipt_bounces", "vipt_half_paths", "vipt_cells",
    "vipt_fused_guides", "rt_high_detail", "vipt_local_shadows", "vipt_local_shadow_cap",
    "standalone_rtao", "path_tracing", "distant_rt_shadows", "hw_rt_host", "hw_rt_positions",
    "hw_rt_compact", "full_reflections", "reflection_estimate", "light_estimate",
    "mirror_light", "water_light", "neutral_probe", "fog_cap", "shadow_lift",
    "rt_directional_shadows", "rt_local_shadows", "rt_lod_light_shadows", "rt_dynamic_shadows",
    "steady_indirect_light",
];
const HDR_FX_ORDER: &[&str] = &[
    "hdr", "dolby_vision", "hdr_peak_brightness", "hdr_peak_nits", "hdr_black_level", "hdr_brightness",
    "hdr_paper_white", "hdr_ui_nits",
    "hdr_tonemap", "reno4_peak_nits", "hdr_game_nits", "hdr_gamut_target",
    "hdr_exposure", "hdr_highlights", "hdr_shadows", "hdr_contrast",
    "hdr_saturation", "hdr_blowout", "hdr_black_floor", "hdr_grade_strength",
    "hdr_scotopic_shift", "hdr_local_exposure_shadow", "hdr_local_exposure_highlight", "hdr_local_exposure_detail",
    "hdr_bloom", "hdr_lens_flares", "hdr_dynamic_gradient", "hdr_vignette",
    "hdr_brightness_multiplier", "exposure", "gamma", "color_temperature",
    "depth_of_field", "vignette", "aim_vignette", "dark_edges", "darkening_strength",
    "heat_haze", "yellow_filter", "lens_flare", "motion_blur", "motion_blur_limit",
    "motion_blur_scale", "taa", "rain_fix", "weather",
];
const CAMERA_WORLD_ORDER: &[&str] = &[
    "first_person", "first_person_fov", "third_person_fov", "pad_first_person", "first_person_key", "first_person_prompt",
    "camera_notice", "draw_scale", "crowd_density", "traffic_density", "texture_detail",
    "sharper_textures", "mip_bias", "leave_out", "nvapi_cvv",
];
const AUDIO_ORDER: &[&str] = &[
    "audio_device", "audio_volume", "audio_mute_background", "audio_speakers",
    "audio_latency", "audio_cores", "audio_realtime", "dsp_gain",
];
const INTERFACE_ORDER: &[&str] = &[
    "menu_key",
    "f10_style", "overlay_mode", "overlay_key", "panel_scale", "panel_opacity",
    "panel_corner", "perf_alerts", "hud_placement", "hud_scale", "screen_overlay",
];

/// A row that is pressed, and has no choices.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    ResetReno4,
    /// Streamline, where it is left out because of how earlier starts ended; whether the next one has it again.
    Streamline(bool),
}

/// The options on a page.
struct PageRows {
    options: Vec<Shown>,
    button: Option<(usize, Button)>,
}

impl PageRows {
    fn len(&self) -> usize {
        self.options.len() + usize::from(self.button.is_some())
    }

    fn get(&self, n: usize) -> Option<&Shown> {
        match self.button {
            Some((i, _)) if i == n => None,
            Some((i, _)) if i < n => self.options.get(n - 1),
            _ => self.options.get(n),
        }
    }

    fn button(&self, n: usize) -> Option<Button> {
        self.button.filter(|&(i, _)| i == n).map(|(_, button)| button)
    }
}

fn on_page(page: usize) -> PageRows {
    let mut all: Vec<_> = settings::shown().into_iter().filter(|o| !o.def.at_launch() && page_of(o.def) == page).collect();
    if page == FRAME_GEN_PAGE && render::antilag::requested().is_none() {
        all.retain(|o| o.def.target != Target::Ours(Ours::AntiLag2));
    }
    if page == RAY_TRACING_PAGE && std::env::var("LARP_LEGACY_PT").ok().as_deref() != Some("1") {
        all.retain(|o| o.def.key != "path_tracing");
    }
    if page == HDR_FX_PAGE && render::hdr::is_renodx() {
        all.retain(|o| !matches!(o.def.key, "hdr_brightness_multiplier" | "hdr_peak_nits"));
    }
    let order: &[&str] = match page {
        DISPLAY_PAGE => DISPLAY_ORDER,
        UPSCALING_PAGE => UPSCALING_ORDER,
        FRAME_GEN_PAGE => FRAME_GEN_ORDER,
        RAY_TRACING_PAGE => RAY_TRACING_ORDER,
        HDR_FX_PAGE => HDR_FX_ORDER,
        CAMERA_WORLD_PAGE => CAMERA_WORLD_ORDER,
        AUDIO_PAGE => AUDIO_ORDER,
        INTERFACE_PAGE => INTERFACE_ORDER,
        _ => &[],
    };
    if !order.is_empty() {
        all.sort_by_key(|o| order.iter().position(|&k| k == o.def.key).unwrap_or(usize::MAX));
    }
    let below = |key: &str| all.iter().position(|o| o.def.key == key).map(|i| i + 1);
    let reset = below("hdr_vignette").map(|i| (i, Button::ResetReno4));
    let streamline = || Some((below("frame_generation")?, Button::Streamline(render::streamline::kept_out()?)));
    let button = reset.or_else(streamline);
    PageRows { options: all, button }
}

/// The row behind the options that gives the card's memory back at once.
fn flush_row(page: usize, options: usize) -> Option<usize> {
    (page == TEXTURES_LOD_PAGE).then_some(options)
}

fn index(pick: Pick) -> usize {
    pick.map_or(0, |i| i + 1)
}

fn pick(index: usize) -> Pick {
    index.checked_sub(1)
}

pub(super) fn label(def: &Setting) -> &'static str {
    let key = format!("setting.{}.label", def.key);
    if let Some(translated) = larp_core::i18n::lookup(&key) {
        return translated;
    }
    match def.key {
        "rr_preset" => "RR Preset",
        // (A slider's value stands closer to its label, and this one has a name too.)
        "neural_rendering_scale" => "NR Resolution",
        _ => def.label,
    }
}

fn about_text(def: &Setting) -> &'static str {
    let key = format!("setting.{}.about", def.key);
    larp_core::i18n::lookup(&key).unwrap_or(def.about)
}

fn default_is_off(def: &Setting) -> bool {
    matches!(def.key, "pad_first_person" | "amd_anti_lag2") || matches!(def.target, Target::SharperTextures | Target::PathTracing | Target::StandaloneRtao | Target::Vipt | Target::ViptSplit)
}

/// The choice a row's list is opened at.
fn begins_at(o: &Shown) -> usize {
    if let Some(near) = between_rates(o) {
        return index(Some(near));
    }
    if default_is_off(o.def) { index(o.pick).max(1) } else { index(o.pick) }
}

/// The step nearest to a frame rate that is none of the menu's: the launcher's field takes any. None: it is one of them, or nothing is chosen.
fn between_rates(o: &Shown) -> Option<usize> {
    let rate = o.usual.parse::<f64>().ok().filter(|r| o.def.key == "frame_rate" && o.pick.is_none() && (10.0..=1000.0).contains(r))?;
    let away = |i: usize| (o.def.choices[i].value - rate).abs();
    let near = (0..o.def.choices.len()).min_by(|&a, &b| away(a).total_cmp(&away(b)))?;
    (away(near) >= 1e-4).then_some(near)
}

/// A key as the menu says it: by its choice's word.
fn key_name(word: &str) -> String {
    match word {
        "pageup" => "Page Up".into(),
        "pagedown" => "Page Down".into(),
        "scrolllock" => "Scroll Lock".into(),
        _ => word[..1].to_uppercase() + &word[1..],
    }
}

/// The key that opens this menu, as the menu says it.
pub(crate) fn menu_key_name() -> String {
    let vk = f64::from(crate::panels::menu_key());
    let choices = larp_game::settings::SETTINGS.iter().find(|s| s.target == Target::MenuKey).map_or(&[][..], |s| s.choices);
    choices.iter().find(|c| c.value == vk).map_or_else(|| "F10".into(), |c| key_name(c.text))
}

/// Whether so many pictures to a frame (5x and 6x) are only for ANR, and for DLSS on a card that makes them by itself.
fn past_4x(def: &Setting, to: Pick) -> bool {
    to.is_some_and(|i| def.choices[i].value > 3.0)
}

/// Whether somebody else has the key of this choice (or the generator does not make so many pictures), so that the menu passes it over. (After VK v0.9.1's `shortcut_conflict`, GPL-3.0-or-later. The
/// default is always to be had, so that there is a way back.)
fn taken(def: &Setting, to: Pick) -> bool {
    if def.target == Target::FrameGeneration {
        return past_4x(def, to) && !to.is_some_and(|i| render::generate::makes_past_4x(def.choices[i].value as u32));
    }
    let vk = to.map_or(0, |i| def.choices[i].value as u8);
    if def.target == Target::MenuKey {
        return vk != 0 && crate::panels::not_for_menu(vk);
    }
    if vk != 0 && matches!(def.target, Target::OverlayKey | Target::FirstPersonKey) && crate::panels::is_menu_key(vk.into()) {
        return true;
    }
    match def.target {
        _ if vk == 0 => false,
        Target::OverlayKey => crate::screenshot::is_key(vk.into()) || crate::panels::is_first_person_key(vk.into(), 0) || mnk::control_on(vk),
        Target::FirstPersonKey => crate::panels::is_overlay_key(vk.into()),
        _ => false,
    }
}

/// The choice `by` places on from the edit index `e`, or the next after it that is to be had.
fn step(def: &Setting, e: usize, by: usize) -> usize {
    let n = def.choices.len() + 1;
    (1..=n).map(|i| (e + i * by) % n).find(|&to| !taken(def, pick(to))).unwrap_or(e)
}

pub(super) fn text(o: &Shown, pick: Pick) -> String {
    let target = o.def.target;
    if o.def.key.ends_with("_key") {
        return pick.map_or_else(|| format!("default ({})", key_name(&o.usual)), |i| key_name(o.def.choices[i].text));
    }
    if target == Target::PathTracing {
        return ["Off", "Lite", "Full"][pick.unwrap_or(0)].into();
    }
    if matches!(target, Target::StandaloneRtao | Target::Vipt | Target::ViptSplit) {
        return if pick == Some(1) { "On" } else { "Off" }.into();
    }
    if matches!(target, Target::Ours(
        Ours::ViptVanillaSun | Ours::ViptBounces | Ours::ViptHalfPaths | Ours::ViptCells |
        Ours::ViptFusedGuides | Ours::RtHighDetail | Ours::ViptLocalShadows | Ours::ViptLocalShadowCap
    )) {
        let value = match pick.map_or(o.usual.as_str(), |i| o.def.choices[i].text) {
            "on" => larp_core::i18n::text("menu.choice.on"),
            "off" => larp_core::i18n::text("menu.choice.off"),
            "auto" => larp_core::i18n::text("menu.choice.auto"),
            "stock" => larp_core::i18n::text("menu.choice.vipt_stock"),
            other => other,
        };
        return match pick {
            Some(_) => value.to_owned(),
            None => format!("{} ({value})", larp_core::i18n::text("menu.value.default")),
        };
    }
    if o.def.key == "pad_first_person" {
        return match pick {
            Some(1) => "Square/X + D-Pad Down",
            Some(2) => "L3 + R3",
            Some(3) => "Steam Grip",
            Some(4) => "Triangle/Y + D-Pad Down",
            _ => "Off",
        }.into();
    }
    if target == Target::NeuralRenderingScale {
        let part = pick.map_or(o.usual.as_str(), |i| o.def.choices[i].text);
        return larp_game::settings::nr_scale_name(part).map_or_else(|| part.into(), |name| format!("{part} {name}"));
    }
    // (What was chosen, and what is shown where the generator makes fewer.)
    if target == Target::FrameGeneration
        && pick == o.pick
        && let Some(i) = pick
        && let Some(less) = render::generate::fewer_than(o.def.choices[i].value as u32)
    {
        return format!("{} ({less})", o.def.choices[i].text);
    }
    match pick {
        Some(i) if o.def.key == "depth_of_field" && o.def.choices[i].text == "cutscenes" => "Cutscenes only".into(),
        // A render scale between the steps, from the launcher's slider.
        None if target == Target::UpscalerScale && o.usual.parse::<f32>().is_ok() => format!("custom ({:.0}%)", o.usual.parse().unwrap_or(1.0_f32) * 100.0),
        // And a frame rate from the launcher's field.
        None if between_rates(o).is_some() => format!("custom ({})", o.usual),
        None if o.def.key == "aim_vignette" => "Follow dark edges".into(),
        None if matches!(target, Target::Warmth | Target::Darkening | Target::NrColorTone | Target::NrPasses | Target::SharperTextures | Target::Ours(Ours::AudioVolume | Ours::AudioDevice | Ours::WaterBrightness)) => o.usual.clone(),
        None if matches!(target, Target::FirstPersonFov | Target::ThirdPersonFov) => "Game default".into(),
        Some(i) if matches!(target, Target::FirstPersonFov | Target::ThirdPersonFov) => format!("{} deg", o.def.choices[i].text),
        Some(i) if target == Target::Upscaler && o.def.choices[i].text == "off" => "Game Default (TAAU)".into(),
        Some(i) if is_anr(o.def, i) => if render::upscaler::anr_may_come() { "ANR (Experimental)" } else { "ANR (not installed)" }.into(),
        Some(i) if target == Target::Reno4(0) => ["Vanilla", "Vanilla+", "PhotopicDRT", "PsychoV-37", "SDR"][i].into(),
        Some(i) if target == Target::Reno4(12) => ["Auto", "DCI-P3", "BT.2020"][i].into(),
        None if target == Target::Reno4(0) => "Vanilla".into(),
        None if matches!(target, Target::Reno4(_) | Target::HdrUiNits) => o.usual.clone(),
        Some(i) if target == Target::Hdr => ["Off", "HDR10", "RenoDX HDR"][i].into(),
        Some(i) if target == Target::NrStyle => ["Standard", "Natural", "Cinematic", "Style 3"].get(i).copied().unwrap_or(o.def.choices[i].text).into(),
        None if target == Target::NrStyle => "default (Standard)".into(),
        Some(i) if target == Target::NrPreset => larp_game::settings::NR_PRESET_NAMES.get(i).copied().unwrap_or(o.def.choices[i].text).into(),
        None if target == Target::NrPreset => "default (Auto)".into(),
        Some(i) if target == Target::ViptProfile => ["Normal", "Light", "High", "Max"][i].into(),
        None if target == Target::ViptProfile => "default (Normal)".into(),
        Some(i) => o.def.choices[i].text.into(),
        None if o.usual.is_empty() => "title".into(),
        None if target.in_block() => format!("title ({})", o.usual),
        None => format!("default ({})", o.usual),
    }
}

/// Whether this choice is Apex Neural Rendering.
fn is_anr(def: &Setting, choice: usize) -> bool {
    matches!(def.target, Target::Upscaler | Target::FrameGenerator) && def.choices[choice].text == "anr"
}

/// Why an option does nothing while ANR is the upscaler: it is dimmed then, and stays as it is.
fn not_with_anr(o: &Shown, anr: bool) -> Option<&'static str> {
    if !anr {
        return None;
    }
    match o.def.target {
        Target::DlssPreset | Target::RrPreset => Some("ANR has one model of its own. This counts again with DLSS."),
        // (One that is on can still be switched off.)
        Target::PathTracing if o.pick.is_none_or(|i| o.def.choices[i].value == 0.0) => Some("Path Tracing works with DLSS only for now. Choose DLSS as the upscaler first."),
        _ => None,
    }
}

fn has_track(def: &Setting) -> bool {
    matches!(def.target, Target::Reno4(1..=11 | 14..=33) | Target::HdrUiNits | Target::FirstPersonFov | Target::ThirdPersonFov | Target::Warmth | Target::Darkening | Target::NrColorTone | Target::NeuralRenderingScale | Target::Ours(Ours::AudioVolume | Ours::WaterBrightness))
}

/// Slider positions use edit indices. FOV includes the game default on its track.
/// The percentage tracks reserve reset for the default (custom for darkening).
fn track_range(def: &Setting) -> (usize, usize) {
    let first = match def.target {
        Target::FirstPersonFov | Target::ThirdPersonFov => 0,
        Target::Darkening => 2, // default, custom, 0%, ...
        _ => 1,
    };
    (first, def.choices.len())
}

fn track_index(o: &Shown, edit: usize) -> usize {
    if edit == 0 && o.def.target == Target::Reno4(1) {
        return index(o.def.choices.iter().position(|c| c.text == "1000"));
    }
    if edit == 0 && matches!(o.def.target, Target::Reno4(_) | Target::HdrUiNits | Target::Warmth | Target::NrColorTone | Target::NeuralRenderingScale | Target::NrPasses | Target::Ours(Ours::AudioVolume | Ours::WaterBrightness)) {
        return index(o.def.choices.iter().position(|c| c.text == o.usual));
    }
    edit
}

/// What the player sees at once while he goes through the choices, before one is kept.
fn previews(def: &Setting) -> bool {
    has_track(def) || matches!(def.target, Target::Reno4(_) | Target::Exposure | Target::SharperTextures | Target::Ours(Ours::WaterSteady | Ours::WaterSharpness)) || (def.key == "vignette" && def.when == When::Now)
}

fn when_text(when: When) -> (&'static str, Tone) {
    match when {
        When::Now => ("now", Tone::Now),
        When::Reset => ("now, resets", Tone::Now),
        When::Start(_) => ("next start", Tone::Later),
    }
}

fn when_said(when: When) -> String {
    match when {
        When::Now => larp_core::i18n::text("menu.effect.now").to_owned(),
        When::Reset => larp_core::i18n::text("menu.effect.reset").to_owned(),
        When::Start(why) => larp_core::i18n::format("menu.effect.start", &[&why]),
    }
}

#[derive(Clone, Copy)]
enum MaxRt {
    Pending,
    Off,
    Active,
    Ready,
    Paused,
    Inactive,
}

impl MaxRt {
    fn of(o: &Shown, state: &str) -> Self {
        // The default and an explicit "off" have the same effect. An edit
        // still being previewed hasn't changed the saved preference yet.
        let on = |pick: Pick| pick.is_some_and(|i| o.def.choices[i].value == 1.0);
        if on(o.running) != on(o.pick) {
            Self::Pending
        } else if !on(o.pick) {
            Self::Off
        } else if state.starts_with("Active:") {
            Self::Active
        } else if state.starts_with("Ready,") {
            Self::Ready
        } else if state == render::raw::LOW_VRAM {
            Self::Paused
        } else {
            Self::Inactive
        }
    }

    fn badge(self) -> (&'static str, Tone) {
        match self {
            Self::Pending => ("next start", Tone::Later),
            Self::Off => ("off", Tone::Dim),
            Self::Active => ("active", Tone::Now),
            Self::Ready => ("ready", Tone::Now),
            Self::Paused => ("paused", Tone::Later),
            Self::Inactive => ("inactive", Tone::Later),
        }
    }

    fn effect(self) -> &'static str {
        let key = match self {
            Self::Pending => "menu.f10.max_rt.pending",
            Self::Off => "menu.f10.max_rt.off",
            Self::Active => "menu.f10.max_rt.active",
            Self::Ready => "menu.f10.max_rt.ready",
            Self::Paused => "menu.f10.max_rt.paused",
            Self::Inactive => "menu.f10.max_rt.inactive",
        };
        larp_core::i18n::text(key)
    }
}

/// How an option stands, where somebody can say.
fn status(o: &Shown) -> String {
    let def = o.def;
    if matches!(def.target, Target::Reno4(_) | Target::HdrUiNits) && !(render::hdr::on() && render::hdr::is_renodx()) {
        return "Requires active RenoDX HDR.".into();
    }
    if matches!(def.key, "hdr_peak_brightness" | "hdr_black_level" | "hdr_brightness" | "hdr_paper_white" | "hdr_brightness_multiplier" | "hdr_peak_nits" | "dolby_vision") && !render::hdr::on() {
        return larp_core::i18n::text("menu.f10.hdr_inactive").to_owned();
    }
    match def.target {
        Target::Hdr => render::hdr::status(),
        Target::Upscaler => upscaler(o),
        Target::UpscalerScale => settings::drawn_status(),
        Target::FsrVersion => render::upscaler::fsr_status(),
        Target::FrameGeneration | Target::FrameGenerator => render::generate::status(),
        Target::FrameWarp | Target::FrameWarpReach => render::warp::status(),
        Target::NeuralRendering | Target::NeuralRenderingScale | Target::NrLevel(_) | Target::NrPreset | Target::NrStyle | Target::NrPasses | Target::NrColorTone => render::neural::status(),
        Target::PerfAlerts => advisor::status(),
        Target::Ours(what @ (Ours::WaterSteady | Ours::WaterBrightness | Ours::WaterSharpness)) => render::raw::water_status(what != Ours::WaterSteady).into(),
        _ => String::new(),
    }
}

/// Which upscaler there is, if it is not the one that was chosen.
fn upscaler(o: &Shown) -> String {
    use render::upscaler::Who;
    let is = match render::upscaler::who() {
        Who::Own => "the game's own",
        Who::Dlss => "DLSS",
        Who::Fsr => "FSR",
        Who::Xess => "XeSS",
        Who::Anr => "ANR",
    };
    if render::upscaler::wants_anr() && is != "ANR" {
        return format!("Runs now: {is}. {}", render::upscaler::anr_stands());
    }
    let wants = o.pick.map(|i| o.def.choices[i].text);
    let same = wants.is_none_or(|w| w.eq_ignore_ascii_case(is) || (w == "off" && is == "the game's own"));
    if same { format!("Runs now: {is}.") } else { format!("Runs now: {is}. Another one counts from the next reset, if this PC has it.") }
}

pub(super) fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
    Span { column, text: text.into(), tone }
}

pub(super) fn row(band: Band, spans: Vec<Span>) -> Row {
    Row { band, spans }
}

pub(super) fn rule() -> Row {
    row(Band::Rule, Vec::new())
}

pub(super) fn title_bar(page: usize) -> Row {
    // Keep the legacy 76-col grid title bar compact; the modern renderers use `Panel::tabs`.
    let names = page_names();
    let name = names.get(page).copied().unwrap_or("Settings");
    let text = format!("[{name}]");
    let width = text.chars().count() as u16 + 1;
    let column = COLUMNS.saturating_sub(width);
    row(Band::Title, vec![span(1, "Settings", Tone::Heading), span(column, text, Tone::Value)])
}

/// What limits the frame rate now, under the title on every page.
pub(super) fn limiter_row() -> Row {
    let (text, tone) = advisor::limiter();
    row(Band::Plain, vec![span(1, "Limiter:", Tone::Dim), span(10, text, tone)])
}

/// So many rows of text, no more and no less. UTF-8 / CJK width-aware.
pub(super) fn wrapped(text: &str, rows: usize, tone: Tone) -> Vec<Row> {
    let width = usize::from(COLUMNS - 2);
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let word_w = larp_core::i18n::display_width(word);
        let line = lines.last_mut().expect("one line at least");
        let line_w = larp_core::i18n::display_width(line);
        if !line.is_empty() && line_w + 1 + word_w <= width {
            line.push(' ');
            line.push_str(word);
        } else if word_w <= width {
            if !line.is_empty() {
                lines.push(word.to_owned());
            } else {
                line.push_str(word);
            }
        } else {
            // Break long space-less tokens (e.g. Chinese sentences) on character boundaries.
            if !line.is_empty() {
                lines.push(String::new());
            }
            for ch in word.chars() {
                let cw = larp_core::i18n::char_width(ch);
                let cur = lines.last_mut().expect("one line at least");
                if !cur.is_empty() && larp_core::i18n::display_width(cur) + cw > width {
                    lines.push(String::new());
                }
                lines.last_mut().expect("one line at least").push(ch);
            }
        }
    }
    lines.resize(rows, String::new());
    lines.into_iter().map(|line| row(Band::Plain, vec![span(1, line, tone)])).collect()
}

impl Menu {
    /// The options of the page that is open, by their keys.
    #[cfg(test)]
    pub(super) fn rows(&self) -> Vec<&'static str> {
        if self.page == CONTROLS_PAGE {
            return vec![""; controls::all().len()];
        }
        if self.page == MODS_PAGE {
            return vec![""; 2 + self.mods.snapshot.as_ref().map_or(0, |s| s.mods.len())];
        }
        if self.page == TUNE_PAGE {
            return vec![""; self.tune_rows()];
        }
        let list = on_page(self.page);
        let mut rows: Vec<_> = list.options.iter().map(|o| o.def.key).collect();
        if let Some((i, button)) = list.button {
            rows.insert(i, if button == Button::ResetReno4 { "reset_reno4" } else { "streamline" });
        }
        if self.page == INTERFACE_PAGE {
            rows.push("exit_game");
        }
        if flush_row(self.page, list.len()).is_some() {
            rows.push("free_vram");
        }
        rows
    }

    /// A poll of the input: `held` are the actions, `keys` the keys that are down. Whether the menu has the input, not the game.
    pub(super) fn poll(&mut self, held: u32, keys: &[u8]) -> bool {
        if let Some(captured) = self.tunes(held) {
            return captured;
        }
        let pressed = held & !std::mem::replace(&mut self.held, held);
        // (F10 closes it also while it waits for a key.)
        if pressed & TOGGLE != 0 {
            if self.open {
                if self.keep_shown() {
                    self.close(TOGGLE);
                } else {
                    self.show();
                }
            } else {
                self.open = true;
                self.swallow = None;
                self.show();
            }
            return true;
        }
        if self.open && self.rebind.is_some() {
            if self.listens(pressed, held, keys) {
                self.show();
            }
            return true;
        }
        let now = Instant::now();
        if self.open && self.capture.is_some() {
            if self.captures(tequila_input::chord_buttons(&tequila_input::pads_now()), held, keys, now) {
                self.show();
            }
            return true;
        }
        if !self.open {
            return match self.swallow {
                Some((by, until)) if held & by != 0 && now < until => true,
                _ => {
                    self.swallow = None;
                    false
                }
            };
        }
        let mut act = pressed;
        match self.repeat {
            _ if pressed & DIRECTIONS != 0 => {
                let d = pressed & DIRECTIONS;
                self.repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
            }
            Some((d, _)) if held & d == 0 => self.repeat = None,
            Some((d, at)) if now >= at => {
                act |= d;
                self.repeat = Some((d, now + REPEAT_EVERY));
            }
            _ => {}
        }
        if self.deletes_hotkey(keys) {
            self.show();
        }
        if act != 0 {
            self.act(act);
            if self.open {
                self.show();
            }
        } else if self.limiter_seen != advisor::generation()
            || (self.page == RAY_TRACING_PAGE
                && (self.rr_paused != render::raw::rr_paused() || render::raw::armed() && self.raw_seen != render::raw::status() || self.vipt_seen != render::vipt::status()))
        {
            self.show();
        }
        true
    }

    pub(super) fn close(&mut self, by: u32) {
        self.put_back();
        self.exit_pending = false;
        mnk::set_capturing_rebind(false);
        // (The next look at the mods reads the disk anew.)
        self.mods.snapshot = None;
        self.tune.closes();
        tequila_input::set_capturing_chord(false);
        self.capture = None;
        self.swallow = Some((self.held & by, Instant::now() + SWALLOW_MAX));
        (self.open, self.edit, self.rebind, self.repeat, self.note, self.dragging) = (false, None, None, None, None, false);
        overlay::hide();
    }

    /// F10 while a value is being chosen keeps the one that is shown: it was lost without a word. (Not what is tried out at once, whose row asks for
    /// it to be confirmed.) False: it could not be saved, and the menu stays to say so.
    fn keep_shown(&mut self) -> bool {
        let Some(e) = self.edit else { return true };
        let list = on_page(self.page);
        let Some(o) = list.get(self.cursor[self.page]).filter(|o| !previews(o.def) && e != begins_at(o)) else { return true };
        self.note = None;
        self.keep(o, pick(e));
        self.note.is_none()
    }

    /// What was only tried out is again as it was.
    fn put_back(&mut self) {
        if let Some((key, pick)) = self.tried.take()
            && let Err(why) = settings::try_pick(key, pick)
        {
            tracing::warn!("menu: {key}: {why}");
        }
    }

    pub(super) fn scroll(&mut self) {
        let (at, top) = (self.cursor[self.page], &mut self.top[self.page]);
        if at < *top {
            *top = at;
        } else if at >= *top + VISIBLE {
            *top = at + 1 - VISIBLE;
        }
    }

    /// Moves the cursor in a list of `all`, or to another page; whether `act` was that.
    pub(super) fn moves(&mut self, act: u32, all: usize) -> bool {
        let (page, all) = (self.page, all.max(1));
        let at = self.cursor[page].min(all - 1);
        if act & UP != 0 {
            self.cursor[page] = (at + all - 1) % all;
        } else if act & DOWN != 0 {
            self.cursor[page] = (at + 1) % all;
        } else if act & (LEFT | PREV_PAGE) != 0 {
            self.page = (page + PAGE_COUNT - 1) % PAGE_COUNT;
        } else if act & (RIGHT | NEXT_PAGE) != 0 {
            self.page = (page + 1) % PAGE_COUNT;
        } else {
            return false;
        }
        self.scroll();
        true
    }

    fn act(&mut self, act: u32) {
        if self.page == CONTROLS_PAGE {
            return self.act_on_controls(act);
        }
        if self.page == MODS_PAGE {
            return self.act_on_mods(act);
        }
        if self.page == TUNE_PAGE {
            return self.act_on_tune(act);
        }
        let list = on_page(self.page);
        self.note = None;
        let all = list.len() + usize::from(self.page == INTERFACE_PAGE || self.page == TEXTURES_LOD_PAGE);
        let at = self.cursor[self.page].min(all.saturating_sub(1));
        if self.edit.is_none() && self.moves(act, all) {
            self.exit_pending = false;
            return;
        }
        if flush_row(self.page, list.len()) == Some(at) && act & CONFIRM != 0 {
            let begins = render::flush::ask();
            self.note = Some(if begins { "Freeing VRAM: takes about ten seconds" } else { "Already freeing VRAM: wait a few seconds" }.into());
            return;
        }
        if self.page == INTERFACE_PAGE && at == list.len() {
            return self.exit_action(act, crate::system::end);
        }
        if let Some(button) = list.button(at).filter(|_| act & CONFIRM != 0) {
            self.note = match button {
                Button::ResetReno4 => Some(match settings::reset_reno4() {
                    Ok(()) => "RenoDX settings reset to defaults".into(),
                    Err(why) => {
                        tracing::warn!("Couldn't reset RenoDX settings: {why}");
                        "Couldn't reset RenoDX settings".into()
                    }
                }),
                // (The row says what came of it.)
                Button::Streamline(_) => {
                    render::streamline::picked();
                    None
                }
            };
            return;
        }
        let Some(o) = list.get(at) else {
            if act & BACK != 0 {
                self.close(BACK);
            }
            return;
        };
        if let Some(e) = self.edit {
            return self.adjust(o, e, act);
        }
        if act & CONFIRM != 0 {
            match (&o.fixed, not_with_anr(o, render::upscaler::wants_anr())) {
                (Some((_, by)), _) => self.note = Some(larp_core::i18n::format("menu.note.fixed_by_env", &[by])),
                (None, Some(why)) => self.note = Some(why.into()),
                (None, None) => self.edit = Some(begins_at(o)),
            }
        } else if act & BACK != 0 {
            self.close(BACK);
        }
    }

    pub(super) fn exit_action(&mut self, act: u32, end: impl FnOnce(&str)) {
        if act & BACK != 0 {
            if !std::mem::take(&mut self.exit_pending) {
                self.close(BACK);
            }
        } else if act & CONFIRM != 0 {
            if self.exit_pending {
                self.close(CONFIRM);
                end("the player chose Exit Game in F10");
            } else {
                self.exit_pending = true;
            }
        }
    }

    fn adjust(&mut self, o: &Shown, e: usize, act: u32) {
        let n = o.def.choices.len() + 1;
        if has_track(o.def) || matches!(o.def.target, Target::Reno4(_) | Target::NrPasses) {
            let (first, last) = track_range(o.def);
            let at = track_index(o, e);
            match act {
                _ if act & BACK != 0 => self.leave(),
                _ if act & CONFIRM != 0 => self.keep(o, pick(e)),
                _ if act & DOWN != 0 => self.look_at(o, 0),
                _ if act & LEFT != 0 => self.look_at(o, at.saturating_sub(1).max(first)),
                _ if act & (RIGHT | UP) != 0 => self.look_at(o, (at + 1).clamp(first, last)),
                _ => {}
            }
        } else if default_is_off(o.def) && act & DIRECTIONS != 0 {
            // These switches have no separate default entry.
            let count = o.def.choices.len();
            let step = if act & (UP | LEFT) != 0 { count - 1 } else { 1 };
            self.look_at(o, 1 + (e.saturating_sub(1) + step) % count);
        } else if act & (UP | LEFT) != 0 {
            self.look_at(o, step(o.def, e, n - 1));
        } else if act & (DOWN | RIGHT) != 0 {
            self.look_at(o, step(o.def, e, 1));
        } else if act & CONFIRM != 0 {
            self.keep(o, pick(e));
        } else if act & BACK != 0 {
            self.leave();
        }
    }

    pub(super) fn leave(&mut self) {
        self.put_back();
        self.dragging = false;
        self.exit_pending = false;
        self.edit = None;
    }

    fn look_at(&mut self, o: &Shown, e: usize) {
        self.edit = Some(e);
        if previews(o.def) {
            self.tried.get_or_insert((o.def.key, o.pick));
            if let Err(why) = settings::try_pick(o.def.key, pick(e)) {
                self.note = Some(why);
            }
        }
    }

    /// The choice counts, and is written into the file. (If that fails it stays as it was, and can be tried again.)
    fn keep(&mut self, o: &Shown, to: Pick) {
        let was = self.tried.take().map_or(o.pick, |(_, pick)| pick);
        (self.edit, self.dragging) = (None, false);
        if to == was {
            _ = settings::try_pick(o.def.key, was);
            return;
        }
        if let Err(why) = settings::choose(o.def.key, to) {
            tracing::warn!("menu: {}: {why}", o.def.key);
            _ = settings::try_pick(o.def.key, was);
            self.note = Some(larp_core::i18n::text("menu.f10.save_failed").to_owned());
        }
    }

    // ---- The mouse ------------------------------------------------------------------------------------------------------------------------

    /// A button went down at a place of the window (parts of its width and height): a tab turns to its page, a row gets the cursor, and the row that
    /// has it its next choice (the right button: the one before).
    pub(super) fn click(&mut self, picture: [u32; 2], at: [f32; 2], right: bool) {
        if !self.open || self.rebind.is_some() || self.capture.is_some() {
            return;
        }
        let picture = (picture[0], picture[1]);
        let Some(hit) = overlay::menu_hit(picture, at) else { return };
        match hit {
            MenuHit::SliderTrack(slot) | MenuHit::SliderReset(slot) => {
                if right {
                    return;
                }
                self.leave();
                let n = self.top[self.page] + slot;
                let list = on_page(self.page);
                if list.button(n).is_some() {
                    self.cursor[self.page] = n;
                    self.act(CONFIRM);
                    self.show();
                    return;
                }
                let Some(o) = list.get(n).filter(|o| has_track(o.def) && o.fixed.is_none()) else { return };
                (self.cursor[self.page], self.note) = (n, None);
                if matches!(hit, MenuHit::SliderReset(_)) {
                    self.keep(o, None);
                } else if let Some(column) = overlay::menu_slider_column(picture, at, true) {
                    // Hit testing already identified the row. All tracks use the same horizontal scale.
                    self.drag(o, column, true);
                }
            }
            MenuHit::Tab(i) => {
                if i >= PAGE_COUNT || i == self.page {
                    return;
                }
                self.leave();
                (self.note, self.page) = (None, i);
            }
            MenuHit::Row(n) => {
                let to = self.top[self.page] + n;
                if on_page(self.page).button(to).is_some() {
                    if !right {
                        self.leave();
                        self.cursor[self.page] = to;
                        self.act(CONFIRM);
                        self.show();
                    }
                    return;
                }
                if flush_row(self.page, on_page(self.page).len()) == Some(to) {
                    self.leave();
                    self.cursor[self.page] = to;
                    if !right {
                        self.act(CONFIRM);
                    }
                    self.show();
                    return;
                }
                if self.page == MODS_PAGE {
                    self.click_on_mods(to, right);
                } else if self.page == TUNE_PAGE {
                    self.click_on_tune(to, right);
                } else if to != self.cursor[self.page] {
                    self.leave();
                    (self.note, self.cursor[self.page]) = (None, to);
                } else if self.page == INTERFACE_PAGE && to == on_page(INTERFACE_PAGE).len() {
                    if right {
                        self.exit_pending = false;
                    } else {
                        self.act(CONFIRM);
                    }
                } else if !on_page(self.page).get(to).is_some_and(|o| has_track(o.def)) {
                    if self.edit.is_none() {
                        self.act(CONFIRM);
                    }
                    if self.edit.is_some() {
                        self.act(if right { LEFT } else { RIGHT });
                        self.act(CONFIRM);
                    }
                }
            }
        }
        if self.open {
            self.show();
        }
    }

    /// The track's mark follows the mouse. `at`: where that is; none: outside.
    pub(super) fn dragged(&mut self, picture: [u32; 2], at: Option<[f32; 2]>, down: bool) {
        if !self.dragging {
            return;
        }
        let list = on_page(self.page);
        let current = list.get(self.cursor[self.page]).filter(|o| has_track(o.def) && o.fixed.is_none());
        let column = at.and_then(|at| overlay::menu_slider_column((picture[0], picture[1]), at, true));
        if let (Some(o), Some(column)) = (current, column) {
            if !self.drag(o, column, down) {
                return;
            }
        } else {
            self.leave();
        }
        self.show();
    }

    pub(super) fn drags(&self) -> bool {
        self.dragging
    }

    fn drag(&mut self, o: &Shown, column: f32, down: bool) -> bool {
        let (first, last) = track_range(o.def);
        let part = ((column - f32::from(START)) / f32::from(END - START)).clamp(0.0, 1.0);
        let e = first + (part * (last - first) as f32).round() as usize;
        if self.edit != Some(e) || !self.dragging {
            self.look_at(o, e);
        } else if down {
            return false;
        }
        self.dragging = down;
        if !down {
            self.keep(o, pick(e));
        }
        true
    }

    // ---- The panel ------------------------------------------------------------------------------------------------------------------------

    pub(super) fn show(&mut self) {
        self.limiter_seen = advisor::generation();
        self.rr_paused = self.page == RAY_TRACING_PAGE && render::raw::rr_paused();
        self.raw_seen = if self.page == RAY_TRACING_PAGE { render::raw::status() } else { "" };
        self.vipt_seen = if self.page == RAY_TRACING_PAGE { render::vipt::status() } else { String::new() };
        overlay::show(match self.page {
            CONTROLS_PAGE => self.controls_panel(),
            MODS_PAGE => self.mods_panel(),
            TUNE_PAGE => self.tune_panel(),
            _ => self.panel(self.raw_seen),
        });
    }

    pub(super) fn panel(&mut self, raw_status: &str) -> Panel {
        let list = on_page(self.page);
        let all = list.len() + usize::from(self.page == INTERFACE_PAGE || self.page == TEXTURES_LOD_PAGE);
        let at = self.cursor[self.page].min(all.saturating_sub(1));
        let exit = self.page == INTERFACE_PAGE && at == list.len();
        let paused = self.rr_paused || raw_status == render::raw::LOW_VRAM;
        let top = self.top[self.page].min(at);
        let anr = render::upscaler::wants_anr();
        let about = match self.page {
            DISPLAY_PAGE => larp_core::i18n::text("menu.f10.about.display"),
            UPSCALING_PAGE => larp_core::i18n::text("menu.f10.about.upscaling"),
            FRAME_GEN_PAGE => larp_core::i18n::text("menu.f10.about.frame_generation"),
            RAY_TRACING_PAGE => larp_core::i18n::text("menu.f10.about.ray_tracing"),
            HDR_FX_PAGE => larp_core::i18n::text("menu.f10.about.hdr_fx"),
            CAMERA_WORLD_PAGE => larp_core::i18n::text("menu.f10.about.camera_world"),
            QUALITY_PAGE => larp_core::i18n::text("menu.f10.about.quality"),
            TEXTURES_LOD_PAGE => larp_core::i18n::text("menu.f10.about.textures_lod"),
            AUDIO_PAGE => larp_core::i18n::text("menu.f10.about.audio"),
            INTERFACE_PAGE => larp_core::i18n::text("menu.f10.about.interface"),
            _ => "",
        };
        let count = span(WHEN_AT + 6, format!("{}/{}", (at + 1).min(all), all), Tone::Dim);
        let mut rows = vec![title_bar(self.page), limiter_row(), row(Band::Plain, vec![span(1, about, Tone::Dim), count]), rule()];
        for slot in 0..VISIBLE {
            let selected = top + slot == at;
            if let Some(button) = list.button(top + slot) {
                let name = |text| span(LABEL_AT, text, if selected { Tone::Heading } else { Tone::Text });
                let spans = match button {
                    Button::ResetReno4 => vec![name("Reset RenoDX Settings"), span(VALUE_AT, "Restore defaults", Tone::Later)],
                    Button::Streamline(again) => {
                        vec![name("NVIDIA Streamline"), span(VALUE_AT, if again { "on" } else { "off" }, Tone::Value), span(WHEN_AT, "next start", Tone::Later)]
                    }
                };
                rows.push(row(if selected { Band::Selected } else { Band::Plain }, spans));
                continue;
            }
            if self.page == INTERFACE_PAGE && top + slot == list.len() {
                let value = larp_core::i18n::text(if self.exit_pending { "menu.f10.exit.confirm" } else { "menu.f10.exit.value" });
                let spans = vec![span(LABEL_AT, larp_core::i18n::text("menu.f10.exit.label"), if selected { Tone::Heading } else { Tone::Text }), span(VALUE_AT, value, Tone::Later)];
                rows.push(row(if selected { Band::Selected } else { Band::Plain }, spans));
                continue;
            }
            if flush_row(self.page, list.len()) == Some(top + slot) {
                let spans = vec![span(LABEL_AT, "Free VRAM now", if selected { Tone::Heading } else { Tone::Text }), span(VALUE_AT, "Press A or Enter", Tone::Later)];
                rows.push(row(if selected { Band::Selected } else { Band::Plain }, spans));
                continue;
            }
            let Some(o) = list.get(top + slot) else {
                rows.push(row(Band::Plain, Vec::new()));
                continue;
            };
            let edit = self.edit.filter(|_| selected);
            if has_track(o.def) && o.fixed.is_none() {
                rows.push(track(o, selected, edit));
                continue;
            }
            let mut spans = vec![span(LABEL_AT, label(o.def), if selected { Tone::Heading } else { Tone::Text })];
            if o.def.target == Target::RayReconstruction && paused && edit.is_none() {
                spans.push(span(VALUE_AT, "Paused", Tone::Later));
                spans.push(span(WHEN_AT, "low VRAM", Tone::Later));
            } else if let Some((value, _)) = &o.fixed {
                spans.push(span(VALUE_AT, value.clone(), Tone::Fixed));
                spans.push(span(WHEN_AT, "environment", Tone::Fixed));
            } else if not_with_anr(o, anr).is_some() {
                spans = vec![span(LABEL_AT, label(o.def), if selected { Tone::Heading } else { Tone::Dim }), span(VALUE_AT, text(o, o.pick), Tone::Dim), span(WHEN_AT, "not with ANR", Tone::Dim)];
            } else {
                let rt = (o.def.target == Target::BeerRr).then(|| MaxRt::of(o, raw_status));
                let (when, tone) = rt.map_or_else(|| when_text(when_of(o.def)), MaxRt::badge);
                let value = match edit {
                    Some(e) => format!("< {} >", text(o, pick(e))),
                    // A plain "on" is rendered as "Enabled" in the detail card.
                    None if matches!(rt, Some(MaxRt::Inactive | MaxRt::Paused)) => "Saved on".into(),
                    None => text(o, o.pick),
                };
                spans.push(span(VALUE_AT, value, Tone::Value));
                spans.push(span(WHEN_AT, when, tone));
            }
            rows.push(row(if selected { Band::Selected } else { Band::Plain }, spans));
        }
        rows.push(rule());
        let selected = list.get(at);
        let button = list.button(at);
        let flush = flush_row(self.page, list.len()) == Some(at);
        let about = match button {
            Some(Button::ResetReno4) => "Restore RenoDX defaults and automatic peak brightness. HDR mode and locked settings stay unchanged.",
            Some(Button::Streamline(_)) => larp_core::i18n::text("menu.f10.sl.about"),
            None if flush => "Gives back memory of the graphics card that builds up while playing. You stay where you are, with your car and weapons.",
            None if exit => larp_core::i18n::text("menu.f10.exit.about"),
            None => selected.map_or("", |o| about_text(o.def)),
        };
        rows.extend(wrapped(about, ABOUT_ROWS, Tone::Text));
        let (effect, tone, state) = match selected {
            Some(o) if o.fixed.is_none() && not_with_anr(o, anr).is_some() => (not_with_anr(o, anr).unwrap_or_default().to_owned(), Tone::Dim, String::new()),
            Some(o) if matches!(o.def.target, Target::PathTracing | Target::StandaloneRtao) => {
                let reason = if o.def.target == Target::PathTracing {
                    render::pt::suspended().map(|(_, why)| why)
                } else {
                    render::pt::rtao_held()
                };
                let detail = if render::pt::switch_pending() {
                    larp_core::i18n::text("menu.f10.pt_waiting")
                } else {
                    reason.unwrap_or_else(|| larp_core::i18n::text("menu.f10.pt_next_reset"))
                };
                (detail.to_owned(), if reason.is_some() { Tone::Later } else { Tone::Now }, status(o))
            }
            Some(o) if o.fixed.is_none() && (o.def.key == "vipt" || o.def.key.starts_with("vipt_")) => {
                // (What it still needs is said and never turned on here: those options are the player's.)
                let tone = match (render::vipt::on(), render::vipt::runs()) {
                    (false, _) => Tone::Dim,
                    (true, true) => Tone::Now,
                    (true, false) => Tone::Later,
                };
                (render::vipt::status(), tone, status(o))
            }
            Some(o) if o.def.target == Target::RayReconstruction && paused => (
                larp_core::i18n::text("menu.f10.rr_paused").to_owned(), Tone::Later, render::raw::LOW_VRAM.into()
            ),
            Some(o) => match (&o.fixed, when_of(o.def)) {
                (Some((value, by)), _) => {
                    let state = if o.def.target == Target::BeerRr { raw_status } else { "" };
                    (larp_core::i18n::format("menu.effect.env", &[by, value]), Tone::Fixed, state.into())
                }
                (None, _) if o.def.target == Target::BeerRr => {
                    let rt = MaxRt::of(o, raw_status);
                    (rt.effect().into(), rt.badge().1, raw_status.into())
                }
                (None, _) if previews(o.def) => (larp_core::i18n::text("menu.f10.preview_live").to_owned(), Tone::Now, status(o)),
                (None, when @ When::Start(_)) if o.running != o.pick => {
                    (when_said(when), Tone::Later, larp_core::i18n::format("menu.f10.this_run", &[&text(o, o.running)]))
                }
                (None, when) => (when_said(when), when_text(when).1, status(o)),
            },
            None if flush => ("Press A or Enter. The picture is coarser for some seconds.".into(), Tone::Later, String::new()),
            None if button == Some(Button::ResetReno4) => ("Press A or Enter to reset immediately.".into(), Tone::Later, String::new()),
            None if button == Some(Button::Streamline(false)) => (larp_core::i18n::text("menu.f10.sl.off").to_owned(), Tone::Later, String::new()),
            None if button.is_some() => {
                (larp_core::i18n::text("menu.f10.sl.on").to_owned(), Tone::Later, larp_core::i18n::format("menu.f10.this_run", &[&"off"]))
            }
            None if exit => {
                let effect = larp_core::i18n::text(if self.exit_pending { "menu.f10.exit.effect_confirm" } else { "menu.f10.exit.effect_prompt" });
                (effect.to_owned(), Tone::Later, String::new())
            }
            None => (String::new(), Tone::Dim, String::new()),
        };
        rows.extend(wrapped(&effect, EFFECT_ROWS, tone));
        let status_tone = if self.note.is_none() && selected.is_some_and(|o| o.def.target == Target::BeerRr) { tone } else { Tone::Later };
        rows.push(row(Band::Plain, vec![span(1, self.note.clone().unwrap_or(state), status_tone)]));
        rows.push(rule());
        let key = menu_key_name();
        let set_and_hide = format!("Left/Right choose   A/Enter set   {key} set and hide   B/Esc cancel");
        let browse = format!("Up/Down move   Left/Right page   A/Enter change   B/Esc close   {key} hide");
        let hints = match selected {
            _ if self.exit_pending => "A/Enter choose Exit Game   B/Esc cancel",
            Some(o) if self.edit.is_some() && has_track(o.def) => "Left/Right adjust   Down reset   A/Enter save   B/Esc cancel",
            Some(o) if self.edit.is_some() && previews(o.def) => "Left/Right preview   A/Enter keep   B/Esc cancel",
            _ if self.edit.is_some() => &*set_and_hide,
            _ => &*browse,
        };
        rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
        Panel { columns: COLUMNS, rows, tabs: panel_tabs(), active_tab: self.page }
    }
}

/// Draw the mark at the effective value even when the file says default.
fn track(o: &Shown, selected: bool, edit: Option<usize>) -> Row {
    let value = edit.map_or(o.pick, pick);
    let (first, last) = track_range(o.def);
    let at = track_index(o, index(value)).saturating_sub(first);
    let mark = (at * usize::from(u16::MAX) / (last - first)) as u16;
    let value_at = match o.def.target {
        Target::FirstPersonFov | Target::ThirdPersonFov => 21,
        Target::NeuralRenderingScale => SCALE_AT,
        _ => 28,
    };
    let spans = vec![
        span(LABEL_AT, label(o.def), if selected { Tone::Heading } else { Tone::Text }),
        span(value_at, text(o, value), Tone::Value),
        span(WHEN_AT, RESET, if value.is_some() { Tone::Text } else { Tone::Dim }),
        span(WHEN_AT + 10, "now", Tone::Now),
    ];
    row(Band::Slider { selected, start: START, end: END, mark }, spans)
}

#[cfg(test)]
mod anr_tests {
    use super::*;

    fn shown(key: &str, word: Option<&str>) -> Shown {
        let def = larp_game::settings::SETTINGS.iter().find(|s| s.key == key).unwrap();
        let pick = word.map(|w| def.choices.iter().position(|c| c.text == w).unwrap());
        Shown { def, pick, running: pick, usual: String::new(), fixed: None }
    }

    #[test]
    fn what_does_nothing_beside_anr_is_dimmed_with_a_reason() {
        for (key, word) in [("dlss_preset", None), ("rr_preset", None), ("path_tracing", None), ("path_tracing", Some("off"))] {
            assert!(not_with_anr(&shown(key, word), true).is_some(), "{key}");
            assert!(not_with_anr(&shown(key, word), false).is_none(), "{key}: nothing changes for the others");
        }
        // (One that is on can be switched off.)
        assert!(not_with_anr(&shown("path_tracing", Some("full")), true).is_none());
        for key in ["upscaler", "upscaler_mode", "upscaler_sharpening", "upscaler_sharpener", "ray_reconstruction", "beer_rr", "frame_generation", "frame_generator"] {
            assert!(not_with_anr(&shown(key, None), true).is_none(), "{key}");
        }
    }

    #[test]
    fn five_and_six_times_are_not_for_everybody_and_anr_is_marked_as_experimental() {
        let frames = shown("frame_generation", None);
        let words: Vec<_> = (0..frames.def.choices.len()).filter(|&i| past_4x(frames.def, Some(i))).map(|i| frames.def.choices[i].text).collect();
        assert_eq!(words, ["5x", "6x"]);
        assert!(!past_4x(frames.def, None));
        // (No card has said anything in a test.)
        assert!((0..frames.def.choices.len()).all(|i| taken(frames.def, Some(i)) == past_4x(frames.def, Some(i))));
        for key in ["upscaler", "frame_generator"] {
            let row = shown(key, Some("anr"));
            assert!(["ANR (Experimental)", "ANR (not installed)"].contains(&text(&row, row.pick).as_str()), "{key}");
        }
    }
}
