//! VK v0.8.1 (94ca6b8), GPL-3.0-or-later. Tequila does not ship the
//! shared advisor crate, so keep its MiB cost model and coefficients here.
use crate::{Config, hardware::Hardware, settings::Values};

const VRAM_MODEL: &str = r#"{
  "reserve_percent": 12, "reserve_min": 960, "reserve_max": 1600,
  "split": 10240,
  "series_s": [5650, 6150], "series_x": [6100, 7200],
  "pro": [950, 1100], "amd": [260, 120],
  "texture_one": [150, 320], "texture_two": [250, 560],
  "output_pixels": 2073600, "internal_pixels": 921600,
  "output_rate": 105, "output_min": -120, "output_max": 2000,
  "internal_rate": 260, "internal_min": -180, "internal_max": 3000,
  "scales": {
    "ultra performance": [1, 3], "performance": [1, 2], "balanced": [58, 100],
    "quality": [2, 3], "ultra quality": [77, 100], "native": [1, 1]
  },
  "rr": [310, 490], "int8_discount": 30, "feature_rate": 45,
  "fg": [290, 340, 390], "alternate_generator": 45,
  "neural_base": 260, "neural_rate": 160,
  "warp": 310, "warp_with_fg": 90, "warp_rate": 25,
  "stream_divisor": 2, "stream_cap_mib": 3600,
  "stream_wine_divisor": 3, "stream_wine_cap_mib": 3000,
  "stream_x": 6236, "stream_s": 3977,
  "stream_percent": 30, "stream_min": -500, "stream_max": 1200,
  "kept_divisor": 24, "kept_min": 128, "kept_max": 512, "kept_percent": 85
}"#;

/// `in_file`: the Resolution chosen in the game's menu (`settings::chosen_resolution`), which `values` leaves out.
pub(crate) fn estimate(hw: &Hardware, config: &Config, values: &Values, in_file: Option<&str>) -> i64 {
    let opt = &config.launch;
    let display = crate::hardware::launch_display(opt, hw.display_width.zip(hw.display_height), &hw.monitors);
    let output = crate::hardware::output_size(opt, display, in_file);
    let mut s = Settings::from_choices(&opt.console, &output, |key| {
        values.get(key).cloned().unwrap_or_else(|| "default".into())
    });
    s.native_renderer = opt.engine == "native";
    s.dlss_int8.clone_from(&opt.dlss_int8);
    s.stream_budget = opt.stream_budget.unwrap_or_default();
    s.card_budget = opt.card_budget.unwrap_or_default();
    s.kept_mips_mb = opt.kept_mips_mb.unwrap_or_default();
    let adapter = Adapter {
        dedicated_bytes: hw.vram_bytes.unwrap_or_default() as u64,
        nvidia: hw.vendor_id == Some(0x10de),
        amd: hw.vendor_id == Some(0x1002),
        nvidia_wine: false,
    };
    let budget = model().budget(
        (adapter.dedicated_bytes >> 20) as i64,
        (hw.vram_budget_bytes.unwrap_or_default() >> 20) as i64,
        s.card_budget,
    );
    model().costs(&s, budget, adapter).total()
}

use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
struct Model {
    reserve_percent: i64,
    reserve_min: i64,
    reserve_max: i64,
    split: i64,
    series_s: [i64; 2],
    series_x: [i64; 2],
    pro: [i64; 2],
    amd: [i64; 2],
    texture_one: [i64; 2],
    texture_two: [i64; 2],
    output_pixels: f64,
    internal_pixels: f64,
    output_rate: f64,
    output_min: i64,
    output_max: i64,
    internal_rate: f64,
    internal_min: i64,
    internal_max: i64,
    scales: BTreeMap<String, [f64; 2]>,
    rr: [i64; 2],
    int8_discount: i64,
    feature_rate: f64,
    fg: [i64; 3],
    alternate_generator: i64,
    neural_base: i64,
    neural_rate: f64,
    warp: i64,
    warp_with_fg: i64,
    warp_rate: f64,
    stream_divisor: i64,
    stream_cap_mib: i64,
    stream_wine_divisor: i64,
    stream_wine_cap_mib: i64,
    stream_x: i64,
    stream_s: i64,
    stream_percent: f64,
    stream_min: i64,
    stream_max: i64,
    kept_divisor: i64,
    kept_min: i64,
    kept_max: i64,
    kept_percent: f64,
}

fn model() -> &'static Model {
    static MODEL: OnceLock<Model> = OnceLock::new();
    MODEL.get_or_init(|| serde_json::from_str(VRAM_MODEL).expect("embedded VRAM model"))
}

#[derive(Clone, Debug, Default)]
struct Settings {
    native_renderer: bool,
    console: String,
    resolution: String,
    dlss_int8: String,
    stream_budget: u64,
    card_budget: u64,
    kept_mips_mb: u64,
    upscaler: String,
    upscaler_mode: String,
    scaling_mode: String,
    ray_reconstruction: String,
    frame_generation: String,
    frame_generator: String,
    texture_detail: String,
    frame_warp: String,
    neural_rendering: String,
    neural_rendering_scale: String,
    pro_detail: bool,
}

impl Settings {
    fn from_choices(console: &str, output: &str, mut get: impl FnMut(&str) -> String) -> Self {
        let bvh = get("bvh_quality");
        let vehicles = get("vehicle_max_texture_quality");
        Self {
            console: console.into(),
            resolution: output.into(),
            upscaler: get("upscaler"),
            upscaler_mode: get("upscaler_mode"),
            scaling_mode: get("scaling_mode"),
            ray_reconstruction: get("ray_reconstruction"),
            frame_generation: get("frame_generation"),
            frame_generator: get("frame_generator"),
            texture_detail: get("texture_detail"),
            frame_warp: get("frame_warp"),
            neural_rendering: get("neural_rendering"),
            neural_rendering_scale: get("neural_rendering_scale"),
            pro_detail: console == "series-x" && bvh == "ultra" && vehicles == "ultra",
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Adapter {
    dedicated_bytes: u64,
    nvidia: bool,
    amd: bool,
    nvidia_wine: bool,
}

#[derive(Debug, Default)]
struct Costs {
    base: i64,
    pro: i64,
    output: i64,
    internal: i64,
    rr: i64,
    neural: i64,
    fg: i64,
    warp: i64,
}

impl Costs {
    fn total(&self) -> i64 {
        self.base
            + self.pro
            + self.output
            + self.internal
            + self.rr
            + self.neural
            + self.fg
            + self.warp
    }
}

impl Model {
    fn budget(&self, dedicated: i64, observed: i64, cap: u64) -> i64 {
        let reserve =
            (dedicated * self.reserve_percent / 100).clamp(self.reserve_min, self.reserve_max);
        let available = if observed > 0 {
            observed
        } else {
            (dedicated - reserve).max(0)
        };
        if cap > 0 {
            available.min(cap as i64)
        } else {
            available
        }
    }

    // Match pager::auto_category_target at 64 KiB precision. The advisor can
    // still use an observed budget when the physical size is unavailable.
    fn auto_stream_mib(&self, budget: i64, adapter: Adapter, x: bool) -> f64 {
        let physical = if adapter.dedicated_bytes == 0 {
            budget as f64
        } else {
            adapter.dedicated_bytes as f64 / 1048576.0
        };
        let available = physical.min(budget as f64);
        if available <= 0.0 || (!adapter.nvidia_wine && physical >= self.split as f64) {
            return (if x { self.stream_x } else { self.stream_s }) as f64;
        }
        let (divisor, cap) = if adapter.nvidia_wine {
            (self.stream_wine_divisor, self.stream_wine_cap_mib)
        } else {
            (self.stream_divisor, self.stream_cap_mib)
        };
        ((available * 16.0 / divisor as f64).floor() / 16.0).min(cap as f64)
    }

    fn costs(&self, s: &Settings, budget: i64, adapter: Adapter) -> Costs {
        let Adapter { nvidia, amd, .. } = adapter;
        let tier = usize::from(budget >= self.split);
        let x = s.console == "series-x";
        let enabled = s.upscaler != "off";
        let dlss = nvidia && matches!(s.upscaler.as_str(), "default" | "dlss");
        let own_aa = s.native_renderer && (matches!(s.upscaler.as_str(), "fsr" | "anr") || (amd && s.upscaler == "default"));
        // Match the renderer and the launcher's allowsNative without
        // changing the saved settings used to identify observations.
        let native_allowed = s.console != "series-s"
            || ((dlss || own_aa)
                && matches!(
                    s.resolution.as_str(),
                    "1280x720"
                        | "1280x800"
                        | "1664x936"
                        | "1680x1050"
                        | "1920x1080"
                        | "1920x1200"
                        | "2560x1440"
                ));
        let scale = if enabled {
            let mode = if s.upscaler_mode == "native" && !native_allowed {
                "quality"
            } else {
                &s.upscaler_mode
            };
            // (A render scale of the launcher's slider is a number.)
            self.scales.get(mode).copied().or_else(|| crate::settings::custom_scale(mode).map(|scale| [scale, 1.0]))
        } else {
            s.scaling_mode.split_once('/').and_then(|(a, b)| {
                let a = a.parse::<f64>().ok()?;
                let b = b.parse::<f64>().ok()?;
                (a > 0.0 && b >= a).then_some([a, b])
            })
        };
        let [a, b] = scale.unwrap_or(self.scales[if x { "performance" } else { "quality" }]);
        let scale = a / b;
        let pixels = s
            .resolution
            .split_once('x')
            .and_then(|(w, h)| {
                Some(f64::from(w.parse::<u16>().ok()?) * f64::from(h.parse::<u16>().ok()?))
            })
            .filter(|&n| n > 0.0)
            .unwrap_or(self.output_pixels);
        let out = pixels / 1e6;
        let delta = out - self.output_pixels / 1e6;
        let output =
            ((delta * self.output_rate).round() as i64).clamp(self.output_min, self.output_max);
        let internal = (((out * scale * scale - self.internal_pixels / 1e6) * self.internal_rate)
            .round() as i64)
            .clamp(self.internal_min, self.internal_max);
        let mut base = if x {
            self.series_x[tier]
        } else {
            self.series_s[tier]
        };
        base += output.min(0) + internal.min(0);
        if amd {
            base += self.amd[tier];
        }
        base -= match s.texture_detail.as_str() {
            "1 level down" => self.texture_one[tier],
            "2 levels down" => self.texture_two[tier],
            _ => 0,
        };
        if s.stream_budget > 0 {
            let auto = self.auto_stream_mib(budget, adapter, x);
            base += (((s.stream_budget as f64 - auto) * self.stream_percent / 100.0).round()
                as i64)
                .clamp(self.stream_min, self.stream_max);
        }
        if s.kept_mips_mb > 0 {
            let auto = (budget / self.kept_divisor).clamp(self.kept_min, self.kept_max);
            base +=
                ((s.kept_mips_mb as f64 - auto as f64) * self.kept_percent / 100.0).round() as i64;
        }
        let mut c = Costs {
            base,
            pro: if s.pro_detail { self.pro[tier] } else { 0 },
            output: output.max(0),
            internal: internal.max(0),
            ..Costs::default()
        };
        let extra = (delta * self.feature_rate).round().max(0.0) as i64;
        if dlss && matches!(s.ray_reconstruction.as_str(), "on" | crate::settings::RR_FORCE) {
            c.rr = self.rr[tier] + extra
                - if s.dlss_int8 != "off" {
                    self.int8_discount
                } else {
                    0
                };
        }
        if nvidia && enabled && matches!(s.neural_rendering.as_str(), "on" | crate::settings::NR_FORCE) && !cfg!(target_os = "linux") {
            let nr = neural_part(&s.neural_rendering_scale);
            c.neural = self.neural_base
                + (self.neural_rate * (out / (self.output_pixels / 1e6)) * nr * nr).round() as i64;
        }
        // An imported DLSS preference resolves to Auto (FSR) at most 2x.
        let imported_dlss = !nvidia && s.frame_generator == "dlss";
        let alternate = imported_dlss || matches!(s.frame_generator.as_str(), "fsr" | "xess" | "anr");
        if enabled
            && let Some(i) = ["2x", "3x", "4x", "5x", "6x"]
                .iter()
                .position(|&mode| mode == s.frame_generation)
        {
            // (Nothing is measured beyond 4x, which ANR has, and DLSS on an RTX 50: it counts as 4x.)
            let i = i.min(2);
            c.fg = self.fg[if imported_dlss { 0 } else { i }]
                + extra
                + if alternate {
                    self.alternate_generator
                } else {
                    0
                };
        }
        if nvidia && enabled && s.frame_warp == "on" && (c.fg == 0 || !alternate) {
            c.warp = if c.fg > 0 {
                self.warp_with_fg
            } else {
                self.warp
            };
            c.warp += (delta * self.warp_rate).round().max(0.0) as i64;
        }
        c
    }
}

/// The part of each side Neural Rendering works at, as the game reads it: 75% or 0.75, and its default (70%) for anything but 25% to 100% in steps of 5%.
fn neural_part(scale: &str) -> f64 {
    let percent = match scale.strip_suffix('%') {
        Some(n) => n.trim().parse::<f64>().ok(),
        None => scale.trim().parse::<f64>().ok().map(|part| (part * 100.0).round()),
    };
    percent.filter(|n| (25.0..=100.0).contains(n) && n % 5.0 == 0.0).map_or(0.7, |n| n / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(nvidia: bool) -> Adapter {
        Adapter {
            nvidia,
            amd: !nvidia,
            ..Adapter::default()
        }
    }

    #[test]
    fn manual_streaming_cost_is_relative_to_the_pager_target() {
        for (gb, budget, nvidia_wine, stream_budget, delta) in [
            (8, 7200, false, 3600, 0),
            (8, 7600, false, 3600, 0),
            (8, 6800, false, 3400, 0),
            (8, 6801, false, 3405, 1),
            (10, 7200, false, 3977, 0),
            (12, 7200, false, 3600, -113),
            (0, 7200, false, 3600, 0),
            (0, 11000, false, 3977, 0),
            (8, 7200, true, 2400, 0),
            (8, 7200, true, 3600, 360),
            (12, 11000, true, 3000, 0),
            (8, 10000, true, 2730, 0),
            (8, 7201, true, 2405, 1),
        ] {
            let card = Adapter {
                dedicated_bytes: gb << 30,
                nvidia_wine,
                ..adapter(true)
            };
            let mut settings = Settings::default();
            let auto = model().costs(&settings, budget, card).total();
            settings.stream_budget = stream_budget;
            let manual = model().costs(&settings, budget, card).total();
            assert_eq!(
                manual - auto,
                delta,
                "{gb} GiB, {budget} MiB, Wine={nvidia_wine}"
            );
        }
    }

    #[test]
    fn series_s_fsr_native_aa_costs_full_resolution_in_native() {
        for (upscaler, nvidia) in [("default", false), ("fsr", false), ("fsr", true), ("anr", false)] {
            let mut s = Settings {
                native_renderer: true,
                console: "series-s".into(),
                resolution: "2560x1440".into(),
                upscaler: upscaler.into(),
                upscaler_mode: "native".into(),
                ..Settings::default()
            };
            let cost = |s: &Settings| model().costs(s, 8192, adapter(nvidia)).internal;
            let full = cost(&s);
            s.upscaler_mode = "quality".into();
            assert!(full > cost(&s));
            s.resolution = "3840x2160".into();
            let quality = cost(&s);
            s.upscaler_mode = "native".into();
            assert_eq!(quality, cost(&s));
        }
    }

    #[test]
    fn series_s_native_uses_quality_unless_dlaa_is_available_in_classic() {
        for (console, upscaler, resolution, nvidia, native) in [
            ("series-s", "fsr", "1920x1080", false, false),
            ("series-s", "fsr", "1920x1080", true, false),
            ("series-s", "default", "1920x1080", false, false),
            ("series-s", "default", "1920x1080", true, true),
            ("series-s", "dlss", "2560x1440", true, true),
            ("series-s", "dlss", "3840x2160", true, false),
            ("series-x", "fsr", "1920x1080", false, true),
        ] {
            let settings = Settings {
                console: console.into(),
                upscaler: upscaler.into(),
                upscaler_mode: "native".into(),
                resolution: resolution.into(),
                ..Settings::default()
            };
            let quality = Settings {
                upscaler_mode: "quality".into(),
                ..settings.clone()
            };
            let cost = |s| model().costs(s, 8192, adapter(nvidia)).internal;
            if native {
                assert!(cost(&settings) > cost(&quality), "{settings:?}");
            } else {
                assert_eq!(cost(&settings), cost(&quality), "{settings:?}");
            }
        }
    }

    #[test]
    fn imported_dlss_frame_generation_costs_fsr_2x_on_amd() {
        let settings = Settings {
            upscaler: "fsr".into(),
            resolution: "1920x1080".into(),
            frame_generator: "dlss".into(),
            frame_generation: "4x".into(),
            ..Settings::default()
        };
        let fsr = Settings {
            frame_generator: "fsr".into(),
            frame_generation: "2x".into(),
            ..settings.clone()
        };
        let m = model();
        let cost = m.costs(&settings, 8192, adapter(false)).fg;
        assert_eq!(cost, m.costs(&fsr, 8192, adapter(false)).fg);
        assert_eq!(cost, m.fg[0] + m.alternate_generator);
        assert_eq!(m.costs(&settings, 8192, adapter(true)).fg, m.fg[2]);
    }

    #[test]
    fn neural_rendering_costs_what_its_resolution_takes() {
        let parts = ["25%", "60%", "100%", "default", "", "7%", "62%", "400%", "0.55", "1"].map(neural_part);
        assert_eq!(parts, [0.25, 0.6, 1.0, 0.7, 0.7, 0.7, 0.7, 0.7, 0.55, 1.0]);
        let m = model();
        let cost = |scale: &str| {
            let s = Settings {
                upscaler: "dlss".into(),
                resolution: "3840x2160".into(),
                neural_rendering: "on".into(),
                neural_rendering_scale: scale.into(),
                ..Settings::default()
            };
            m.costs(&s, 24576, adapter(true)).neural
        };
        assert!(cost("50%") < cost("60%") && cost("60%") < cost("default") && cost("default") < cost("75%"));
    }

    #[test]
    fn forced_neural_rendering_has_the_same_vram_cost_as_on() {
        let on = Settings {
            upscaler: "dlss".into(),
            resolution: "2560x1440".into(),
            neural_rendering: "on".into(),
            ..Settings::default()
        };
        let forced = Settings {
            neural_rendering: crate::settings::NR_FORCE.into(),
            ..on.clone()
        };
        let off = Settings {
            neural_rendering: "off".into(),
            ..on.clone()
        };
        let m = model();
        assert_eq!(m.costs(&off, 12288, adapter(true)).neural, 0);
        assert!(m.costs(&on, 12288, adapter(true)).neural > 0);
        assert_eq!(m.costs(&forced, 12288, adapter(true)).neural, m.costs(&on, 12288, adapter(true)).neural);
    }
}
