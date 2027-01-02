use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::Path,
};

use anyhow::{Context, Result, ensure};
use serde::Serialize;

#[allow(dead_code)]
#[path = "../../../crates/larp-game/src/settings.rs"]
mod title;
pub use title::{NR_FORCE, Page, RR_FORCE, SETTINGS, TITLE_SIZES};

// Adapted from larp-more-better v0.9.0, GPL-3.0-or-later
// Native-only INI choices share the parser, writer, presets and import validation.
// Only the original registry supplies Classic launch variables.
struct FileSetting {
    key: &'static str,
    page: Page,
    label: &'static str,
    about: &'static str,
    choices: title::TitleChoices,
    default_detail: Option<&'static str>,
    at_launch: bool,
    /// Any text for which this is true is a value, in the place of `choices`: something of this PC, which goes to no other.
    free: Option<fn(&str) -> bool>,
}

/// A choice of the native version alone, by its texts, the default's first.
fn native(key: &'static str, label: &'static str, about: &'static str, texts: &'static [title::Choice], usual: &'static str) -> FileSetting {
    let choices = title::TitleChoices::Fixed(texts);
    FileSetting { key, page: Page::Picture, label, about, choices, default_detail: Some(usual), at_launch: false, free: None }
}

const NO_CHOICES: &[title::Choice] = &[];

/// Windows' name for an output, as the native version takes it (`settings/sound.rs` there).
fn is_output(id: &str) -> bool {
    id.starts_with('{') && id.len() < 200 && id.chars().all(|c| c.is_ascii_graphic() && !matches!(c, ';' | '#' | '='))
}

/// The name of an output as a line of the file can hold it.
pub fn output_name(name: &str) -> String {
    let text: String = name.chars().map(|c| if c.is_control() || matches!(c, ';' | '#') { ' ' } else { c }).collect();
    text.trim().chars().take(80).collect()
}

fn is_output_name(name: &str) -> bool {
    !name.is_empty() && output_name(name) == name
}

/// `depth_of_field` as the native version has it: the classic one takes `cutscenes` for no word of its own and stays on.
const DEPTH_OF_FIELD: &[title::Choice] = &[
    title::Choice { text: "off", value: 0.0 },
    title::Choice { text: "cutscenes", value: 2.0 },
    title::Choice { text: "on", value: 1.0 },
];

/// The words ANR adds to the title's choices. Only the native version knows them; the classic registry stays as it is.
const UPSCALERS: &[title::Choice] = &[
    title::Choice { text: "off", value: 0.0 },
    title::Choice { text: "dlss", value: 1.0 },
    title::Choice { text: "fsr", value: 2.0 },
    title::Choice { text: "xess", value: 3.0 },
    title::Choice { text: "anr", value: 4.0 },
];
const FRAME_GENERATORS: &[title::Choice] = &[
    title::Choice { text: "dlss", value: 1.0 },
    title::Choice { text: "fsr", value: 2.0 },
    title::Choice { text: "xess", value: 3.0 },
    title::Choice { text: "anr", value: 4.0 },
];
/// `5x` and `6x`: the native version alone, by ANR, and by DLSS on an RTX 50.
const FRAME_GENERATION: &[title::Choice] = &[
    title::Choice { text: "off", value: 0.0 },
    title::Choice { text: "2x", value: 1.0 },
    title::Choice { text: "3x", value: 2.0 },
    title::Choice { text: "4x", value: 3.0 },
    title::Choice { text: "5x", value: 4.0 },
    title::Choice { text: "6x", value: 5.0 },
];

fn file_settings() -> impl Iterator<Item = FileSetting> {
    use title::{Choice, TitleChoices};
    let core = [
        // The native version's own row, by its key and choices (`ray_tracing` in its F10 menu).
        FileSetting {
            key: "ray_tracing", page: Page::Picture, label: "Ray Tracing",
            about: "Off: faster and lighter on video memory, with darker rooms and simpler reflections. Applies at the next launch.",
            choices: TitleChoices::Fixed(&[Choice { text: "hardware", value: 1.0 }, Choice { text: "software", value: 2.0 }, Choice { text: "off", value: 0.0 }]),
            default_detail: Some("hardware"), at_launch: false, free: None,
        },
        FileSetting {
            key: "path_tracing", page: Page::Picture, label: "Path Tracing",
            about: "Lite traces contact shadows and fills reflection guides. Full adds sun shadows and diffuse bounce. Requires DLSS Ray Reconstruction and DXR 1.1.",
            choices: TitleChoices::Fixed(&[Choice { text: "off", value: 0.0 }, Choice { text: "lite", value: 1.0 }, Choice { text: "full", value: 2.0 }]),
            default_detail: Some("off"), at_launch: false, free: None,
        },
        FileSetting {
            key: "standalone_rtao", page: Page::Picture, label: "Standalone RTAO",
            about: "Trace ambient occlusion while Path Tracing is off. Requires DXR 1.1 and DLSS, FSR or XeSS.",
            choices: TitleChoices::Fixed(&[Choice { text: "off", value: 0.0 }, Choice { text: "on", value: 1.0 }]),
            default_detail: Some("off"), at_launch: false, free: None,
        },
        // VIPT by noasden, GPL-3.0-or-later. It never changes another option, and no other option changes it: only presets put it off.
        FileSetting {
            key: "vipt", page: Page::Picture, label: "VIPT Path Tracing",
            about: "Experimental. Path traced sun, lamps, bounced light and reflections by VIPT. Requires Ray Tracing, DLSS and Ray Reconstruction, and turns none of them on by itself. The first start takes a minute or more.",
            choices: TitleChoices::Fixed(&[Choice { text: "off", value: 0.0 }, Choice { text: "on", value: 1.0 }]),
            default_detail: Some("off"), at_launch: false, free: None,
        },
        FileSetting {
            key: "vipt_profile", page: Page::Picture, label: "VIPT profile",
            about: "How many rays VIPT may use. Normal is meant for most cards, Light is the fastest, High and Max cost much more.",
            choices: TitleChoices::Fixed(&[
                Choice { text: "normal", value: 0.0 },
                Choice { text: "light", value: 1.0 },
                Choice { text: "high", value: 2.0 },
                Choice { text: "max", value: 3.0 },
            ]),
            default_detail: Some("normal"), at_launch: false, free: None,
        },
        FileSetting {
            key: "vipt_split", page: Page::Picture, label: "VIPT comparison",
            about: "The left half of the picture keeps the game's own light, the right half has VIPT's. Costs more than VIPT alone.",
            choices: TitleChoices::Fixed(&[Choice { text: "off", value: 0.0 }, Choice { text: "on", value: 1.0 }]),
            default_detail: Some("off"), at_launch: false, free: None,
        },
        FileSetting {
            key: "sharper_textures", page: Page::Picture, label: "Sharper Textures",
            about: "Loads textures based on screen resolution rather than the smaller upscaler render resolution, and keeps loading detail above ~100 km/h. Uses more VRAM; keep off when video memory is almost full.",
            choices: TitleChoices::Fixed(&[Choice { text: "off", value: 0.0 }, Choice { text: "on", value: 1.0 }]),
            default_detail: Some("off"), at_launch: false, free: None,
        },
        FileSetting {
            key: "f10_style", page: Page::Picture, label: "F10 menu style",
            about: "Tequila: translucent Liquid Glass menu (default). Game: dark monochrome style matching the game's own pause and settings menu. Applies immediately.",
            choices: TitleChoices::Fixed(&[Choice { text: "tequila", value: 0.0 }, Choice { text: "game", value: 1.0 }]),
            default_detail: Some("tequila"), at_launch: false, free: None,
        },
        // Presentation settings (`crates/larp-game/src/settings.rs::PRESENTATION_SETTINGS`)
        // that are active in Native F10 (`rr_mode` is retired and listed in `LEGACY_DEAD`).
        FileSetting {
            key: "rr_preset", page: Page::Picture, label: "Ray Reconstruction preset",
            about: "The model Ray Reconstruction works with. Auto: D. E leaves a ghost behind fast vehicles and spots of light in their shadows.",
            choices: TitleChoices::Fixed(&[
                Choice { text: "auto", value: 0.0 },
                Choice { text: "d", value: 4.0 },
                Choice { text: "e", value: 5.0 },
                Choice { text: "f", value: 6.0 },
            ]),
            default_detail: Some("auto"), at_launch: false, free: None,
        },
        FileSetting {
            key: "exposure", page: Page::Picture, label: "Exposure (EV)",
            about: "Makes the finished picture brighter or darker, not the interface over it (-2.0 to +2.0 EV).",
            choices: TitleChoices::Fixed(&[
                Choice { text: "-2.0", value: -2.0 },
                Choice { text: "-1.5", value: -1.5 },
                Choice { text: "-1.0", value: -1.0 },
                Choice { text: "-0.75", value: -0.75 },
                Choice { text: "-0.5", value: -0.5 },
                Choice { text: "-0.25", value: -0.25 },
                Choice { text: "0.0", value: 0.0 },
                Choice { text: "+0.25", value: 0.25 },
                Choice { text: "+0.5", value: 0.5 },
                Choice { text: "+0.75", value: 0.75 },
                Choice { text: "+1.0", value: 1.0 },
                Choice { text: "+1.5", value: 1.5 },
                Choice { text: "+2.0", value: 2.0 },
            ]),
            default_detail: Some("0.0 EV"), at_launch: false, free: None,
        },
    ];
    // Guard against duplicates when another branch adds the same key (e.g. `f10_style`) to `SETTINGS`.
    let extras = core
        .into_iter()
        .chain(native_upscaling())
        .chain(native_ray_tracing())
        .chain(native_picture_and_effects())
        .chain(native_display_and_system())
        .chain([menu_key()])
        .chain(overlay())
        .chain(sound())
        .filter(|def| !SETTINGS.iter().any(|s| s.key == def.key));
    SETTINGS.iter().filter(|s| !s.ini_only() && s.key != "rr_mode").map(|s| FileSetting {
        key: s.key, page: s.page, label: s.label, about: s.about,
        choices: match s.key {
            "depth_of_field" => TitleChoices::Fixed(DEPTH_OF_FIELD),
            "upscaler" => TitleChoices::Fixed(UPSCALERS),
            "frame_generator" => TitleChoices::Fixed(FRAME_GENERATORS),
            "frame_generation" => TitleChoices::Fixed(FRAME_GENERATION),
            _ => s.choices,
        },
        default_detail: s.target.layer_default(), at_launch: s.at_launch(), free: None,
    }).chain(extras)
}

macro_rules! scene_levels {
    ($($n:literal),+) => {
        const DARKENING_CHOICES: &[title::Choice] = &[
            title::Choice { text: "custom", value: -1.0 },
            title::Choice { text: "0%", value: 0.0 },
            $(title::Choice { text: concat!($n, "%"), value: $n as f64 / 100.0 }),+
        ];
        const TEMPERATURE_CHOICES: [title::Choice; 201] = {
            let mut choices = [title::Choice { text: "0%", value: 0.0 }; 201];
            $(
                choices[100 - $n] = title::Choice { text: concat!("-", $n, "%"), value: -($n as f64) / 100.0 };
                choices[100 + $n] = title::Choice { text: concat!("+", $n, "%"), value: $n as f64 / 100.0 };
            )+
            choices
        };
    };
}
scene_levels!(
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50,
    51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75,
    76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100
);

/// Upscaling, FSR 4 and DLSS 5 neural rendering rows that only the native version keeps.
fn native_upscaling() -> [FileSetting; 5] {
    use title::Choice;
    const fn c(text: &'static str, value: f64) -> Choice {
        Choice { text, value }
    }
    const SWITCH: &[Choice] = &[c("off", 0.0), c("on", 1.0)];
    const DLSS_PRESETS: &[Choice] = &[c("k", 11.0), c("j", 10.0), c("m", 13.0), c("l", 12.0)];
    const NR_PASSES: &[Choice] = &[
        c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("5", 5.0),
        c("6", 6.0), c("7", 7.0), c("8", 8.0), c("9", 9.0), c("10", 10.0),
    ];
    const NR_COLOR_TONE: &[Choice] = &[
        c("0%", 0.0), c("5%", 0.05), c("10%", 0.1), c("15%", 0.15), c("20%", 0.2), c("25%", 0.25), c("30%", 0.3),
        c("35%", 0.35), c("40%", 0.4), c("45%", 0.45), c("50%", 0.5), c("55%", 0.55), c("60%", 0.6), c("65%", 0.65),
        c("70%", 0.7), c("75%", 0.75), c("80%", 0.8), c("85%", 0.85), c("90%", 0.9), c("95%", 0.95), c("100%", 1.0),
    ];
    [
        native(
            "dlss_preset",
            "DLSS model",
            "The model DLSS works with. Default: M, and K at native size, where M costs more of the card's time.",
            DLSS_PRESETS,
            "m, k on RTX 20 and 30",
        ),
        native(
            "fsr4_int8",
            "FSR 4 INT8 model",
            "FSR with your own amd_fidelityfx_upscaler_dx12.dll from the folder fsr4-int8 beside settings.ini in the place of AMD's. Applies at the next launch.",
            SWITCH,
            "off",
        ),
        native(
            "cutscene_gate",
            "Frame gen paused in cutscenes",
            "Frame generation pauses while a cutscene plays and comes back when it ends, so its sound and timing stay right. Game build 1.0.2.1 only.",
            SWITCH,
            "off",
        ),
        native(
            "nr_passes",
            "NR Passes",
            "Run DLSS 5 on its own result up to ten times. Each pass costs GPU time and memory. Changing the count reloads the model.",
            NR_PASSES,
            "1",
        ),
        native(
            "nr_color_tone",
            "NR Color Tone",
            "Blend in DLSS 5 colors. At 0% only light and detail change. Below 100% this adds a color pass and may reload the model.",
            NR_COLOR_TONE,
            "100%",
        ),
    ]
}

/// Ray tracing & fallback lighting rows that only the native version keeps.
fn native_ray_tracing() -> [FileSetting; 15] {
    use title::Choice;
    const fn c(text: &'static str, value: f64) -> Choice {
        Choice { text, value }
    }
    const SWITCH: &[Choice] = &[c("off", 0.0), c("on", 1.0)];
    const HW_BUILD: &[Choice] = &[c("card", 1.0)];
    const HW_TRIANGLES: &[Choice] = &[c("on", 1.0)];
    const HW_COMPACT: &[Choice] = &[c("title", 1.0)];
    const SHADOW_LIFT: &[Choice] = &[
        c("off", 0.0), c("10%", 0.03), c("20%", 0.06), c("30%", 0.09), c("40%", 0.12), c("50%", 0.15),
        c("60%", 0.18), c("70%", 0.21), c("80%", 0.24), c("90%", 0.27), c("100%", 0.3),
    ];
    const WATER_STEADY: &[Choice] = &[c("off", 0.0), c("low", 1.0), c("medium", 2.0), c("high", 3.0)];
    const WATER_BRIGHTNESS: &[Choice] = &[
        c("100%", 1.0), c("125%", 1.25), c("150%", 1.5), c("175%", 1.75), c("200%", 2.0),
        c("225%", 2.25), c("250%", 2.5), c("275%", 2.75), c("300%", 3.0), c("325%", 3.25), c("350%", 3.5), c("375%", 3.75), c("400%", 4.0),
    ];
    const WATER_SHARPNESS: &[Choice] = &[c("softest", 0.0), c("soft", 1.0), c("normal", 2.0), c("sharp", 3.0), c("sharpest", 4.0)];
    const LIGHT_ESTIMATE: &[Choice] = &[c("0.8", 0.8), c("1", 1.0), c("0.5", 0.5), c("off", 0.0)];
    const NEUTRAL_PROBE: &[Choice] = &[c("off", 0.0), c("on", 0.3)];
    const FOG_CAP: &[Choice] = &[c("1", 1.0), c("0.5", 0.5), c("0.6", 0.6), c("0.75", 0.75), c("1.5", 1.5), c("2", 2.0), c("no cap", 0.0)];
    const MIRROR_LIGHT: &[Choice] = &[c("1", 1.0), c("off", 0.0), c("2", 2.0), c("4", 4.0)];
    [
        native(
            "hw_rt_host",
            "RT build (hardware)",
            "The card's own builder, in memory of its own. There is no other way in this program.",
            HW_BUILD,
            "card",
        ),
        native(
            "hw_rt_positions",
            "RT hit triangles (HW)",
            "Programs always find the triangles that rays hit. There is no other way in this program.",
            HW_TRIANGLES,
            "on",
        ),
        native(
            "hw_rt_compact",
            "RT compaction (HW)",
            "Structures are made smaller when the title asks for it. There is no other way in this program.",
            HW_COMPACT,
            "title",
        ),
        native(
            "distant_rt_shadows",
            "Distant RT shadows",
            "Off: far lights throw no shadows by rays, which is a little faster.",
            SWITCH,
            "on",
        ),
        native(
            "shadow_lift",
            "Gray shadow lift",
            "Makes the dark parts of the finished picture lighter; bright ones and the interface stay. In HDR black stays black as well.",
            SHADOW_LIFT,
            "off",
        ),
        native(
            "water_light",
            "Water light",
            "Off: no light in the depth of water, which is darker and bluer then, and a little faster.",
            SWITCH,
            "on",
        ),
        native(
            "light_estimate",
            "Light estimate",
            "Puts an estimate where rays would find the light of walls and floors. More is brighter in the shade; off, rooms are dark. Only with ray tracing off.",
            LIGHT_ESTIMATE,
            "0.8",
        ),
        native(
            "neutral_probe",
            "Neutral probe light",
            "The same faint grey light everywhere in place of the light estimate. Only with ray tracing off.",
            NEUTRAL_PROBE,
            "off",
        ),
        native(
            "reflection_estimate",
            "Reflection estimate",
            "Reflections show an estimate of what is around. Its colours are rough. Only with ray tracing off.",
            SWITCH,
            "off",
        ),
        native(
            "fog_cap",
            "Fog brightness cap",
            "The most fog and haze are lit, as a multiple of the light around. Less is less glow. Needs the light estimate. Only with ray tracing off.",
            FOG_CAP,
            "1",
        ),
        native(
            "mirror_light",
            "Mirror light",
            "Lights the room in mirrors, which is black otherwise. More is brighter. Needs the light estimate. Only with ray tracing off.",
            MIRROR_LIGHT,
            "1",
        ),
        native(
            "water_steady",
            "Steady water lights",
            "Lamps and signs mirrored in water do not flicker. Higher is calmer. Needs Max Ray Tracing and Water in Ray Reconstruction.",
            WATER_STEADY,
            "off",
        ),
        native(
            "water_brightness",
            "Water light brightness",
            "How bright lamps and signs are in water. 100% is as the rays found them. Needs Steady water lights.",
            WATER_BRIGHTNESS,
            "100%",
        ),
        native(
            "water_sharpness",
            "Water sharpness",
            "Sharper keeps lamps in water small and shaped by the waves, but can show spots. Softer hides spots. Needs Steady water lights.",
            WATER_SHARPNESS,
            "normal",
        ),
        // (Not shown: the launcher's own switch stands for it, `Config::follow_steady_light`.)
        native("steady_indirect_light", "", "", SWITCH, "off"),
    ]
}

/// HDR, color, effects & weather rows that only the native version keeps.
fn native_picture_and_effects() -> [FileSetting; 8] {
    use title::Choice;
    const fn c(text: &'static str, value: f64) -> Choice {
        Choice { text, value }
    }
    const SWITCH: &[Choice] = &[c("off", 0.0), c("on", 1.0)];
    const DOLBY_VISION: &[Choice] = &[c("off", 0.0), c("auto", 1.0), c("on", 2.0)];
    const WEATHER: &[Choice] = &[c("game", 0.0), c("rain", 1.0), c("varied", 2.0)];
    const HDR_BRIGHTNESS_MULT: &[Choice] = &[
        c("0.25x", 0.25), c("0.50x", 0.5), c("0.75x", 0.75), c("0.875x", 0.875),
        c("1.00x", 1.0), c("1.125x", 1.125), c("1.25x", 1.25), c("1.50x", 1.5),
        c("1.75x", 1.75), c("2.00x", 2.0), c("2.50x", 2.5), c("3.00x", 3.0),
        c("3.50x", 3.5), c("4.00x", 4.0),
    ];
    const HDR_PEAK_NITS: &[Choice] = &[
        c("Display", 0.0), c("400", 400.0), c("500", 500.0), c("600", 600.0),
        c("700", 700.0), c("800", 800.0), c("900", 900.0), c("1000", 1000.0),
        c("1200", 1200.0), c("1400", 1400.0), c("1500", 1500.0), c("1600", 1600.0),
        c("2000", 2000.0), c("3000", 3000.0), c("4000", 4000.0), c("10000", 10000.0),
    ];
    [
        native(
            "hdr_brightness_multiplier",
            "HDR Brightness Multiplier",
            "Scale HDR scene exposure from 0.25x to 4x. HUD brightness stays the same.",
            HDR_BRIGHTNESS_MULT,
            "1.00x",
        ),
        native(
            "hdr_peak_nits",
            "HDR Peak Nits",
            "The brightest the game makes its HDR picture for. Display follows the peak the screen reports. Applies at the next launch.",
            HDR_PEAK_NITS,
            "Display",
        ),
        native(
            "dolby_vision",
            "Windows Dolby Vision compatibility",
            "Leaves out HDR10 metadata on the swap chain so Windows handles Dolby Vision processing (output stays PQ/BT.2020). Auto engages only when Windows reports Dolby Vision output. Applies at the next launch.",
            DOLBY_VISION,
            "off",
        ),
        native(
            "color_temperature",
            "Color temperature",
            "Cool the scene toward blue or warm it toward yellow. At 0% the colors are unchanged. The separate interface keeps its own colors.",
            &TEMPERATURE_CHOICES,
            "0%",
        ),
        native(
            "darkening_strength",
            "Screen darkening strength",
            "Scale dark edges and the screen overlay together. Reset to custom to follow their individual switches.",
            DARKENING_CHOICES,
            "custom",
        ),
        native(
            "screen_overlay",
            "Screen overlay",
            "Off: no texture is laid over the whole picture.",
            SWITCH,
            "on",
        ),
        native(
            "lens_flare",
            "Lens flare",
            "Off: the sun and lamps make no flares in the lens.",
            SWITCH,
            "on",
        ),
        native(
            "weather",
            "Weather",
            "Rain: wet weathers bring rain that falls. Varied: every weather in turn too, seasons and story not followed. Applies at the next launch.",
            WEATHER,
            "game",
        ),
    ]
}

/// Display, camera, overlay, world & system rows that only the native version keeps.
fn native_display_and_system() -> [FileSetting; 25] {
    use title::Choice;
    const fn c(text: &'static str, value: f64) -> Choice {
        Choice { text, value }
    }
    const SWITCH: &[Choice] = &[c("off", 0.0), c("on", 1.0)];
    const MIP_BIASES: &[Choice] = &[
        c("off", 0.0), c("stable", 102.0), c("auto", 100.0), c("auto-soft", 101.0),
        c("-3", -3.0), c("-2.75", -2.75), c("-2.5", -2.5), c("-2.25", -2.25),
        c("-2", -2.0), c("-1.75", -1.75), c("-1.5", -1.5), c("-1.25", -1.25),
        c("-1", -1.0), c("-0.75", -0.75), c("-0.5", -0.5), c("-0.25", -0.25),
        c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0),
    ];
    const LEAVE_OUT: &[Choice] = &[c("run", 1.0), c("left out", 0.0)];
    const HUD_PLACEMENT: &[Choice] = &[c("centered", 0.0), c("screen edges", 1.0)];
    const HUD_SCALE: &[Choice] = &[c("50%", 0.5), c("75%", 0.75), c("100%", 1.0), c("125%", 1.25), c("150%", 1.5)];
    // Numeric values (not `#1`) so `#` is never stripped as an inline INI comment by either parser.
    const ADAPTERS: &[Choice] = &[c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0)];
    const PACE: &[Choice] = &[c("off", 0.0), c("auto", -1.0), c("1", 1.0), c("2", 2.0), c("4", 4.0)];
    const SKIP_INTRO: &[Choice] = &[c("off", 0.0), c("on", 1.0), c("all", 2.0)];
    const DARK_TITLE: &[Choice] = &[c("off", 0.0), c("on", 1.0), c("auto", 2.0)];
    const PAUSE_IDLE: &[Choice] = &[c("off", 0.0), c("1 min", 60.0), c("5 min", 300.0)];
    const SHOT_FOLDER: &[Choice] = &[c("tequila", 0.0), c("pictures", 1.0), c("captures", 2.0)];
    const DSP_GAIN: &[Choice] = &[c("100%", 1.0), c("150%", 1.5), c("200%", 2.0), c("300%", 3.0), c("400%", 4.0)];
    const ASPECTS: &[Choice] = &[c("16:9", 0.0), c("16:10", 1.0), c("21:9", 2.0), c("32:9", 3.0), c("4:3", 4.0)];
    const SUPERSAMPLING: &[Choice] = &[c("off", 0.0), c("1.25", 1.25), c("1.5", 1.5), c("2", 2.0)];
    const PRELOAD_WORKERS: &[Choice] = &[
        c("auto", 0.0), c("1", 1.0), c("2", 2.0), c("4", 4.0), c("6", 6.0),
        c("8", 8.0), c("12", 12.0), c("16", 16.0), c("24", 24.0), c("32", 32.0),
    ];
    const PAD_FP: &[Choice] = &[
        c("off", 0.0),
        c("square_dpad_down", 1.0),
        c("stick_clicks", 2.0),
        c("steam_grip", 3.0),
        c("triangle_dpad_down", 4.0),
    ];
    [
        native(
            "aspect_ratio",
            "Aspect ratio",
            "The shape of the picture at a Resolution of 2560x1440, with as many lines: 21:9 is 3440x1440. Applies at the next launch.",
            ASPECTS,
            "16:9",
        ),
        native(
            "supersampling",
            "Supersampling",
            "Draws a larger picture than the Resolution and brings it down to it. Only up to 3840x2160 (2560x1440 on Series S): 1.5 at 2560x1440, 2 at 1920x1080. Applies at the next launch.",
            SUPERSAMPLING,
            "off",
        ),
        native(
            "stretch",
            "Stretch",
            "Fills a window of another shape with the picture, in place of black beside it.",
            SWITCH,
            "off",
        ),
        native(
            "pause_bars",
            "Black bars beside the pause menu",
            "On a picture wider than 16:9: black beside the pause menu and the map, in place of the world.",
            SWITCH,
            "on",
        ),
        native(
            "cutscene_bars",
            "Black bars in cutscenes",
            "The game's black bars above and below its cutscenes.",
            SWITCH,
            "on",
        ),
        native(
            "adapter",
            "Graphics card",
            "Which card draws the game, by its place in the PC's list of cards; another takes over if it cannot. Applies at the next launch.",
            ADAPTERS,
            "Windows' choice",
        ),
        native(
            "pace",
            "Frame pacing",
            "Each frame stays for the same number of screen refreshes. Auto: for as few as the PC keeps up with.",
            PACE,
            "off",
        ),
        native(
            "dark_title",
            "Dark title bar",
            "The window's title bar; auto is as Windows has its apps.",
            DARK_TITLE,
            "auto",
        ),
        native(
            "skip_intro",
            "Skip intro videos",
            "On leaves out the videos before the menu; all leaves out the menu's moving pictures as well.",
            SKIP_INTRO,
            "off",
        ),
        native(
            "skip_start",
            "Skip start screen",
            "Presses A for you every two seconds until the world is there.",
            SWITCH,
            "off",
        ),
        native(
            "keep_awake",
            "Keep screen on",
            "The screen stays on while the game runs.",
            SWITCH,
            "on",
        ),
        native(
            "pause_idle",
            "Idle power saver",
            "Paused and not touched for this long, the game goes at 5 frames a second until you touch something.",
            PAUSE_IDLE,
            "off",
        ),
        native(
            "record_side",
            "Render thread priority boost",
            "The threads that draw go before the game's other workers. Off: as the game ranks them. Applies at the next launch.",
            SWITCH,
            "on",
        ),
        native(
            "screenshot_folder",
            "Screenshot folder",
            "Where pictures of the screen go: beside your saves, in Pictures, or in Videos/Captures.",
            SHOT_FOLDER,
            "tequila",
        ),
        native(
            "photo_mode",
            "Free-camera photo mode",
            "End stops the world and frees the camera: fly, zoom, change the hour and the weather, and save a clean picture. With OptiScaler the key is Home. Applies at the next launch.",
            SWITCH,
            "off",
        ),
        native(
            "dsp_gain",
            "World speaker volume",
            "How loud the echo of rooms and the world's loudspeakers is.",
            DSP_GAIN,
            "100%",
        ),
        native(
            "preload_workers",
            "Precompile workers",
            "How many threads compile shaders before the game starts. Auto: all of the processor's but two. Applies at the next launch.",
            PRELOAD_WORKERS,
            "auto",
        ),
        native(
            "mip_bias",
            "Texture LOD bias",
            "Below 0 surfaces are sharper and may flicker. Stable follows the upscaler's render size where the title has not asked for sharper ones itself; auto goes one level further than the render size, auto-soft does not. Applies at the next launch.",
            MIP_BIASES,
            "stable",
        ),
        native(
            "leave_out",
            "Heap defrag and heat haze",
            "Left out: neither the heap's defragmentation nor the shimmering air run. For tests.",
            LEAVE_OUT,
            "run",
        ),
        native(
            "nvapi_cvv",
            "NVAPI CPU-Visible VRAM (CVV)",
            "For an NVIDIA card with Resizable BAR where Windows has no memory of the card the processor writes (RTX 20, or Windows before 11 24H2): NVIDIA's driver gives it. Changes nothing where Windows has it. Applies at the next launch.",
            SWITCH,
            "off",
        ),
        native(
            "hud_placement",
            "HUD placement",
            "Experimental: where the radar is on a picture wider than 16:9, beside the rest of the interface or at the screen's edge.",
            HUD_PLACEMENT,
            "centered",
        ),
        native(
            "hud_scale",
            "HUD scale",
            "Experimental: the size of the radar, which stays in the lower left corner. Not at 3840x2160 with LARP_UI_PLANE_4K=0, where the engine draws the interface into the picture itself.",
            HUD_SCALE,
            "100%",
        ),
        native(
            "pad_first_person",
            "First-person shortcut",
            "Switch camera for this session. A full trigger keeps both chords free for aiming. Steam Grip uses the upper right paddle.",
            PAD_FP,
            "off",
        ),
        native(
            "camera_notice",
            "Camera switch notice",
            "Show First person or Third person when switching views with F7 or the controller shortcut.",
            SWITCH,
            "on",
        ),
        native(
            "first_person_prompt",
            "In-game 1P/3P prompt",
            "Adds the game's own button prompt to switch between first and third person and suppresses redundant first-person blinks. Applies at the next launch.",
            SWITCH,
            "off",
        ),
    ]
}

/// The performance overlay's mode and key and the camera's key, which only the native version keeps. (After VK v0.9.1's `perf_overlay`, `panel_key`
/// and `first_person_key`, GPL-3.0-or-later. The choices are those of `native/crates/larp-game/src/settings.rs`.)
fn overlay() -> [FileSetting; 3] {
    use title::Choice;
    const fn c(text: &'static str, value: f64) -> Choice {
        Choice { text, value }
    }
    const MODES: &[Choice] = &[c("off", 0.0), c("mini", 1.0), c("simple", 2.0), c("full", 3.0)];
    const F7: &[Choice] = &[c("f7", 118.0), c("off", 0.0)];
    const KEYS: &[Choice] = &[
        c("f1", 112.0), c("f2", 113.0), c("f3", 114.0), c("f4", 115.0), c("f5", 116.0), c("f6", 117.0), c("f7", 118.0), c("f8", 119.0), c("f9", 120.0),
        c("insert", 45.0), c("home", 36.0), c("end", 35.0), c("pageup", 33.0), c("pagedown", 34.0), c("pause", 19.0), c("scrolllock", 145.0), c("off", 0.0),
    ];
    [
        native(
            "overlay_mode",
            "Performance overlay mode",
            "Size of the performance overlay. Its key changes this too, and the next start remembers it. Auto follows the Performance Overlay switch.",
            MODES,
            "launcher",
        ),
        native(
            "overlay_key",
            "Performance overlay key",
            "Goes through Off, Mini, Simple and Full. The key does nothing else in the game then. Off: no key.",
            KEYS,
            "f9",
        ),
        native("first_person_key", "First-person key", "Choose Off to free F7 for another action.", F7, "f7"),
    ]
}

/// The key of the native version's menu. There is no "off": nobody would find the way back.
fn menu_key() -> FileSetting {
    use title::Choice;
    const fn c(text: &'static str, value: f64) -> Choice {
        Choice { text, value }
    }
    const KEYS: &[Choice] = &[
        c("f1", 112.0), c("f2", 113.0), c("f3", 114.0), c("f4", 115.0), c("f5", 116.0), c("f6", 117.0), c("f7", 118.0), c("f8", 119.0), c("f9", 120.0),
        c("f10", 121.0), c("insert", 45.0), c("home", 36.0), c("end", 35.0), c("pageup", 33.0), c("pagedown", 34.0), c("pause", 19.0), c("scrolllock", 145.0),
    ];
    native("menu_key", "Menu key", "Opens and closes Tequila's menu in the game. While something else has the key, it is F10.", KEYS, "f10")
}

/// The Sound page, which only the native version has. (The rows, their choices and texts are those of its own menu, after COROQ 1.5.1,
/// rad:z4UZCHMaBaq3yLXwHoG1q5DXVQL5U, GPL-3.0-or-later.)
fn sound() -> [FileSetting; 8] {
    use title::Choice;
    const fn c(text: &'static str, value: f64) -> Choice {
        Choice { text, value }
    }
    const SWITCH: &[Choice] = &[c("off", 0.0), c("on", 1.0)];
    const SPEAKERS: &[Choice] = &[c("auto", 0.0), c("stereo", 2.0), c("5.1", 6.0), c("7.1", 8.0)];
    const LATENCIES: &[Choice] = &[c("auto", 0.0), c("low", 1.0), c("safe", 2.0)];
    const CORES: &[Choice] = &[c("fast", 0.0), c("primary", 1.0), c("all", 2.0)];
    const VOLUMES: &[Choice] = &[
        c("0%", 0.0), c("5%", 5.0), c("10%", 10.0), c("15%", 15.0), c("20%", 20.0), c("25%", 25.0), c("30%", 30.0),
        c("35%", 35.0), c("40%", 40.0), c("45%", 45.0), c("50%", 50.0), c("55%", 55.0), c("60%", 60.0), c("65%", 65.0),
        c("70%", 70.0), c("75%", 75.0), c("80%", 80.0), c("85%", 85.0), c("90%", 90.0), c("95%", 95.0), c("100%", 100.0),
    ];
    [
        FileSetting {
            free: Some(is_output),
            ..native(
                "audio_device",
                "Output device",
                "Where the sound plays. If it is unplugged, the Windows default takes over.",
                NO_CHOICES,
                "Windows default",
            )
        },
        // (Beside it, for the time when it is unplugged.)
        FileSetting { free: Some(is_output_name), ..native("audio_device_name", "", "", NO_CHOICES, "") },
        native(
            "audio_volume",
            "Volume",
            "How loud the game is. The game's slider in Windows' volume mixer counts on top of it.",
            VOLUMES,
            "100%",
        ),
        native("audio_mute_background", "Mute in the background", "Silent while another window is in front.", SWITCH, "off"),
        native(
            "audio_speakers",
            "Speakers",
            "Auto follows the output device.",
            SPEAKERS,
            "auto",
        ),
        native(
            "audio_latency",
            "Audio latency",
            "Safe adds 43 ms to prevent crackling when the CPU is busy.",
            LATENCIES,
            "auto",
        ),
        native(
            "audio_cores",
            "Audio cores",
            "Where the audio threads run: beside the frame threads, one per physical core, or on any core.",
            CORES,
            "fast",
        ),
        native(
            "audio_realtime",
            "Real-time audio",
            "Puts the audio threads in Windows' Pro Audio scheduling. Can slow small or hybrid processors. Applies at the next launch.",
            SWITCH,
            "off",
        ),
    ]
}

pub type Values = BTreeMap<String, String>;
pub const DEFAULT: &str = "default";

// Adapted from VK v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later.
// 0.6.0: changes graphics options only (`apply_ps5_pro_preset_for`).
const PS5_PRO_PRESET: &[(&str, &str)] = &[
    ("upscaler", "dlss"),
    ("upscaler_mode", "quality"),
    ("ray_reconstruction", "on"),
    ("path_tracing", "off"),
    ("standalone_rtao", "off"),
    ("vipt", "off"),
    ("sharper_textures", "off"),
    // Max Ray Tracing goes with Ray Reconstruction (`ps5_pro_values_for`): without it the
    // edges of car windows fray and reflections smear while the camera turns.
    ("beer_rr", "on"),
    ("frame_generation", "off"),
    ("frame_generator", "dlss"),
    ("frame_rate", "60"),
    ("first_person", "off"),
    ("motion_blur", "off"),
    ("reflex", "on"),
    ("draw_scale", "100%"),
    // 0.5.1: as VK and LMB ship it (ultra structures, ray-traced shadows of distant
    // lights, long shadows below); the guarded options stay off (screen-space sun
    // shadows 0, VRS, tree tessellation, unclamped volumetrics: larp-hle clamps them).
    ("bvh_quality", "ultra"),
    ("rt_directional_shadows", "low"),
    ("rt_lod_light_shadows", "on"),
    ("rt_dynamic_shadows", "on"),
    // Ultra GI produces white outdoor fog (see larp-hle's clamp_gi_ultra).
    ("global_illumination_quality", "high"),
    ("reflection_quality", "high"),
    ("mirror_quality", "high"),
    ("directional_shadow_quality", "high"),
    ("local_shadow_quality", "high"),
    ("shadow_soft_shadows", "high"),
    ("directional_screen_space_shadow_quality", "0"),
    ("desired_fps", "60"),
    // Leave the aggregate graphics_quality_preset at the title default, as
    // in PS5 Pro.ini. Select the individual quality levels explicitly.
    ("lighting_quality", "high"),
    ("particle_quality", "high"),
    ("subsurface_scatter_quality", "high"),
    ("tessellation", "high"),
    ("texture_quality", "high"),
    ("volumetrics_quality", "medium"),
    ("water_quality", "high"),
    ("async_compute_enabled", "off"),
    ("damage_models_enabled", "on"),
    ("decal_quality", "high"),
    ("decoration_resolution_shift", "0"),
    ("deepsurface_quality", "high"),
    ("fur_display_quality", "high"),
    ("hair_gpu_memory_budget", "high"),
    ("hair_simulation_quality", "high"),
    ("texture_streaming_quality", "high"),
    // The console's own value for both. "high", as before, was a step below it.
    ("ped_max_texture_quality", "ultra"),
    ("ped_prop_max_texture_quality", "ultra"),
    ("pom_quality", "high"),
    ("shadow_alpha_shadow_quality", "high"),
    ("shadow_alpha_tinted_shadows", "on"),
    ("shadow_grass_shadows", "high"),
    ("shadow_long_shadows", "on"),
    ("shadow_particle_shadows", "on"),
    ("tree_tessellation_enabled", "off"),
    ("vehicle_max_texture_quality", "ultra"),
    ("vehicle_hd_count", "2"),
    ("volumetrics_lighting_quality", "medium"),
    // Keep the raymarch grid aligned with interior occlusion under DLSS.
    ("volumetrics_raymarch_resolution_unclamped", "off"),
    ("water_lighting_quality", "high"),
    ("water_simulation_quality", "high"),
    ("water_surface_wave_sim_quality", "high"),
    ("weapon_max_texture_quality", "high"),
    ("map_msaa", "on"),
    ("vrs_enabled", "off"),
    ("timecycle_quality", "medium"),
];

/// PS5 Pro RT: these in the place of the PS5 Pro preset's. Rays cast the shadows of the sun and
/// of the local lights, so the shadow maps are only for what the rays leave out, and small ones do.
/// As on the console, and as Fidelity has it. The light from walls and floors is kept steady with it.
const PS5_PRO_RT: &[(&str, &str)] = &[
    ("rt_directional_shadows", "high"),
    ("rt_local_shadows", "high"),
    ("directional_shadow_quality", "low"),
    ("local_shadow_quality", "low"),
    ("steady_indirect_light", "on"),
];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Definition {
    key: &'static str,
    label: &'static str,
    description: &'static str,
    choices: Vec<&'static str>,
    default_detail: Option<&'static str>,
    advanced: bool,
    launch_only: bool,
}

pub fn definitions() -> Vec<Definition> {
    file_settings()
        .filter(|def| !def.label.is_empty())
        .map(|def| Definition {
            key: def.key,
            label: def.label,
            description: def.about,
            choices: def.choices.iter().map(|choice| choice.text).collect(),
            default_detail: def.default_detail,
            advanced: def.page == Page::Untested,
            launch_only: def.at_launch,
        })
        .collect()
}

pub(crate) fn entry(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    if line.starts_with([';', '#', '[']) {
        return None;
    }
    let (key, value) = line.split_once('=')?;
    Some((key.trim(), value.split([';', '#']).next()?.trim()))
}

impl FileSetting {
    /// Whether `value` is one of its choices, as they are written.
    fn has(&self, value: &str) -> bool {
        self.free.is_some_and(|free| free(value))
            || self.choices.iter().any(|choice| choice.text == value)
            || between_steps(self.key, value)
    }
}

/// Whether the file may have `value` for `key` although the menus have no such step.
fn between_steps(key: &str, value: &str) -> bool {
    match key {
        "upscaler_mode" => custom_scale(value).is_some(),
        "frame_rate" => custom_frame_rate(value).is_some(),
        _ => false,
    }
}

/// A whole number of frames a second that `frame_rate` takes, whether the menus have it or not.
pub(crate) fn custom_frame_rate(value: &str) -> Option<u32> {
    value.parse::<u32>().ok().filter(|rate| (10..=1000).contains(rate) && rate.to_string() == value)
}

/// A part of the output's width that `upscaler_mode` takes beside its named steps.
pub(crate) fn custom_scale(value: &str) -> Option<f64> {
    value.parse().ok().filter(|scale| (0.33..=1.0).contains(scale))
}

fn parse_value<'a>(def: &FileSetting, value: &'a str) -> Option<&'a str> {
    if value.eq_ignore_ascii_case(DEFAULT) {
        return Some(DEFAULT);
    }
    if let Some(free) = def.free {
        return Some(value).filter(|value| free(value));
    }
    let value = SETTINGS.iter().find(|s| s.key == def.key).map_or(value, |s| s.choice_word(value));
    def.choices
        .iter()
        .find(|choice| choice.text.eq_ignore_ascii_case(value))
        .or_else(|| {
            let number = value.parse::<f64>().ok()?;
            def.choices
                .iter()
                .find(|choice| (choice.value - number).abs() < 1e-4)
        })
        .map(|choice| choice.text)
        .or_else(|| Some(value).filter(|value| between_steps(def.key, value)))
}

/// `panel_side` of the native version until v1.1.0, which knew the two upper corners, as a value of `panel_corner`.
pub fn corner_of_side(side: &str) -> Option<&'static str> {
    match side.to_ascii_lowercase().as_str() {
        "left" => Some("top-left"),
        "right" => Some("top-right"),
        _ => None,
    }
}

const GYRO_KEYS: &[&str] = &["gyro_activation", "gyro_space", "gyro_sensitivity_x", "gyro_sensitivity_y", "gyro_deadzone", "gyro_tightening", "gyro_touch_pause"];

fn gyro_value(key: &str, value: &str) -> Option<String> {
    if value.eq_ignore_ascii_case(DEFAULT) { return Some(DEFAULT.into()); }
    let choices: &[&str] = match key {
        "gyro_activation" => &["off", "always", "aiming", "on_foot"],
        "gyro_space" => &["player", "world", "local_yaw", "local_roll", "local_yaw_roll", "laser_pointer"],
        "gyro_touch_pause" => &["off", "on"],
        "gyro_deadzone" | "gyro_tightening" => {
            const STOPS: &[f64] = &[0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 7.5, 10.0];
            let v: f64 = value.parse().ok()?;
            return STOPS.iter().find(|&&stop| (stop - v).abs() < 1e-6).map(|stop| stop.to_string());
        }
        "gyro_sensitivity_x" | "gyro_sensitivity_y" => {
            let v: f64 = value.parse().ok()?;
            return (v.is_finite() && (0.0..=10.0).contains(&v) && ((v * 10.0).round() - v * 10.0).abs() < 1e-6)
                .then(|| format!("{v:.1}"));
        }
        _ => return None,
    };
    choices.iter().find(|v| v.eq_ignore_ascii_case(value)).map(|v| (*v).to_owned())
}

fn parse(text: &str) -> Values {
    let mut values = Values::new();
    let line = |of: &str| text.trim_start_matches('\u{feff}').lines().filter_map(entry).filter(|(key, _)| *key == of).last();
    if line("panel_corner").is_none()
        && let Some(corner) = line("panel_side").and_then(|(_, side)| corner_of_side(side))
    {
        values.insert("panel_corner".into(), corner.into());
    }
    let mut controller = false;
    for line in text.trim_start_matches('\u{feff}').lines() {
        if line.trim_start().starts_with('[') {
            controller = line.trim().eq_ignore_ascii_case("[controller]");
        }
        let Some((key, value)) = entry(line) else { continue; };
        if GYRO_KEYS.contains(&key) {
            if controller {
                if let Some(value) = gyro_value(key, value) {
                    if value == DEFAULT { values.remove(key); } else { values.insert(key.into(), value); }
                }
            }
            continue;
        }
        if let Some(def) = file_settings()
            .find(|def| !def.at_launch && def.key == key)
            && let Some(value) = parse_value(&def, value)
        {
            if value == DEFAULT {
                values.remove(key);
            } else {
                values.insert(key.into(), value.into());
            }
        }
    }
    values
}

/// What stands in the player's file, whichever way an editor wrote it down: the native version reads it so too
/// (`larp_core::text::read`). Notepad and PowerShell can save it with two bytes for each letter, older programs with one.
pub(crate) fn text_of(bytes: Vec<u8>) -> Result<String> {
    let wide = |read: fn([u8; 2]) -> u16| {
        String::from_utf16_lossy(&bytes[2..].chunks_exact(2).map(|two| read([two[0], two[1]])).collect::<Vec<_>>())
    };
    let text = match bytes[..] {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8(bytes).unwrap_or_else(|error| error.into_bytes().into_iter().map(char::from).collect()),
    };
    ensure!(!text.contains('\0'), "It has bytes that are no text");
    Ok(text)
}

/// Writes a file of the player's that is no UTF-8 anew as such, its text the same: the classic version reads no other.
pub fn keep_as_utf8(file: &Path) -> Result<()> {
    let bytes = match fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).with_context(|| format!("Reading {}", file.display())),
    };
    if std::str::from_utf8(&bytes).is_ok() {
        return Ok(());
    }
    let text = text_of(bytes).with_context(|| format!("Reading {}", file.display()))?;
    atomic_write(file, text.as_bytes())
}

pub fn read_optional(path: &Path) -> Result<String> {
    match fs::read(path) {
        Ok(bytes) => text_of(bytes).with_context(|| format!("Reading {}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error).with_context(|| format!("Reading {}", path.display())),
    }
}

pub fn atomic_write(path: &Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let parent = path
        .parent()
        .context("Destination has no parent directory")?;
    fs::create_dir_all(parent).with_context(|| format!("Creating {}", parent.display()))?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    file.persist(path)
        .with_context(|| format!("Replacing {}", path.display()))?;
    Ok(())
}

pub fn path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("7952987A").join("settings.ini")
}

pub fn load(data_dir: &Path) -> Result<Values> {
    Ok(parse(&read_optional(&path(data_dir))?))
}

fn last_value(text: &str, name: &str) -> Option<String> {
    let lines = text.trim_start_matches('\u{feff}').lines().filter_map(entry);
    lines.filter(|(key, _)| *key == name).last().map(|(_, value)| value.to_owned())
}

/// Steady Indirect Light as settings.ini has it, where the game's menu keeps it; none without a line that says so.
pub fn steady_light(data_dir: &Path) -> Result<Option<bool>> {
    Ok(load(data_dir)?.get("steady_indirect_light").map(|value| value == "on"))
}

/// Writes that line; every other line stays.
pub fn keep_steady_light(data_dir: &Path, on: bool) -> Result<()> {
    keep_lines(data_dir, "[picture]", &[("steady_indirect_light", if on { "on" } else { "off" })])
}

/// The Resolution chosen in the game's menu or by hand in settings.ini; none on `default` or without a line the game can read.
/// (The last such line counts, as in the game. Given as `WxH`, however it is written there.)
pub fn chosen_resolution(data_dir: &Path) -> Result<Option<String>> {
    let text = read_optional(&path(data_dir))?;
    let lines = text.trim_start_matches('\u{feff}').lines().filter_map(entry).filter(|(key, _)| *key == "resolution");
    let last = lines.map(|(_, value)| value).filter(|value| value.eq_ignore_ascii_case(DEFAULT) || title::output_choice(value).is_some()).last();
    Ok(last.and_then(title::output_choice).map(|(w, h)| format!("{w}x{h}")))
}

/// The controller combination for the game's menu as settings.ini has it (`pad_menu`, `pad_menu_chord`); none without a `pad_menu` line.
pub fn pad_menu(data_dir: &Path) -> Result<Option<(bool, String)>> {
    let text = read_optional(&path(data_dir))?;
    let last = |name: &str| last_value(&text, name);
    Ok(last("pad_menu").map(|on| (on.eq_ignore_ascii_case("on"), last("pad_menu_chord").unwrap_or_default())))
}

/// Writes those two lines; every other line stays.
pub fn keep_pad_menu(data_dir: &Path, on: bool, chord: &str) -> Result<()> {
    keep_lines(data_dir, "[controls]", &[("pad_menu", if on { "on" } else { "off" }), ("pad_menu_chord", chord)])
}

/// Writes these lines, new ones at the head of `section`.
fn keep_lines(data_dir: &Path, section: &str, new: &[(&str, &str)]) -> Result<()> {
    let file = path(data_dir);
    let before = read_optional(&file)?;
    let newline = if before.contains("\r\n") || before.is_empty() { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = before.lines().map(str::to_owned).collect();
    for &(name, value) in new {
        let line = format!("{name} = {value}");
        let is = |line: &str| entry(line.trim_start_matches('\u{feff}')).is_some_and(|(key, _)| key == name);
        if let Some(at) = lines.iter().rposition(|line| is(line)) {
            lines[at] = line;
        } else if let Some(at) = lines.iter().position(|line| line.trim_start_matches('\u{feff}').trim() == section) {
            lines.insert(at + 1, line);
        } else {
            lines.extend([section.to_owned(), line]);
        }
    }
    atomic_write(&file, (lines.join(newline) + newline).as_bytes())
}

fn backup_path(data_dir: &Path) -> std::path::PathBuf {
    path(data_dir).with_file_name("settings-old.ini")
}

pub fn has_settings_backup(data_dir: &Path) -> Result<bool> {
    let backup = backup_path(data_dir);
    match fs::metadata(&backup) {
        Ok(info) => Ok(info.is_file()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("Checking {}", backup.display())),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GpuPresetProfile {
    vendor_id: u32,
    vram_bytes: u64,
}

const VENDOR_NVIDIA: u32 = 0x10de;
const VENDOR_AMD: u32 = 0x1002;
const VENDOR_INTEL: u32 = 0x8086;
/// Minimum dedicated VRAM before the PS5 Pro preset enables DLSS Ray Reconstruction
/// automatically (10 GiB floor, aligned with the runtime 9.5 GiB `NEEDS_CARD` guard).
const RR_PRESET_MIN_VRAM_BYTES: u64 = 10 * 1024 * 1024 * 1024;
/// Minimum dedicated VRAM before defaulting to Series X (~11 GiB floor covering
/// 12 GB-class cards with WDDM/GiB rounding; 8–10 GB cards start on Series S).
const SERIES_X_MIN_VRAM_BYTES: u64 = 11 * 1024 * 1024 * 1024;

// Match the host's DXGI order where available. Legacy enumeration is in
// display order, so a laptop's display adapter can precede the discrete GPU.
#[cfg(any(windows, test))]
fn pick_gpu(
    adapters: &[GpuPresetProfile],
    high_performance_order: bool,
) -> Option<GpuPresetProfile> {
    if high_performance_order {
        adapters
            .iter()
            .find(|gpu| gpu.vram_bytes > 0)
            .or(adapters.first())
            .copied()
    } else {
        adapters
            .iter()
            .min_by_key(|gpu| std::cmp::Reverse(gpu.vram_bytes))
            .copied()
    }
}

/// The card the presets go by. Windows is asked once: listing the cards takes a moment (a laptop wakes its second one
/// for it), and every preset button asked again.
fn detect_gpu() -> Option<GpuPresetProfile> {
    static GPU: std::sync::OnceLock<GpuPresetProfile> = std::sync::OnceLock::new();
    match GPU.get() {
        Some(gpu) => Some(*gpu),
        None => find_gpu().map(|gpu| *GPU.get_or_init(|| gpu)),
    }
}

#[cfg(windows)]
fn find_gpu() -> Option<GpuPresetProfile> {
    use windows::{
        Win32::Graphics::Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
            DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1, IDXGIFactory1, IDXGIFactory6,
        },
        core::Interface,
    };

    // SAFETY: plain DXGI adapter enumeration; descriptors are filled by DXGI.
    unsafe {
        let factory = CreateDXGIFactory1::<IDXGIFactory1>().ok()?;
        let preferred = factory.cast::<IDXGIFactory6>().ok();
        let enumerate = |preferred: Option<&IDXGIFactory6>| {
            let adapters: Vec<_> = (0..)
                .map_while(|index| {
                    match preferred {
                        Some(f6) => f6.EnumAdapterByGpuPreference::<IDXGIAdapter1>(
                            index,
                            DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
                        ),
                        None => factory.EnumAdapters1(index),
                    }
                    .ok()
                })
                .filter_map(|adapter| adapter.GetDesc1().ok())
                .filter(|desc| {
                    desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0
                        && (desc.VendorId, desc.DeviceId) != (0x1414, 0x8c)
                        && (desc.DedicatedVideoMemory > 0
                            || matches!(desc.VendorId, VENDOR_NVIDIA | VENDOR_AMD | VENDOR_INTEL))
                })
                .map(|desc| GpuPresetProfile {
                    vendor_id: desc.VendorId,
                    vram_bytes: desc.DedicatedVideoMemory as u64,
                })
                .collect();
            pick_gpu(&adapters, preferred.is_some())
        };
        preferred
            .as_ref()
            .and_then(|f6| enumerate(Some(f6)))
            .or_else(|| enumerate(None))
    }
}

#[cfg(not(windows))]
fn find_gpu() -> Option<GpuPresetProfile> {
    None
}

/// Use the same high-performance adapter as the launcher's graphics presets.
pub(crate) fn amd_gpu() -> bool {
    detect_gpu().is_some_and(|gpu| gpu.vendor_id == VENDOR_AMD)
}

fn ps5_pro_values() -> Values {
    PS5_PRO_PRESET
        .iter()
        .map(|&(key, value)| (key.into(), value.into()))
        .collect()
}

/// Minimum dedicated VRAM required for the enlarged stream pool (`pager.rs`
/// unlocks past 6.09 GiB only at >= 14 GiB), so PS5 Pro lowers texture
/// streaming from `high` to `medium` below 14 GiB (e.g. 12 GB GPUs).
const HIGH_STREAMING_MIN_VRAM_BYTES: u64 = 14 << 30;

/// Adapts the PS5 Pro preset to the detected GPU vendor and VRAM so non-NVIDIA
/// GPUs get native upscalers (`fsr` / `xess`), `ray_reconstruction = on` is
/// only enabled on NVIDIA GPUs with >= 12 GB class VRAM, and GPUs under 14 GiB
/// use `texture_streaming_quality = medium` to avoid 12 GB VRAM overflow.
fn ps5_pro_values_for(gpu: Option<GpuPresetProfile>) -> Values {
    let mut values = ps5_pro_values();
    let vram_bytes = gpu.map(|g| g.vram_bytes).unwrap_or(0);
    if vram_bytes < HIGH_STREAMING_MIN_VRAM_BYTES {
        values.insert("texture_streaming_quality".into(), "medium".into());
    }
    match gpu.map(|g| g.vendor_id) {
        Some(VENDOR_NVIDIA) => {
            if vram_bytes < RR_PRESET_MIN_VRAM_BYTES {
                values.insert("ray_reconstruction".into(), "off".into());
            }
        }
        Some(vendor) => {
            let backend = if vendor == VENDOR_INTEL {
                "xess"
            } else {
                "fsr"
            };
            values.insert("upscaler".into(), backend.into());
            values.insert("frame_generator".into(), backend.into());
            values.insert("reflex".into(), "off".into());
            values.insert("ray_reconstruction".into(), "off".into());
        }
        None => {
            // Auto tries available DLSS, then FSR. Forcing an unavailable
            // backend would bypass that fallback on an unidentified GPU.
            values.remove("upscaler");
            values.remove("frame_generator");
            values.insert("ray_reconstruction".into(), "off".into());
        }
    }
    if values.get("ray_reconstruction").map(String::as_str) != Some("on") {
        values.insert("beer_rr".into(), "off".into());
    }
    values
}

fn ps5_pro_rt_values_for(gpu: Option<GpuPresetProfile>) -> Values {
    let mut values = ps5_pro_values_for(gpu);
    values.extend(PS5_PRO_RT.iter().map(|&(key, value)| (key.into(), value.into())));
    values
}

/// Keys of the preset that are no graphics quality but the player's own choice. PS5 Pro gives
/// them a value only where the player has none; the console presets leave them alone.
const PLAYERS_OWN: &[&str] = &[
    "frame_generation",
    "frame_generator",
    "frame_rate",
    "first_person",
    "motion_blur",
    "reflex",
    "draw_scale",
];

/// The graphics options among the picture settings. The others there are the player's: the
/// screen and HDR, screen effects, crowds and traffic, sharpening, the overlay.
const PICTURE_QUALITY: &[&str] = &[
    "upscaler",
    "upscaler_mode",
    "ray_reconstruction",
    "path_tracing",
    "standalone_rtao",
    "vipt",
    "rr_mode",
    "rr_preset",
    "beer_rr",
    "neural_rendering",
    "neural_rendering_scale",
    "texture_detail",
    "sharper_textures",
    "full_reflections",
    "scaling_mode",
    "taa",
    "steady_indirect_light",
];

/// Graphics options of the native version alone: they are in the player's file once chosen in
/// its menu, and no preset names them.
const NATIVE_QUALITY: &[&str] = &["rr_preset"];

/// `text` without the lines of [`NATIVE_QUALITY`] (their comments stay), so that a preset
/// puts these back to the title's own too.
fn without_native_quality(text: &str) -> String {
    text.split_inclusive('\n')
        .filter_map(|line| {
            if !entry(line).is_some_and(|(key, _)| NATIVE_QUALITY.contains(&key)) {
                return Some(line.to_owned());
            }
            comment_only(line)
        })
        .collect()
}

fn apply_ps5_pro_preset_for(data_dir: &Path, gpu: Option<GpuPresetProfile>) -> Result<Values> {
    apply_tuned_preset(data_dir, ps5_pro_values_for(gpu))
}

/// Saves the current settings.ini to settings-old.ini, then sets the graphics options: each
/// one the preset does not name goes back to the title's own, so none stays from another
/// preset or card. Every other line of the file is the player's and is kept.
fn apply_tuned_preset(data_dir: &Path, preset: Values) -> Result<Values> {
    let own = load(data_dir)?;
    let mut values: Values = file_settings()
        .filter(|def| !def.at_launch)
        .filter(|def| def.page == Page::Untested || PICTURE_QUALITY.contains(&def.key))
        .map(|def| (def.key.into(), DEFAULT.into()))
        .collect();
    values.extend(preset);
    values.retain(|key, _| !PLAYERS_OWN.contains(&key.as_str()) || !own.contains_key(key));
    // "Force on" is on too, and the player's own word on what a small card may do.
    if let Some(rr) = values.get_mut("ray_reconstruction").filter(|rr| *rr == "on")
        && own.get("ray_reconstruction").is_some_and(|own| own == RR_FORCE)
    {
        *rr = RR_FORCE.into();
    }
    backup_and_write(data_dir, |text| rewrite(&without_native_quality(text), &values))
}

/// Keys a settings file may carry between PCs: every key the launcher
/// writes, except the ones set at launch and the names of what this PC has.
pub fn shareable_keys() -> impl Iterator<Item = &'static str> {
    file_settings().filter(|def| !def.at_launch && def.free.is_none()).map(|def| def.key)
}

/// Whether `value` is one of `key`'s choices (or `default`).
pub fn valid_choice(key: &str, value: &str) -> bool {
    file_settings()
        .find(|def| def.key == key && !def.at_launch)
        .is_some_and(|def| value == DEFAULT || def.has(value))
}

/// Saves the current settings.ini to settings-old.ini, then applies `changes`
/// like [`save`] (other lines of the file are kept).
pub fn save_with_backup(data_dir: &Path, changes: &Values) -> Result<Values> {
    backup_and_write(data_dir, |text| rewrite(text, changes))
}

/// Saves the current settings.ini to settings-old.ini, then puts every option the launcher or the native version's menu
/// writes there back to its default. Other lines of the file are kept. `None`: there is nothing to reset, in the launch
/// options neither (`launch_too`: there is), and both files stay as they are. The backup is then still the one of the
/// reset before, with the player's own settings.
pub fn reset(data_dir: &Path, launch_too: bool) -> Result<Option<Values>> {
    let values: Values =
        file_settings().filter(|def| !def.at_launch).map(|def| (def.key.into(), DEFAULT.into())).collect();
    // (The Resolution chosen in the game too, which `rewrite` leaves to the player.)
    let at_launch = |key: &str| file_settings().any(|def| def.at_launch && def.key == key);
    let defaults = |text: &str| rewrite(&without_keys(&without_native_quality(text), at_launch), &values);
    if !launch_too {
        // (After a reset that turned the launcher's switch for Steady Indirect Light off, saving that switch writes its line.)
        let nothing = read_optional(&path(data_dir)).is_ok_and(|now| {
            let now = match last_value(&now, "steady_indirect_light").as_deref() {
                Some("off") => without_keys(&now, |key| key == "steady_indirect_light"),
                _ => now,
            };
            defaults(&now).is_ok_and(|after| after == now)
        });
        if nothing {
            return Ok(None);
        }
    }
    backup_and_write(data_dir, defaults).map(Some)
}

fn backup_and_write(data_dir: &Path, new: impl FnOnce(&str) -> Result<String>) -> Result<Values> {
    let current = path(data_dir);
    let before = match fs::read(&current) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error).with_context(|| format!("Reading {}", current.display())),
    };
    let text = text_of(before.clone()).with_context(|| format!("Reading {}", current.display()))?;
    let after = new(&text)?;
    atomic_write(&backup_path(data_dir), &before)?;
    atomic_write(&current, after.as_bytes())?;
    Ok(parse(&after))
}

/// What Series X keeps above the console on a PC: the finest textures of cars, people
/// and decals (memory, not GPU time; Series X runs with the 6236 MiB texture pool).
const SERIES_X_TEXTURES: &[(&str, &str)] = &[
    ("texture_quality", "high"),
    ("vehicle_max_texture_quality", "ultra"),
    ("ped_max_texture_quality", "ultra"),
    ("ped_prop_max_texture_quality", "ultra"),
    ("decal_quality", "high"),
];

/// The console presets (Tequila 0.5.1, after VK's console profiles and
/// larp-more-better's `series-s` / `series-x`, GPL-3.0-or-later): every graphics
/// quality the PS5 Pro preset sets goes back to the title's own default, which the
/// title picks for the console it runs as, so the three choices differ.
/// - Series S: DLSS Balanced, no Ray Reconstruction: really asks less of the GPU.
/// - Series X: DLSS Quality and the finest textures of cars, people and decals.
///
/// Merged into the player's file (`save_with_backup`), so the ↺ button restores it.
fn console_values(console: &str) -> Values {
    let mut values: Values = PS5_PRO_PRESET
        .iter()
        .filter(|(key, _)| *key != "upscaler" && !PLAYERS_OWN.contains(key))
        .map(|&(key, _)| (key.into(), DEFAULT.into()))
        .collect();
    values.insert("path_tracing".into(), "off".into());
    values.insert("standalone_rtao".into(), "off".into());
    values.insert("vipt".into(), "off".into());
    values.insert("sharper_textures".into(), "off".into());
    // PS5 Pro RT turns it on.
    values.insert("steady_indirect_light".into(), DEFAULT.into());
    if console == "series-x" {
        values.insert("upscaler_mode".into(), "quality".into());
        values.extend(SERIES_X_TEXTURES.iter().map(|&(key, value)| (key.into(), value.into())));
    } else {
        values.insert("upscaler_mode".into(), "balanced".into());
        values.insert("ray_reconstruction".into(), "off".into());
    }
    values
}

pub fn apply_console_preset(data_dir: &Path, console: &str) -> Result<Values> {
    ensure!(matches!(console, "series-s" | "series-x"), "Choose a console");
    let values = console_values(console);
    backup_and_write(data_dir, |text| rewrite(&without_native_quality(text), &values))
}

/// Whether a card with `vram_bytes` of dedicated memory starts on Series X: from
/// 12 GB-class cards (~11 GiB floor). Smaller ones start on Series S, whose texture
/// pool (3977 MiB instead of 6236) leaves an 8-10 GB card room for the rest.
pub fn series_x_for_vram(vram_bytes: u64) -> bool {
    vram_bytes >= SERIES_X_MIN_VRAM_BYTES
}

/// The dedicated memory of the card the presets go by; 0 when unknown.
pub fn detected_vram() -> u64 {
    static VRAM: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *VRAM.get_or_init(|| detect_gpu().map_or(0, |gpu| gpu.vram_bytes))
}

/// The graphics options the PS5 Pro preset sets on this PC, as `load` reads them back: the
/// launcher shows the preset as the active one while the settings have them all.
pub fn ps5_pro_preset_values() -> Result<Values> {
    as_read_back(ps5_pro_values_for(detect_gpu()))
}

/// The same of PS5 Pro RT.
pub fn ps5_pro_rt_preset_values() -> Result<Values> {
    as_read_back(ps5_pro_rt_values_for(detect_gpu()))
}

fn as_read_back(mut values: Values) -> Result<Values> {
    values.retain(|key, _| !PLAYERS_OWN.contains(&key.as_str()));
    Ok(parse(&rewrite("", &values)?))
}

pub fn apply_ps5_pro_preset(data_dir: &Path) -> Result<Values> {
    apply_ps5_pro_preset_for(data_dir, detect_gpu())
}

pub fn apply_ps5_pro_rt_preset(data_dir: &Path) -> Result<Values> {
    apply_tuned_preset(data_dir, ps5_pro_rt_values_for(detect_gpu()))
}

pub fn restore_settings_backup(data_dir: &Path) -> Result<Values> {
    let backup = backup_path(data_dir);
    let before = fs::read(&backup).with_context(|| format!("Reading {}", backup.display()))?;
    atomic_write(&path(data_dir), &before)?;
    fs::remove_file(&backup).with_context(|| format!("Removing {}", backup.display()))?;
    load(data_dir)
}

fn comment_only(line: &str) -> Option<String> {
    let (_, value) = line.split_once('=')?;
    let i = value.find([';', '#'])?;
    let leading = &line[..line.len() - line.trim_start().len()];
    Some(format!("{leading}{}", &value[i..]))
}

/// Keys of VODKA and launchers like it that the native version takes for one of ours while the
/// file has no line of our own (`settings/file.rs` and `settings/foreign.rs` there): theirs, ours.
/// "Default" is no line at all here, so theirs has to go with ours, or it would count again.
const LEGACY_ALIASES: &[(&str, &str)] = &[
    ("color_filter", "yellow_filter"),
    ("overlay_opacity", "panel_opacity"),
    ("panel_side", "panel_corner"),
    ("dlss_rr", "ray_reconstruction"),
    ("fullscreen", "display_mode"),
    ("no_vignette", "vignette"),
];

/// Keys of theirs that neither version answers to, and that players' files were seen to have.
/// A key that is not listed may be one of a newer version, and is never touched.
const LEGACY_DEAD: &[&str] = &[
    "anisotropic_all",
    "fast_simulation",
    "fg_dilated",
    "fg_jittered",
    "graphics",
    "key_icons",
    "ds_triggers",
    "menu_background",
    "menu_color",
    "menu_scale",
    "mfg_unlocker",
    "neural_rendering_auto_mask",
    "neural_rendering_passes",
    "neural_rendering_preset",
    "neural_rendering_style",
    "panel_key",
    "panel_position",
    "perf_overlay",
    "raw_reflections",
    "rr_mode",
    "texture_sharpness",
];

/// `controller_speaker`, `controller_vibration_strength` and the rest of VODKA's pad options.
/// (Our own pad lines are `bind_*` and `macro_*`.)
fn is_legacy_dead(key: &str) -> bool {
    LEGACY_DEAD.contains(&key) || key.starts_with("controller_")
}

/// `text` without the lines whose key `gone` says yes to; their comments stay.
fn without_keys(text: &str, gone: impl Fn(&str) -> bool) -> String {
    let (bom, source) = text.strip_prefix('\u{feff}').map_or(("", text), |source| ("\u{feff}", source));
    let kept = source.split_inclusive('\n').filter_map(|line| {
        if entry(line).is_some_and(|(key, _)| gone(key)) { comment_only(line) } else { Some(line.to_owned()) }
    });
    std::iter::once(bom.to_owned()).chain(kept).collect()
}

fn rewrite(text: &str, changes: &Values) -> Result<String> {
    let text = without_keys(text, |key| {
        LEGACY_ALIASES.iter().any(|(theirs, ours)| *theirs == key && changes.contains_key(*ours))
    });
    let text = text.as_str();
    let defs: HashMap<_, _> = file_settings().map(|def| (def.key, def)).collect();
    for (key, value) in changes {
        if GYRO_KEYS.contains(&key.as_str()) {
            ensure!(gyro_value(key, value).is_some(), "Invalid gyro value for {key}");
            continue;
        }
        let def = defs
            .get(key.as_str())
            .with_context(|| format!("Unknown setting {key}"))?;
        ensure!(!def.at_launch, "{key} is a launch setting");
        ensure!(
            value == DEFAULT || def.has(value),
            "Invalid value for {}",
            if def.label.is_empty() { def.key } else { def.label }
        );
    }

    let (bom, source) = text
        .strip_prefix('\u{feff}')
        .map_or(("", text), |source| ("\u{feff}", source));
    let newline = if source.contains("\r\n") || source.is_empty() {
        "\r\n"
    } else {
        "\n"
    };
    let lines: Vec<_> = source.lines().collect();
    let mut controller = false;
    let last: HashMap<_, _> = lines.iter().enumerate().filter_map(|(i, line)| {
        if line.trim_start().starts_with('[') {
            controller = line.trim().eq_ignore_ascii_case("[controller]");
        }
        entry(line).filter(|(key, _)| !GYRO_KEYS.contains(key) || controller).map(|(key, _)| (key, i))
    }).collect();
    let mut explicit_defaults = HashSet::new();
    for (key, value) in lines.iter().filter_map(|line| entry(line)) {
        if let Some(def) = defs.get(key)
            && let Some(value) = parse_value(def, value)
        {
            if value == DEFAULT {
                explicit_defaults.insert(key);
            } else {
                explicit_defaults.remove(key);
            }
        }
    }
    let mut written = HashSet::new();
    let mut out = Vec::with_capacity(lines.len() + changes.len());
    controller = false;
    for (i, line) in lines.into_iter().enumerate() {
        if line.trim_start().starts_with('[') { controller = line.trim().eq_ignore_ascii_case("[controller]"); }
        let Some((key, value)) = entry(line) else {
            out.push(line.to_owned());
            continue;
        };
        if GYRO_KEYS.contains(&key) && !controller { out.push(line.to_owned()); continue; }
        let def = defs.get(key);
        if def.is_none() && !GYRO_KEYS.contains(&key) {
            out.push(line.to_owned());
            continue;
        }

        if let Some(new) = changes.get(key) {
            if new != DEFAULT && last.get(key) == Some(&i) {
                let (prefix, value) = line.split_once('=').unwrap();
                let after_indent = value.trim_start();
                let whitespace = &value[..value.len() - after_indent.len()];
                let suffix = after_indent.find([';', '#']).map_or("", |pos| {
                    let start = after_indent[..pos].trim_end().len();
                    &after_indent[start..]
                });
                let suffix = if suffix.starts_with([';', '#']) {
                    format!(" {suffix}")
                } else {
                    suffix.to_owned()
                };
                out.push(format!("{prefix}={whitespace}{new}{suffix}"));
                written.insert(key);
            } else if let Some(comment) = comment_only(line) {
                out.push(comment);
            }
        } else if explicit_defaults.contains(key) || value.eq_ignore_ascii_case(DEFAULT) {
            if let Some(comment) = comment_only(line) {
                out.push(comment);
            }
        } else {
            out.push(line.to_owned());
        }
    }

    for (page, section) in [(Some(Page::Picture), "picture"), (Some(Page::Untested), "untested"), (None, "controller")] {
        let mut additions: Vec<_> = file_settings()
            .filter_map(|def| {
                let value = changes.get(def.key)?;
                (Some(def.page) == page && value != DEFAULT && !written.contains(def.key))
                    .then(|| format!("{} = {value}", def.key))
            })
            .collect();
        if page.is_none() {
            additions.extend(GYRO_KEYS.iter().filter_map(|&key| {
                let value = changes.get(key)?;
                (value != DEFAULT && !written.contains(key)).then(|| format!("{key} = {value}"))
            }));
        }
        if additions.is_empty() {
            continue;
        }
        let header = format!("[{section}]");
        if let Some(start) = out
            .iter()
            .rposition(|line| line.trim().eq_ignore_ascii_case(&header))
        {
            let end = out[start + 1..]
                .iter()
                .position(|line| line.trim_start().starts_with('['))
                .map_or(out.len(), |next| start + 1 + next);
            let after = (start + 1..end)
                .rev()
                .find(|i| entry(&out[*i]).is_some())
                .unwrap_or(start);
            out.splice(after + 1..after + 1, additions);
        } else {
            if out.last().is_some_and(|line| !line.is_empty()) {
                out.push(String::new());
            }
            out.push(header);
            out.extend(additions);
        }
    }

    if out.is_empty() {
        return Ok(bom.to_owned());
    }
    Ok(format!("{bom}{}{newline}", out.join(newline)))
}

/// Moves 0.8.0's switch "Force Ray Reconstruction & Max RT" into Ray Reconstruction itself, where it is the
/// choice "force on". The switch did nothing with Ray Reconstruction off, so off stays off. `true`: `launch`
/// has changed and wants saving.
pub fn take_over_rr_force(data_dir: &Path, launch: &mut crate::config::LaunchOptions) -> Result<bool> {
    if !launch.rr_force {
        return Ok(false);
    }
    if load(data_dir)?.get("ray_reconstruction").is_some_and(|value| value == "on") {
        save(data_dir, &Values::from([("ray_reconstruction".into(), RR_FORCE.into())]))?;
    }
    launch.rr_force = false;
    Ok(true)
}

/// Writes `changes` into the player's file. Setting something back to its default takes the dead
/// lines of older programs out too ([`LEGACY_DEAD`]).
pub fn save(data_dir: &Path, changes: &Values) -> Result<Values> {
    let path = path(data_dir);
    let before = read_optional(&path)?;
    let mut after = rewrite(&before, changes)?;
    // A reset also clears what an older program left there and nothing reads.
    if changes.values().any(|value| value == DEFAULT) {
        after = without_keys(&after, is_legacy_dead);
    }
    if before != after || !path.exists() {
        atomic_write(&path, after.as_bytes())?;
    }
    Ok(parse(&after))
}

#[cfg(test)]
mod tests {
    #[test]
    fn native_tracing_round_trips_and_every_preset_clears_it() {
        for mode in ["off", "lite", "full"] {
            let changes = Values::from([("path_tracing".into(), mode.into())]);
            assert_eq!(parse(&rewrite("[picture]\npath_tracing = full # keep\n", &changes).unwrap()), changes);
        }
        assert!(!valid_choice("path_tracing", "on"));
        for preset in [ps5_pro_values(), console_values("series-s"), console_values("series-x")] {
            assert_eq!(preset["path_tracing"], "off");
            assert_eq!(preset["standalone_rtao"], "off");
            assert_eq!(preset["vipt"], "off");
            assert!(!preset.contains_key("vipt_profile") && !preset.contains_key("vipt_split"));
            assert_eq!(preset["sharper_textures"], "off");
        }
        for mode in ["off", "on"] {
            let changes = Values::from([("sharper_textures".into(), mode.into())]);
            assert_eq!(parse(&rewrite("[picture]\nsharper_textures = on # keep\n", &changes).unwrap()), changes);
        }
    }

    #[test]
    fn gyro_values_round_trip_without_touching_bindings() {
        let before = "[picture]\r\nhdr = on\r\n[controller]\r\nbind_a = pad:b\r\n";
        let changes = Values::from([("gyro_activation".into(), "aiming".into()), ("gyro_sensitivity_x".into(), "2.1".into())]);
        let after = rewrite(before, &changes).unwrap();
        assert!(after.contains("[controller]\r\nbind_a = pad:b\r\ngyro_activation = aiming\r\ngyro_sensitivity_x = 2.1"));
        let got = parse(&after);
        assert_eq!(got["gyro_sensitivity_x"], "2.1");
        assert_eq!(got["gyro_activation"], "aiming");
        assert_eq!(got["hdr"], "on");
        assert_eq!(parse("[picture]\ngyro_activation = always\n[controller]\ngyro_space = world\n").get("gyro_activation"), None);
        assert!(rewrite(&after, &Values::from([("gyro_sensitivity_x".into(), "2.15".into())])).is_err());
        assert!(rewrite(&after, &Values::from([("gyro_activation".into(), "bad".into())])).is_err());
        for value in ["0", "0.1", "0.2", "0.3", "0.4", "0.5", "0.75", "1", "1.25", "1.5", "2", "2.5", "3", "4", "5", "7.5", "10"] {
            for key in ["gyro_deadzone", "gyro_tightening"] {
                let values = Values::from([(key.into(), value.into())]);
                let saved = rewrite(&after, &values).unwrap();
                assert_eq!(parse(&saved)[key], value);
            }
        }
        assert!(rewrite(&after, &Values::from([("gyro_deadzone".into(), "0.8".into())])).is_err());
        assert!(rewrite(&after, &Values::from([("gyro_tightening".into(), "1.2".into())])).is_err());
        let off = rewrite(&after, &Values::from([("gyro_activation".into(), "off".into())])).unwrap();
        assert_eq!(parse(&off)["gyro_activation"], "off");
        assert_eq!(parse(&off)["gyro_sensitivity_x"], "2.1");
        assert!(off.contains("bind_a = pad:b"));
    }

    #[test]
    fn console_presets_reset_quality_and_keep_display_choices() {
        let values = console_values("series-s");
        assert_eq!(values["upscaler_mode"], "balanced");
        assert_eq!(values["ray_reconstruction"], "off");
        assert_eq!(values["vehicle_max_texture_quality"], DEFAULT);
        assert_eq!(values["bvh_quality"], DEFAULT);
        let x = console_values("series-x");
        assert_eq!(x["upscaler_mode"], "quality");
        assert_eq!(x["ray_reconstruction"], DEFAULT);
        assert_eq!(x["vehicle_max_texture_quality"], "ultra");
        assert_eq!(x["bvh_quality"], DEFAULT);
        for key in PLAYERS_OWN.iter().chain(&["upscaler"]) {
            assert!(!values.contains_key(*key) && !x.contains_key(*key), "{key}");
        }
        // Every key and value is one rewrite accepts, and the three presets differ.
        rewrite("", &values).unwrap();
        rewrite("", &x).unwrap();
        assert_ne!(parse(&rewrite("", &x).unwrap()), parse(&rewrite("", &ps5_pro_values()).unwrap()));
        // Merged into a player's file: quality overrides go, other lines stay.
        let before = "hdr = on\r\nbvh_quality = ultra\r\nupscaler_mode = quality\r\n";
        let after = parse(&rewrite(before, &values).unwrap());
        assert_eq!(after.get("hdr").map(String::as_str), Some("on"));
        assert_eq!(after.get("upscaler_mode").map(String::as_str), Some("balanced"));
        assert!(after.get("bvh_quality").is_none_or(|v| v == DEFAULT));
        assert!(series_x_for_vram(12 << 30) && series_x_for_vram(11 << 30));
        assert!(!series_x_for_vram(10 << 30) && !series_x_for_vram(8 << 30) && !series_x_for_vram(0));
    }

    use super::*;

    #[test]
    fn ps5_pro_preset_matches_title_choices_and_round_trips() {
        let changes = ps5_pro_values();
        assert_eq!(changes.len(), PS5_PRO_PRESET.len(), "duplicate preset key");
        assert!(!changes.contains_key("hdr"));
        assert_eq!(changes["global_illumination_quality"], "high");
        assert_eq!(changes["timecycle_quality"], "medium");
        assert_eq!(changes["volumetrics_quality"], "medium");
        assert_eq!(changes["volumetrics_lighting_quality"], "medium");
        assert!(!changes.contains_key("graphics_quality_preset"));
        assert_eq!(changes["draw_scale"], "100%");
        assert_eq!(changes["directional_screen_space_shadow_quality"], "0");
        assert_eq!(changes["local_shadow_quality"], "high");
        assert_eq!(changes["directional_shadow_quality"], "high");
        assert_eq!(changes["shadow_soft_shadows"], "high");
        assert_eq!(changes["async_compute_enabled"], "off");
        assert_eq!(changes["vrs_enabled"], "off");
        assert_eq!(changes["tree_tessellation_enabled"], "off");
        assert_eq!(changes["volumetrics_raymarch_resolution_unclamped"], "off");
        for &(key, value) in PS5_PRO_PRESET {
            let def = file_settings().find(|def| def.key == key).unwrap();
            assert!(
                def.choices.iter().any(|choice| choice.text == value),
                "{key} = {value}"
            );
        }
        assert_eq!(parse(&rewrite("", &changes).unwrap()), changes);
    }

    #[test]
    fn ps5_pro_rt_is_ps5_pro_with_ray_traced_shadows() {
        let temp = tempfile::tempdir().unwrap();
        for vram_bytes in [12 << 30, 16 << 30] {
            let gpu = Some(GpuPresetProfile { vendor_id: VENDOR_NVIDIA, vram_bytes });
            let (rt, pro) = (ps5_pro_rt_values_for(gpu), ps5_pro_values_for(gpu));
            assert!(rt.iter().all(|(key, value)| valid_choice(key, value)), "{rt:?}");
            for &(key, value) in PS5_PRO_RT {
                assert_eq!(rt[key], value);
                assert_ne!(pro.get(key).map(String::as_str), Some(value), "{key}");
            }
            for (key, value) in &pro {
                assert!(PS5_PRO_RT.iter().any(|(own, _)| own == key) || rt[key] == *value, "{key}");
            }
            // One after the other: nothing of the first stays, and both keep the player's own lines.
            atomic_write(&path(temp.path()), b"[picture]\nhdr = on\n").unwrap();
            let applied = apply_tuned_preset(temp.path(), rt).unwrap();
            assert_eq!((applied["rt_local_shadows"].as_str(), applied["hdr"].as_str()), ("high", "on"));
            let mut applied = apply_ps5_pro_preset_for(temp.path(), gpu).unwrap();
            assert_eq!(applied.remove("hdr").as_deref(), Some("on"));
            assert_eq!(applied, pro);
            // Nor does a console's keep the steady light.
            apply_ps5_pro_rt_preset(temp.path()).unwrap();
            assert_eq!(steady_light(temp.path()).unwrap(), Some(true));
            assert!(!apply_console_preset(temp.path(), "series-x").unwrap().contains_key("steady_indirect_light"));
        }
        assert_ne!(ps5_pro_rt_preset_values().unwrap(), ps5_pro_preset_values().unwrap());
    }

    #[test]
    fn ps5_pro_uses_dxgi_preference_and_recovers_from_display_order() {
        let integrated = GpuPresetProfile {
            vendor_id: VENDOR_INTEL,
            vram_bytes: 0,
        };
        let amd = GpuPresetProfile {
            vendor_id: VENDOR_AMD,
            vram_bytes: 8 << 30,
        };
        let nv = GpuPresetProfile {
            vendor_id: VENDOR_NVIDIA,
            vram_bytes: 16 << 30,
        };
        assert_eq!(pick_gpu(&[], false), None);
        assert_eq!(pick_gpu(&[integrated], true), Some(integrated));
        assert_eq!(pick_gpu(&[integrated, amd, nv], true), Some(amd));
        assert_eq!(pick_gpu(&[integrated, amd, nv], false), Some(nv));
    }

    #[test]
    fn ps5_pro_replaces_stale_graphics_settings_at_vram_boundaries() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let stale = concat!(
            "[picture]\nhdr = on\nhdr_brightness = 100\nhdr_paper_white = 500\n",
            "hdr_peak_brightness = 4000\nhdr_black_level = 100\ngamma = 30\nexposure = 10\n",
            "neural_rendering = on\nupscaler = dlss\nray_reconstruction = on\n",
            "[untested]\nhdr = 1\nray_reconstruction = 1\ngraphics_quality_preset = 3\n",
            "global_illumination_quality = ultra\nvolumetrics_raymarch_resolution_unclamped = on\n",
        );
        for (vendor_id, vram_bytes, backend, rr, streaming) in [
            (VENDOR_NVIDIA, 0, "dlss", "off", "medium"),
            (VENDOR_NVIDIA, (10 << 30) - 1, "dlss", "off", "medium"),
            (VENDOR_NVIDIA, 10 << 30, "dlss", "on", "medium"),
            (VENDOR_NVIDIA, 11 << 30, "dlss", "on", "medium"),
            (VENDOR_NVIDIA, 12 << 30, "dlss", "on", "medium"),
            (VENDOR_INTEL, (14 << 30) - 1, "xess", "off", "medium"),
            (VENDOR_AMD, 14 << 30, "fsr", "off", "high"),
            (0xffff, 16 << 30, "fsr", "off", "high"),
        ] {
            atomic_write(&path(dir), stale.as_bytes()).unwrap();
            let gpu = Some(GpuPresetProfile {
                vendor_id,
                vram_bytes,
            });
            let values = apply_ps5_pro_preset_for(dir, gpu).unwrap();
            assert_eq!(values, load(dir).unwrap());
            // The player's HDR with its calibration, gamma and exposure are kept.
            let screen =
                ["hdr", "hdr_peak_brightness", "hdr_black_level", "hdr_brightness", "hdr_paper_white", "gamma", "exposure"];
            let kept = parse(stale);
            for key in screen {
                assert_eq!(values.get(key), kept.get(key), "{key}");
            }
            let mut graphics = values.clone();
            graphics.retain(|key, _| !screen.contains(&key.as_str()));
            assert_eq!(graphics, ps5_pro_values_for(gpu));
            assert_eq!(values["upscaler"], backend);
            assert_eq!(values["frame_generator"], backend);
            assert_eq!(values["ray_reconstruction"], rr);
            assert_eq!(values["texture_streaming_quality"], streaming);
            assert_eq!(
                values["reflex"],
                if vendor_id == VENDOR_NVIDIA {
                    "on"
                } else {
                    "off"
                }
            );
            let text = read_optional(&path(dir)).unwrap();
            for key in graphics.keys() {
                assert_eq!(text.lines().filter_map(entry).filter(|(k, _)| k == key).count(), 1, "{key}");
            }
            for key in ["neural_rendering", "graphics_quality_preset"] {
                assert!(!text.contains(key), "{key}");
            }
            assert_eq!(fs::read(backup_path(dir)).unwrap(), stale.as_bytes());
        }
    }

    #[test]
    fn ps5_pro_preset_guards_upscaler_and_ray_reconstruction_by_gpu_and_vram() {
        let gib = 1024 * 1024 * 1024u64;
        // 16 GB NVIDIA keeps DLSS + Ray Reconstruction
        let nv16 = ps5_pro_values_for(Some(GpuPresetProfile {
            vendor_id: VENDOR_NVIDIA,
            vram_bytes: 16 * gib,
        }));
        assert_eq!(nv16["draw_scale"], "100%");
        assert_eq!(nv16["upscaler"], "dlss");
        assert_eq!(nv16["frame_generator"], "dlss");
        assert_eq!(nv16["ray_reconstruction"], "on");

        // 8 GB NVIDIA keeps DLSS but turns Ray Reconstruction off
        let nv8 = ps5_pro_values_for(Some(GpuPresetProfile {
            vendor_id: VENDOR_NVIDIA,
            vram_bytes: 8 * gib,
        }));
        assert_eq!(nv8["upscaler"], "dlss");
        assert_eq!(nv8["frame_generator"], "dlss");
        assert_eq!(nv8["ray_reconstruction"], "off");

        // AMD switches to FSR and turns Ray Reconstruction off
        let amd16 = ps5_pro_values_for(Some(GpuPresetProfile {
            vendor_id: VENDOR_AMD,
            vram_bytes: 16 * gib,
        }));
        assert_eq!(amd16["upscaler"], "fsr");
        assert_eq!(amd16["frame_generator"], "fsr");
        assert_eq!(amd16["ray_reconstruction"], "off");

        // Intel switches to XeSS and turns Ray Reconstruction off
        let intel12 = ps5_pro_values_for(Some(GpuPresetProfile {
            vendor_id: VENDOR_INTEL,
            vram_bytes: 12 * gib,
        }));
        assert_eq!(intel12["upscaler"], "xess");
        assert_eq!(intel12["frame_generator"], "xess");
        assert_eq!(intel12["ray_reconstruction"], "off");

        // Unknown / undetected GPU never forces Ray Reconstruction on blindly
        let unknown = ps5_pro_values_for(None);
        assert!(!unknown.contains_key("upscaler"));
        assert!(!unknown.contains_key("frame_generator"));
        assert_eq!(unknown["ray_reconstruction"], "off");
        assert_eq!(unknown["texture_streaming_quality"], "medium");
        assert_eq!(parse(&rewrite("", &unknown).unwrap()), unknown);
    }

    #[test]
    fn the_old_force_switch_becomes_a_choice_of_ray_reconstruction() {
        for (before, after) in [
            ("[picture]\nhdr = on\nray_reconstruction = on\n", Some("force on")),
            ("[picture]\nray_reconstruction = off\n", Some("off")),
            ("[picture]\nray_reconstruction = force on\n", Some("force on")),
            ("[picture]\nhdr = on\n", None),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            atomic_write(&path(tmp.path()), before.as_bytes()).unwrap();
            let mut launch = crate::config::LaunchOptions::default();
            assert!(!take_over_rr_force(tmp.path(), &mut launch).unwrap());
            assert_eq!(read_optional(&path(tmp.path())).unwrap(), before);
            launch.rr_force = true;
            assert!(take_over_rr_force(tmp.path(), &mut launch).unwrap());
            assert!(!launch.rr_force);
            let values = load(tmp.path()).unwrap();
            assert_eq!(values.get("ray_reconstruction").map(String::as_str), after);
            assert_eq!(values.get("hdr").is_some(), before.contains("hdr"));
        }
        assert!(valid_choice("ray_reconstruction", RR_FORCE));
        assert!(valid_choice("neural_rendering", NR_FORCE));
        for value in ["standard", "natural", "cinematic", "3"] {
            assert!(valid_choice("nr_style", value), "{value}");
        }
        for value in ["0", "1", "2", "3"] {
            assert!(valid_choice("nr_preset", value), "{value}");
        }
        let parsed = parse("[picture]\nnr_style = 2\nnr_preset = 1\n");
        assert_eq!(parsed.get("nr_style").map(String::as_str), Some("cinematic"));
        assert_eq!(parsed.get("nr_preset").map(String::as_str), Some("1"));
        let parsed = parse("[picture]\nnr_style = Style 3\n");
        assert_eq!(parsed.get("nr_style").map(String::as_str), Some("3"));
    }

    #[test]
    fn ps5_pro_keeps_ray_reconstruction_forced_where_it_turns_it_on() {
        let tmp = tempfile::tempdir().unwrap();
        for (vram_bytes, rr) in [(12 << 30, "force on"), (8 << 30, "off")] {
            atomic_write(&path(tmp.path()), b"[picture]\nray_reconstruction = force on\n").unwrap();
            let gpu = Some(GpuPresetProfile { vendor_id: VENDOR_NVIDIA, vram_bytes });
            assert_eq!(apply_ps5_pro_preset_for(tmp.path(), gpu).unwrap()["ray_reconstruction"], rr);
        }
    }

    #[test]
    fn ps5_pro_has_max_ray_tracing_beside_ray_reconstruction() {
        let card = |vendor_id, vram_bytes| Some(GpuPresetProfile { vendor_id, vram_bytes });
        for vram in [11 << 30, 16 << 30, 32 << 30] {
            let pro = ps5_pro_values_for(card(VENDOR_NVIDIA, vram));
            let picked = ["upscaler", "ray_reconstruction", "beer_rr"].map(|key| pro[key].as_str());
            assert_eq!(picked, ["dlss", "on", "on"]);
            assert!(pro.iter().all(|(key, value)| valid_choice(key, value)), "{pro:?}");
        }
        for gpu in [None, card(VENDOR_NVIDIA, 8 << 30), card(VENDOR_AMD, 24 << 30), card(VENDOR_INTEL, 16 << 30)] {
            let pro = ps5_pro_values_for(gpu);
            assert_eq!((pro["ray_reconstruction"].as_str(), pro["beer_rr"].as_str()), ("off", "off"));
        }
        for console in ["series-s", "series-x"] {
            assert_eq!(console_values(console)["beer_rr"], DEFAULT);
        }
    }

    #[test]
    fn ps5_pro_changes_graphics_options_only() {
        let nv16 = Some(GpuPresetProfile { vendor_id: VENDOR_NVIDIA, vram_bytes: 16 << 30 });
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        // One line for every option that is no graphics quality, none of them the preset's own.
        let own: Values = file_settings()
            .filter(|def| !def.at_launch)
            .filter(|def| def.page == Page::Picture && !PICTURE_QUALITY.contains(&def.key))
            .map(|def| {
                let preset = PS5_PRO_PRESET.iter().find(|(key, _)| *key == def.key).map(|&(_, value)| value);
                let choice = def.choices.iter().map(|choice| choice.text).find(|text| Some(*text) != preset);
                (def.key.into(), choice.unwrap_or("{0.0.0}.{an-output}").into())
            })
            .collect();
        for key in PLAYERS_OWN.iter().chain(&["hdr", "dark_edges", "vignette", "depth_of_field", "crowd_density"]) {
            assert!(own.contains_key(*key), "{key}");
        }
        let mut before = own.clone();
        before.extend([("tree_quality", "high"), ("upscaler", "fsr")].map(|(key, value)| (key.into(), value.into())));
        atomic_write(&path(dir), rewrite("; mine\r\nnewer_key = 1\r\n", &before).unwrap().as_bytes()).unwrap();
        let applied = apply_ps5_pro_preset_for(dir, nv16).unwrap();
        for (key, value) in &own {
            assert_eq!(applied.get(key), Some(value), "{key} is the player's");
        }
        for (key, value) in ps5_pro_values_for(nv16) {
            assert!(PLAYERS_OWN.contains(&key.as_str()) || applied[&key] == value, "{key}");
        }
        assert!(!applied.contains_key("tree_quality"), "a graphics quality the preset does not name");
        let text = read_optional(&path(dir)).unwrap();
        assert!(text.contains("; mine") && text.contains("newer_key = 1"));
        // A player without choices of their own gets the preset's: 60 FPS, Reflex on.
        atomic_write(&path(dir), b"").unwrap();
        assert_eq!(apply_ps5_pro_preset_for(dir, nv16).unwrap(), ps5_pro_values_for(nv16));
        assert!(ps5_pro_preset_values().unwrap().keys().all(|key| !PLAYERS_OWN.contains(&key.as_str())));
    }

    #[test]
    fn ps5_pro_preset_replaces_overrides_and_restores_exact_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let original = concat!(
            "\u{feff}; custom settings\r\n[picture]\r\nhdr = on ; keep this\n",
            "frame_rate = 30\r\n[untested]\r\nalpha_transmission = ultra\r\n",
            "volumetrics_raymarch_resolution_unclamped = on\r\n",
            "unknown_key = untouched",
        );
        atomic_write(&path(dir), original.as_bytes()).unwrap();
        let backup = dir.join("7952987A/settings-old.ini");
        atomic_write(&backup, b"older backup").unwrap();
        let nv16 = Some(GpuPresetProfile {
            vendor_id: VENDOR_NVIDIA,
            vram_bytes: 16 * 1024 * 1024 * 1024,
        });
        // The player's HDR and frame rate, and every line that is no graphics option, are kept.
        let mut expected = ps5_pro_values();
        expected.extend([("hdr", "on"), ("frame_rate", "30")].map(|(key, value)| (key.into(), value.into())));
        assert_eq!(apply_ps5_pro_preset_for(dir, nv16).unwrap(), expected);
        assert!(has_settings_backup(dir).unwrap());
        assert_eq!(fs::read(&backup).unwrap(), original.as_bytes());
        let text = fs::read_to_string(path(dir)).unwrap();
        for line in ["; custom settings", "hdr = on ; keep this", "unknown_key = untouched"] {
            assert!(text.contains(line), "{line}");
        }
        assert!(!text.contains("alpha_transmission"));
        let (picture, untested) = text.split_once("[untested]").unwrap();
        for (key, value) in &expected {
            let def = file_settings().find(|def| def.key == key).unwrap();
            let section = if def.page == Page::Picture { picture } else { untested };
            assert!(section.lines().filter_map(entry).any(|line| line == (key.as_str(), value.as_str())), "{key}");
        }

        assert_eq!(restore_settings_backup(dir).unwrap(), parse(original));
        assert_eq!(fs::read(path(dir)).unwrap(), original.as_bytes());
        assert!(!backup.exists());
        assert!(!has_settings_backup(dir).unwrap());
    }

    /// `text` as Notepad's "ANSI" and its two kinds of "Unicode" write it.
    fn other_encodings(text: &str) -> [Vec<u8>; 3] {
        let wide = |mark: [u8; 2], two: fn(u16) -> [u8; 2]| [mark.to_vec(), text.encode_utf16().flat_map(two).collect()].concat();
        [text.chars().map(|c| c as u8).collect(), wide([0xff, 0xfe], u16::to_le_bytes), wide([0xfe, 0xff], u16::to_be_bytes)]
    }

    #[test]
    fn a_file_saved_in_another_encoding_is_read_and_changed_as_text() {
        let dir = tempfile::tempdir().unwrap();
        let file = path(dir.path());
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let own = "; größer, más nítido\r\n[picture]\r\nhdr = on ; für den Fernseher\r\nnewer_key = é\r\n";
        for bytes in other_encodings(own) {
            fs::write(&file, &bytes).unwrap();
            assert_eq!(load(dir.path()).unwrap(), parse(own));
            // One choice changes its line alone.
            save(dir.path(), &Values::from([("hdr".into(), "off".into())])).unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), own.replace("hdr = on", "hdr = off"));
            // A preset keeps the player's lines, and the way back has the very bytes.
            fs::write(&file, &bytes).unwrap();
            let applied = apply_ps5_pro_preset_for(dir.path(), None).unwrap();
            assert_eq!(applied.get("hdr").map(String::as_str), Some("on"));
            let text = fs::read_to_string(&file).unwrap();
            for line in ["; größer, más nítido\r\n", "hdr = on ; für den Fernseher\r\n", "newer_key = é\r\n"] {
                assert!(text.contains(line), "{line}");
            }
            restore_settings_backup(dir.path()).unwrap();
            assert_eq!(fs::read(&file).unwrap(), bytes);
            // For the classic version.
            keep_as_utf8(&file).unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), own);
        }
        for bytes in other_encodings("resolution = 2560x1440 ; für mich\r\n") {
            fs::write(&file, &bytes).unwrap();
            assert_eq!(chosen_resolution(dir.path()).unwrap().as_deref(), Some("2560x1440"));
        }
    }

    #[test]
    fn a_file_that_is_no_text_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let file = path(dir.path());
        keep_as_utf8(&file).unwrap();
        assert!(!file.exists(), "none is made");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        for bytes in [b"h\0d\0r\0".as_slice(), b"\xe9h\0d\0r\0"] {
            fs::write(&file, bytes).unwrap();
            assert!(load(dir.path()).is_err());
            assert!(apply_ps5_pro_preset_for(dir.path(), None).is_err());
            assert!(save(dir.path(), &Values::from([("hdr".into(), "off".into())])).is_err());
            assert!(!has_settings_backup(dir.path()).unwrap());
            let _ = keep_as_utf8(&file);
            assert_eq!(fs::read(&file).unwrap(), bytes);
        }
        // What is UTF-8 stays as it is, its mark too.
        fs::write(&file, "\u{feff}hdr = on ; é\n").unwrap();
        keep_as_utf8(&file).unwrap();
        assert_eq!(fs::read(&file).unwrap(), "\u{feff}hdr = on ; é\n".as_bytes());
    }

    #[test]
    fn presets_put_the_native_rr_model_back_and_restore_brings_it_again() {
        let dir = tempfile::tempdir().unwrap();
        let file = path(dir.path());
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let own = "[picture]\r\nrr_preset = f ; sharper\r\nhdr = on\r\n";
        for console in [None, Some("series-s"), Some("series-x")] {
            fs::write(&file, own).unwrap();
            match console {
                Some(console) => apply_console_preset(dir.path(), console),
                None => apply_ps5_pro_preset_for(dir.path(), None),
            }
            .unwrap();
            let text = fs::read_to_string(&file).unwrap();
            assert!(!text.contains("rr_preset"), "{console:?}: {text}");
            assert!(text.contains("; sharper\r\n") && text.contains("hdr = on\r\n"), "{console:?}: {text}");
            restore_settings_backup(dir.path()).unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), own);
        }
        // Any other change leaves it alone.
        save(dir.path(), &Values::from([("hdr".into(), "off".into())])).unwrap();
        assert!(fs::read_to_string(&file).unwrap().contains("rr_preset = f ; sharper\r\n"));
    }

    #[test]
    fn ps5_pro_preset_restores_defaults_when_no_settings_existed() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        assert!(!has_settings_backup(dir).unwrap());
        apply_ps5_pro_preset(dir).unwrap();
        assert!(has_settings_backup(dir).unwrap());
        assert!(fs::read(backup_path(dir)).unwrap().is_empty());
        assert!(restore_settings_backup(dir).unwrap().is_empty());
        assert!(fs::read(path(dir)).unwrap().is_empty());
        assert!(!has_settings_backup(dir).unwrap());
    }

    #[test]
    fn ps5_pro_preset_leaves_settings_intact_if_backup_fails() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        atomic_write(&path(dir), b"original").unwrap();
        assert!(restore_settings_backup(dir).is_err());
        fs::create_dir(backup_path(dir)).unwrap();
        assert!(apply_ps5_pro_preset(dir).is_err());
        assert_eq!(fs::read(path(dir)).unwrap(), b"original");
    }

    #[test]
    fn a_reset_leaves_no_option_set_and_restore_brings_all_of_them_again() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let own = concat!(
            "; mine\r\n[picture]\r\nhdr = on ; keep this\r\nframe_rate = 30\r\nrr_preset = f\r\n",
            "[untested]\r\nalpha_transmission = ultra\r\nunknown_key = untouched\r\n",
        );
        atomic_write(&path(dir), own.as_bytes()).unwrap();
        assert!(reset(dir, false).unwrap().unwrap().values().all(|value| value == DEFAULT));
        let text = fs::read_to_string(path(dir)).unwrap();
        assert!(load(dir).unwrap().values().all(|value| value == DEFAULT), "{text}");
        assert!(!text.contains("rr_preset"), "{text}");
        for line in ["; mine", "; keep this", "unknown_key = untouched"] {
            assert!(text.contains(line), "{line}");
        }
        restore_settings_backup(dir).unwrap();
        assert_eq!(fs::read_to_string(path(dir)).unwrap(), own);
        // Without a file there is nothing to reset, and nothing to put back.
        fs::remove_file(path(dir)).unwrap();
        assert!(reset(dir, false).unwrap().is_none());
        assert!(!path(dir).exists() && !backup_path(dir).exists());
        // With launch options to reset, both are of that moment.
        assert!(reset(dir, true).unwrap().unwrap().values().all(|value| value == DEFAULT));
        restore_settings_backup(dir).unwrap();
        assert!(load(dir).unwrap().is_empty());
    }

    #[test]
    fn a_second_reset_leaves_the_players_own_settings_in_the_backup() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let own = "; mine\r\n[picture]\r\nhdr = on\r\n";
        atomic_write(&path(dir), own.as_bytes()).unwrap();
        assert!(reset(dir, false).unwrap().is_some());
        let after = fs::read(path(dir)).unwrap();
        for _ in 0..2 {
            assert!(reset(dir, false).unwrap().is_none());
            assert_eq!(fs::read_to_string(backup_path(dir)).unwrap(), own);
            assert_eq!(fs::read(path(dir)).unwrap(), after);
        }
        restore_settings_backup(dir).unwrap();
        assert_eq!(fs::read_to_string(path(dir)).unwrap(), own);
    }

    #[test]
    fn a_reset_after_one_that_turned_the_steady_light_off_leaves_the_backup() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        for own in [
            "; mine\r\n[picture]\r\nhdr = on\r\nsteady_indirect_light = on\r\n",
            "\u{feff}[picture]\nsteady_indirect_light = on ; as on the console\n",
            "[untested]\r\nalpha_transmission = ultra\r\n\r\n[picture]\r\nsteady_indirect_light = on",
            "steady_indirect_light = on\r\n",
        ] {
            atomic_write(&path(dir), own.as_bytes()).unwrap();
            // The launcher's own switch is on with it, so both are reset, and saving the switch writes its line.
            assert!(reset(dir, true).unwrap().is_some());
            keep_steady_light(dir, false).unwrap();
            let after = fs::read(path(dir)).unwrap();
            for _ in 0..2 {
                assert!(reset(dir, false).unwrap().is_none(), "{own}");
                assert_eq!(fs::read_to_string(backup_path(dir)).unwrap(), own);
                assert_eq!(fs::read(path(dir)).unwrap(), after);
            }
            // Turned on since, it is a choice as any other.
            keep_steady_light(dir, true).unwrap();
            let chosen = fs::read(path(dir)).unwrap();
            assert!(reset(dir, false).unwrap().is_some());
            assert_eq!(fs::read(backup_path(dir)).unwrap(), chosen);
        }
    }

    #[test]
    fn failed_restore_keeps_the_backup() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        atomic_write(&backup_path(dir), b"original").unwrap();
        fs::create_dir(path(dir)).unwrap();
        assert!(restore_settings_backup(dir).is_err());
        assert_eq!(fs::read(backup_path(dir)).unwrap(), b"original");
    }

    #[test]
    fn upscaler_mode_native_loads_by_text_and_number() {
        for line in ["upscaler_mode = native\r\n", "upscaler_mode = 1.0\r\n"] {
            let temp = tempfile::tempdir().unwrap();
            let text = format!("[picture]\r\n{line}");
            atomic_write(&path(temp.path()), text.as_bytes()).unwrap();
            assert_eq!(load(temp.path()).unwrap()["upscaler_mode"], "native", "{line}");
        }
    }

    #[test]
    fn depth_of_field_keeps_its_old_words_and_takes_cutscenes() {
        let temp = tempfile::tempdir().unwrap();
        for word in ["off", "cutscenes", "on"] {
            save(temp.path(), &Values::from([("depth_of_field".into(), word.into())])).unwrap();
            assert_eq!(load(temp.path()).unwrap()["depth_of_field"], word);
        }
        let def = definitions().into_iter().find(|def| def.key == "depth_of_field").unwrap();
        assert_eq!(def.choices, ["off", "cutscenes", "on"]);
    }

    #[test]
    fn a_custom_render_scale_is_saved_and_nothing_else_is() {
        let temp = tempfile::tempdir().unwrap();
        for scale in ["0.33", "0.75", "0.99"] {
            save(temp.path(), &Values::from([("upscaler_mode".into(), scale.into())])).unwrap();
            assert_eq!(load(temp.path()).unwrap()["upscaler_mode"], scale);
        }
        for bad in ["0.32", "1.01", "75", "75%", "NaN", "inf"] {
            assert!(!valid_choice("upscaler_mode", bad), "{bad}");
        }
        assert!(!valid_choice("draw_scale", "0.75"));
    }

    #[test]
    fn every_upscaler_mode_is_saved_and_stays_through_other_changes() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let def = SETTINGS.iter().find(|def| def.key == "upscaler_mode").unwrap();
        assert!(def.choices.iter().any(|choice| choice.text == "native"));
        for mode in def.choices.iter().map(|choice| choice.text) {
            atomic_write(&path(dir), b"[picture]\r\nupscaler = dlss\r\nupscaler_mode = quality ; mine\r\n").unwrap();
            save(dir, &Values::from([("upscaler_mode".into(), mode.into())])).unwrap();
            assert_eq!(load(dir).unwrap()["upscaler_mode"], mode);
            // As the game's menu writes it, and the launcher then changes something else.
            atomic_write(&path(dir), format!("[picture]\nupscaler_mode = {mode}\n").as_bytes()).unwrap();
            save(dir, &Values::from([("reflex".into(), "on".into())])).unwrap();
            save(dir, &Values::new()).unwrap();
            assert_eq!(load(dir).unwrap()["upscaler_mode"], mode);
            // A console's preset has its own mode, and the backup brings the player's again.
            for (console, own) in [("series-s", "balanced"), ("series-x", "quality")] {
                assert_eq!(apply_console_preset(dir, console).unwrap()["upscaler_mode"], own);
                assert_eq!(restore_settings_backup(dir).unwrap()["upscaler_mode"], mode);
            }
        }
    }

    #[test]
    fn round_trip_preserves_comments_sections_and_f10_edits() {
        let temp = tempfile::tempdir().unwrap();
        let original = concat!(
            "\u{feff}; header\r\n[picture]\r\n",
            "frame_rate = 40 ; cap\r\n",
            "frame_rate = 60 # active\r\n",
            "resolution = 1280x720 ; launch only\r\n",
            "taa = default ; existing note\r\n",
            "upscaler_mode = 0.5\r\n",
            "newer_key = setting\r\n",
            "[untested]\r\n",
            "water_quality = high\r\n",
        );
        atomic_write(&path(temp.path()), original.as_bytes()).unwrap();
        assert_eq!(load(temp.path()).unwrap()["upscaler_mode"], "performance");
        let edits = Values::from([
            ("frame_rate".into(), "30".into()),
            ("motion_blur".into(), "off".into()),
            ("vehicle_hd_count".into(), "4".into()),
        ]);
        let loaded = save(temp.path(), &edits).unwrap();
        let updated = fs::read_to_string(path(temp.path())).unwrap();
        assert!(updated.starts_with("\u{feff}; header\r\n[picture]"));
        for comment in ["; cap", "# active", "; launch only", "; existing note"] {
            assert!(updated.contains(comment));
        }
        assert!(updated.contains("newer_key = setting"));
        assert_eq!(loaded["water_quality"], "high");
        assert_eq!(loaded["frame_rate"], "30");
        assert_eq!(loaded, load(temp.path()).unwrap());
        // The Resolution chosen in the game counts while the launcher's is on Auto ([`chosen_resolution`]).
        assert!(updated.contains("resolution = 1280x720 ; launch only\r\n"));
        assert!(!updated.contains(" = default"));
        assert_eq!(rewrite(&updated, &edits).unwrap(), updated);
    }

    const OUTPUT: &str = "{0.0.0.00000000}.{5e7f0000-0000-4000-8000-000000000001}";

    /// The side that v1.0.0 kept is shown and shared as the corner it named, until there is a line of the corner's own.
    #[test]
    fn a_side_from_before_is_a_corner() {
        let corner = |text: &str| parse(text).get("panel_corner").cloned();
        assert_eq!(corner("[picture]\npanel_side = right\n").as_deref(), Some("top-right"));
        assert_eq!(corner("panel_side = Left").as_deref(), Some("top-left"));
        assert_eq!([corner("panel_side = default"), corner("panel_side = up"), corner("")], [None, None, None]);
        for text in ["panel_side = right\npanel_corner = bottom-left", "panel_corner = bottom-left\npanel_side = right"] {
            assert_eq!(corner(text).as_deref(), Some("bottom-left"));
        }
        assert_eq!(corner("panel_corner = default\npanel_side = right"), None);
        assert!(file_settings().all(|def| def.key != "panel_side"), "one row for it");
        // A choice or a reset leaves nothing of the old line; another row's change leaves it alone.
        let old = "[picture]\npanel_side = right\n";
        let to = |key: &str, value: &str| rewrite(old, &Values::from([(key.into(), value.into())])).unwrap();
        assert_eq!(parse(&to("panel_corner", "bottom-right"))["panel_corner"], "bottom-right");
        assert!(!to("panel_corner", "bottom-right").contains("panel_side"));
        assert!(!to("panel_corner", DEFAULT).contains("panel"));
        assert!(to("panel_scale", "125%").contains("panel_side = right"));
    }

    #[test]
    fn the_sound_page_round_trips_and_stays_out_of_presets_and_exports() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let edits: Values = [
            ("audio_device", OUTPUT),
            ("audio_device_name", "Speakers (USB Audio)"),
            ("audio_volume", "45%"),
            ("audio_mute_background", "on"),
            ("audio_speakers", "5.1"),
            ("audio_latency", "safe"),
            ("audio_cores", "primary"),
            ("audio_realtime", "on"),
        ]
        .map(|(key, value)| (key.into(), value.into()))
        .into();
        assert_eq!(save(dir, &edits).unwrap(), edits);
        assert_eq!(load(dir).unwrap(), edits);
        let text = fs::read_to_string(path(dir)).unwrap();
        assert!(text.contains(&format!("audio_device = {OUTPUT}\r\n")) && text.contains("audio_volume = 45%\r\n"), "{text}");
        // What the game's menu writes when it goes back to Windows' own.
        assert!(parse("audio_device = default\naudio_device_name = \naudio_volume = 100\n").iter().eq([(&"audio_volume".to_owned(), &"100%".to_owned())]));
        // A preset is about the picture.
        apply_console_preset(dir, "series-s").unwrap();
        apply_ps5_pro_preset_for(dir, None).unwrap();
        let after = load(dir).unwrap();
        assert!(edits.iter().all(|(key, value)| after.get(key) == Some(value)), "{after:?}");
        // Each back to its default leaves no line.
        let back = edits.keys().map(|key| (key.clone(), DEFAULT.into())).collect();
        save(dir, &back).unwrap();
        assert!(!fs::read_to_string(path(dir)).unwrap().contains("audio_"));
        // The output is this PC's.
        assert!(shareable_keys().any(|key| key == "audio_volume"));
        assert!(!shareable_keys().any(|key| key.starts_with("audio_device")));
        let shown = definitions();
        assert_eq!(shown.iter().filter(|def| def.key.starts_with("audio_")).count(), 7);
        assert!(shown.iter().all(|def| !def.label.is_empty()));
    }

    #[test]
    fn the_overlays_mode_and_keys_round_trip_and_presets_leave_them() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        // As the game writes it when the overlay's key is pressed.
        let text = "[picture]\noverlay_mode = simple\noverlay_key = f8\nfirst_person_key = off\n";
        fs::create_dir_all(path(dir).parent().unwrap()).unwrap();
        fs::write(path(dir), text).unwrap();
        let own = load(dir).unwrap();
        assert_eq!([&own["overlay_mode"], &own["overlay_key"], &own["first_person_key"]], ["simple", "f8", "off"]);
        apply_console_preset(dir, "series-x").unwrap();
        apply_ps5_pro_preset_for(dir, None).unwrap();
        let after = load(dir).unwrap();
        assert!(own.iter().all(|(key, value)| after.get(key) == Some(value)), "{after:?}");
        // What Performance Overlay writes when it is switched: the mode follows it again.
        let after = save(dir, &Values::from([("overlay_mode".into(), DEFAULT.into())])).unwrap();
        assert!(!after.contains_key("overlay_mode") && after["overlay_key"] == "f8");
        for key in ["overlay_mode", "overlay_key", "first_person_key"] {
            assert!(shareable_keys().any(|of| of == key) && definitions().iter().any(|def| def.key == key && !def.advanced), "{key}");
        }
        assert!(!valid_choice("overlay_key", "f10") && !valid_choice("overlay_mode", "huge"));
    }

    #[test]
    fn the_overlays_choices_are_the_native_versions() {
        let source = include_str!("../../../native/crates/larp-game/src/settings.rs");
        let texts = |rows: &str| rows.split("c(\"").skip(1).map(|c| c.split_once('"').unwrap().0.to_owned()).collect::<Vec<_>>();
        for def in overlay() {
            let row = source.split_once(&format!("key: \"{}\",", def.key)).unwrap().1.split_once("when:").unwrap().0;
            assert!(row.contains(&format!("label: \"{}\",", def.label)), "{}", def.key);
            let list = ["OVERLAY_MODES", "OVERLAY_KEYS"].into_iter().find(|name| row.contains(name));
            let theirs = list.map_or(row, |name| source.split_once(&format!("const {name}: &[Choice] = &[")).unwrap().1.split_once("];").unwrap().0);
            assert_eq!(def.choices.iter().map(|c| c.text).collect::<Vec<_>>(), texts(theirs), "{}", def.key);
        }
    }

    #[test]
    fn an_output_is_a_name_of_windows_and_nothing_that_breaks_the_file() {
        for bad in ["Speakers", "{a} ; b", "{a}\r\nupscaler = off", "{a b}", ""] {
            assert!(!valid_choice("audio_device", bad), "{bad}");
            assert!(rewrite("", &Values::from([("audio_device".into(), bad.into())])).is_err(), "{bad}");
        }
        assert!(valid_choice("audio_device", OUTPUT) && valid_choice("audio_device", DEFAULT));
        assert!(!valid_choice("audio_device_name", "a # b") && !valid_choice("audio_device_name", "a\nb"));
        assert!(valid_choice("audio_device_name", &output_name(" Desk; #2\n")));
        assert!(!valid_choice("audio_volume", "101%") && !valid_choice("audio_speakers", "9.1"));
    }

    #[test]
    fn the_menus_key_is_the_native_versions_and_never_off() {
        let source = include_str!("../../../native/crates/larp-game/src/settings.rs");
        let def = menu_key();
        let row = source.split_once("key: \"menu_key\",").unwrap().1.split_once("env:").unwrap().0;
        assert!(row.contains(&format!("label: \"{}\",", def.label)) && row.contains("choices: MENU_KEYS,"));
        assert!(source.contains("Target::MenuKey => Some(\"f10\"),"));
        let theirs = source.split_once("const MENU_KEYS: &[Choice] = &[").unwrap().1.split_once("];").unwrap().0;
        let theirs: Vec<_> = theirs.split("c(\"").skip(1).map(|c| c.split_once('"').unwrap().0).collect();
        assert_eq!(def.choices.iter().map(|c| c.text).collect::<Vec<_>>(), theirs);
        assert!(valid_choice(def.key, "f1") && !valid_choice(def.key, "off") && !valid_choice(def.key, "f11"));
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        save(dir, &Values::from([(def.key.into(), "f1".into())])).unwrap();
        apply_console_preset(dir, "series-x").unwrap();
        assert_eq!(load(dir).unwrap()[def.key], "f1");
    }

    /// The native version's own table, from its source: the same keys with the same values.
    #[test]
    fn the_sound_pages_choices_are_the_native_versions() {
        let source = include_str!("../../../native/crates/larp-game/src/settings.rs");
        for def in sound().iter().filter(|def| def.free.is_none()) {
            let from = source.split_once(&format!("\"{}\",", def.key)).unwrap_or_else(|| panic!("{}", def.key)).1;
            let row = from.split_once("Some(\"LARP_AUDIO_").unwrap().0;
            let texts = |rows: &str| rows.split("c(\"").skip(1).map(|c| c.split_once('"').unwrap().0.to_owned()).collect::<Vec<_>>();
            let theirs = match (row.contains("SWITCH"), row.contains("VOLUMES")) {
                (true, _) => vec!["off".into(), "on".into()],
                (_, true) => texts(source.split_once("const VOLUMES: &[Choice] = &[").unwrap().1.split_once("];").unwrap().0),
                _ => texts(row),
            };
            assert_eq!(def.choices.iter().map(|c| c.text).collect::<Vec<_>>(), theirs, "{}", def.key);
        }
    }

    /// The keys are those of a player's log; the values are examples.
    const FROM_VODKA: &str = concat!(
        "\u{feff}; mine\r\n[picture]\r\nfullscreen = off\r\nmfg_unlocker = on\r\ngraphics = high\r\n",
        "panel_position = top-left\r\noverlay_opacity = 40%\r\nraw_reflections = on ; sharper\r\nkey_icons = xbox\r\n",
        "ds_triggers = on\r\nno_vignette = on\r\nfg_dilated = on\r\nfg_jittered = off\r\nmenu_background = 1\r\n",
        "menu_color = pink\r\ncontroller_speaker = both\r\ncontroller_vibration_strength = 7\r\ndlss_rr = on\r\n",
        "color_filter = 25%\r\nnewer_key = 1\r\nbind_a = pad:b\r\nhdr = on\r\n",
    );

    fn keys(text: &str) -> Vec<&str> {
        text.trim_start_matches('\u{feff}').lines().filter_map(entry).map(|(key, _)| key).collect()
    }

    #[test]
    fn a_reset_takes_out_what_older_programs_left() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        atomic_write(&path(dir), FROM_VODKA.as_bytes()).unwrap();
        // Any other change leaves their lines alone.
        save(dir, &Values::from([("motion_blur".into(), "off".into())])).unwrap();
        let text = read_optional(&path(dir)).unwrap();
        assert!(keys(FROM_VODKA).iter().all(|key| keys(&text).contains(key)), "{text}");
        // One row back to its default: the dead lines go, what still counts elsewhere stays.
        save(dir, &Values::from([("motion_blur".into(), DEFAULT.into())])).unwrap();
        let text = read_optional(&path(dir)).unwrap();
        let left = ["fullscreen", "overlay_opacity", "no_vignette", "dlss_rr", "color_filter", "newer_key", "bind_a", "hdr"];
        assert_eq!(keys(&text), left);
        assert!(text.starts_with("\u{feff}; mine\r\n[picture]\r\n") && text.contains("; sharper\r\n"), "{text}");
    }

    #[test]
    fn a_setting_that_is_reset_does_not_come_back_by_its_old_name() {
        for (theirs, ours) in LEGACY_ALIASES {
            // (The file may have both, or theirs alone.)
            for own in ["", "\n[untested]\nX = off\n"] {
                let text = format!("[picture]\n{theirs} = on ; why\nhdr = on\n{}", own.replace('X', ours));
                let after = rewrite(&text, &Values::from([((*ours).into(), DEFAULT.into())])).unwrap();
                assert_eq!(keys(&after), ["hdr"], "{theirs}: {after}");
                assert!(after.contains("; why"), "{after}");
            }
        }
        // A new choice takes its place as well, and a preset's does.
        let rr = Values::from([("ray_reconstruction".into(), "off".into())]);
        assert_eq!(keys(&rewrite("dlss_rr = on\n", &rr).unwrap()), ["ray_reconstruction"]);
        let after = rewrite(FROM_VODKA, &console_values("series-x")).unwrap();
        assert!(!keys(&after).contains(&"dlss_rr") && keys(&after).contains(&"controller_speaker"), "{after}");
    }

    #[test]
    fn no_setting_of_ours_is_an_old_key() {
        for def in file_settings() {
            assert!(!is_legacy_dead(def.key) && !LEGACY_ALIASES.iter().any(|(theirs, _)| *theirs == def.key), "{}", def.key);
        }
        for (theirs, ours) in LEGACY_ALIASES {
            assert!(!is_legacy_dead(theirs) && file_settings().any(|def| def.key == *ours), "{theirs}");
        }
        // Nor one that only the native version has.
        let native = include_str!("../../../native/crates/larp-game/src/settings.rs");
        for key in LEGACY_DEAD.iter().chain(LEGACY_ALIASES.iter().map(|(theirs, _)| theirs)) {
            assert!(!native.contains(&format!("key: \"{key}\"")) && !native.contains(&format!("\n        \"{key}\",")), "{key}");
        }
    }

    #[test]
    fn removing_a_default_override_does_not_reactivate_a_duplicate() {
        let text = "taa = 1\ntaa = default\n";
        let cleaned = rewrite(text, &Values::new()).unwrap();
        assert!(parse(&cleaned).is_empty());
    }

    #[test]
    fn screen_effect_toggles_round_trip_through_settings_ini() {
        let temp = tempfile::tempdir().unwrap();
        let edits = Values::from([
            ("depth_of_field".into(), "off".into()),
            ("vignette".into(), "off".into()),
            ("aim_vignette".into(), "off".into()),
            ("dark_edges".into(), "off".into()),
            ("heat_haze".into(), "off".into()),
        ]);
        let loaded = save(temp.path(), &edits).unwrap();
        for key in ["depth_of_field", "vignette", "aim_vignette", "dark_edges", "heat_haze"] {
            assert_eq!(loaded.get(key).map(String::as_str), Some("off"), "{key}");
        }
        assert!(rewrite("", &Values::from([("resolution".into(), "1920x1080".into())])).is_err());
    }

    #[test]
    fn each_hdr_mode_is_kept_in_settings_ini_under_its_word() {
        for mode in ["on", "renodx"] {
            let temp = tempfile::tempdir().unwrap();
            let loaded = save(temp.path(), &Values::from([("hdr".into(), mode.into())])).unwrap();
            assert_eq!(loaded.get("hdr").map(String::as_str), Some(mode));
            let text = std::fs::read_to_string(path(temp.path())).unwrap();
            assert!(text.lines().any(|l| l.trim() == format!("hdr = {mode}")), "{text}");
        }
        // What a player may have written there by hand.
        for (written, mode) in [("hdr10", "on"), ("1", "on"), ("true", "on"), ("RenoDX", "renodx"), ("2", "renodx"), ("0", "off")] {
            let read = parse(&format!("[picture]\nhdr = {written}\n"));
            assert_eq!(read.get("hdr").map(String::as_str), Some(mode), "{written}");
        }
        assert!(rewrite("", &Values::from([("hdr".into(), "3".into())])).is_err());
    }

    #[test]
    fn every_native_f10_setting_is_registered_with_no_duplicates() {
        let mut seen = HashSet::new();
        for def in file_settings() {
            assert!(seen.insert(def.key), "duplicate setting key in file_settings(): {}", def.key);
        }
        let native = include_str!("../../../native/crates/larp-game/src/settings.rs");
        let table = native
            .split_once("pub const SETTINGS: &[Setting] = &[")
            .unwrap()
            .1
            .split_once("#[cfg(test)]")
            .unwrap()
            .0;
        let mut checked = 0;
        for line in table.lines() {
            let trimmed = line.trim();
            let key = if let Some(rest) = trimmed.strip_prefix("key: \"") {
                rest.split_once('"').map(|(k, _)| k)
            } else if let Some(rest) = trimmed.strip_prefix("untested(\"") {
                rest.split_once('"').map(|(k, _)| k)
            } else if let Some(rest) = trimmed.strip_prefix("ours(\"") {
                rest.split_once('"').map(|(k, _)| k)
            } else if trimmed == "ours(" {
                None
            } else {
                None
            };
            if let Some(key) = key {
                if key == "resolution" {
                    continue; // at_launch
                }
                assert!(seen.contains(key), "native setting missing from launcher file_settings(): {key}");
                checked += 1;
            }
        }
        // Also catch multi-line `ours(\n    "key",` calls.
        let mut lines = table.lines().peekable();
        while let Some(line) = lines.next() {
            if line.trim() == "ours("
                && let Some(next) = lines.next()
                && let Some(rest) = next.trim().strip_prefix('"')
                && let Some((key, _)) = rest.split_once('"')
            {
                assert!(seen.contains(key), "native ours() setting missing from launcher file_settings(): {key}");
                checked += 1;
            }
        }
        assert!(checked >= 180, "expected >= 180 native keys checked, got {checked}");
        assert!(seen.contains("f10_style"));
        assert!(valid_choice("f10_style", "tequila") && valid_choice("f10_style", "game"));
        assert!(!valid_choice("f10_style", "invalid"));
    }

    /// An old settings.ini key absent from Native must not be offered as a control.
    #[test]
    fn settings_missing_in_natives_table_are_hidden() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let shown = definitions();
        let Ok(native) = fs::read_to_string(repo.join("native/crates/larp-game/src/settings.rs")) else { return };
        let reno4 = fs::read_to_string(repo.join("crates/larp-game/src/reno4_rows.rs")).unwrap_or_default();
        for def in SETTINGS {
            let key = format!("\"{}\"", def.key);
            let there = native.contains(&key) || (native.contains("reno4_rows.rs") && reno4.contains(&key));
            assert!(there || !shown.iter().any(|row| row.key == def.key), "{}", def.key);
        }
    }

    #[test]
    fn the_fsr_version_is_offered_and_kept_as_written() {
        let def = definitions().into_iter().find(|def| def.key == "fsr_version").unwrap();
        assert_eq!((def.choices, def.default_detail, def.launch_only), (vec!["auto", "3.1"], Some("auto"), false));
        let temp = tempfile::tempdir().unwrap();
        let edits = Values::from([("fsr_version".into(), "3.1".into())]);
        assert_eq!(save(temp.path(), &edits).unwrap(), edits);
        assert_eq!(load(temp.path()).unwrap(), edits);
        assert!(!valid_choice("fsr_version", "9"));
    }

    #[test]
    fn newly_added_native_settings_round_trip() {
        let temp = tempfile::tempdir().unwrap();
        let edits: Values = [
            ("f10_style", "game"),
            ("supersampling", "1.5"),
            ("aspect_ratio", "21:9"),
            ("dlss_preset", "m"),
            ("fsr4_int8", "on"),
            ("nr_passes", "3"),
            ("nr_color_tone", "75%"),
            ("distant_rt_shadows", "off"),
            ("shadow_lift", "20%"),
            ("light_estimate", "0.5"),
            ("neutral_probe", "on"),
            ("reflection_estimate", "on"),
            ("fog_cap", "no cap"),
            ("mirror_light", "2"),
            ("hdr_brightness_multiplier", "1.25x"),
            ("hdr_peak_nits", "1000"),
            ("color_temperature", "-25%"),
            ("darkening_strength", "50%"),
            ("screen_overlay", "off"),
            ("lens_flare", "off"),
            ("weather", "rain"),
            ("mip_bias", "auto-soft"),
            ("hud_placement", "screen edges"),
            ("hud_scale", "125%"),
            ("panel_corner", "bottom-right"),
            ("pad_first_person", "stick_clicks"),
            ("camera_notice", "off"),
            ("leave_out", "left out"),
            ("nvapi_cvv", "on"),
            ("pace", "auto"),
            ("skip_intro", "all"),
            ("skip_start", "on"),
            ("dark_title", "on"),
            ("keep_awake", "off"),
            ("pause_idle", "5 min"),
            ("record_side", "off"),
            ("screenshot_folder", "pictures"),
            ("photo_mode", "on"),
            ("dsp_gain", "150%"),
            ("stretch", "on"),
            ("pause_bars", "off"),
            ("cutscene_bars", "off"),
            ("cutscene_gate", "on"),
            ("preload_workers", "8"),
            ("adapter", "2"),
            ("vipt", "on"),
            ("vipt_profile", "high"),
            ("vipt_split", "on"),
            ("rr_preset", "e"),
            ("exposure", "+0.5"),
            ("hw_rt_host", "card"),
            ("hw_rt_positions", "on"),
            ("hw_rt_compact", "title"),
            ("water_light", "off"),
        ]
        .map(|(k, v)| (k.into(), v.into()))
        .into();
        let saved = save(temp.path(), &edits).unwrap();
        assert_eq!(saved, edits);
        assert_eq!(load(temp.path()).unwrap(), edits);
        // Presets leave f10_style and other non-quality settings intact.
        apply_console_preset(temp.path(), "series-x").unwrap();
        let after = load(temp.path()).unwrap();
        assert_eq!(after.get("f10_style").map(String::as_str), Some("game"));
        // VIPT goes off with the other light, its profile stays the player's.
        assert_eq!(["vipt", "vipt_profile", "vipt_split"].map(|key| after[key].as_str()), ["off", "high", "on"]);
    }
}
