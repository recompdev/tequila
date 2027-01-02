//! The F9 mini bar: one thin strip flush in a corner of the picture, as Steam's performance overlay has it, that leaves the game's own HUD (health,
//! map, ammunition, subtitles) free. F9 goes Off -> mini bar -> full panel -> Off.
//!
//! Drawn on the same worker as the full panel, four times a second at most, and only when what it says has changed ([`Key`]): a strip that says the same
//! keeps its upload.
//!
//! `LARP_PERF_MINI=0`: the small card of before in its place. `LARP_PANEL_CORNER` (`top-left`, `top-right`, `bottom-left`, `bottom-right`): the corner
//! of F9's panels, in the place of the setting `panel_corner`. `LARP_PANEL_SMALL_DETAIL=0`: without the frame time, the 1% low and the RAM.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

use super::canvas::{Canvas, FontStyle, Rect, TextAlign};
use super::tequila_perf::{DrawText, PerfSnapshot, PillRow, PillSize, Pills, compute_scale, draw_pills, draw_text, feature_pills, fit_pills};
use super::theme::GlassTheme;

/// Its height before scaling: 28 pixels at 1080p.
const HEIGHT: f32 = 28.0;
const FONT: f32 = 12.5;
const LABEL_FONT: f32 = 11.0;
/// Room at both ends, on either side of a separator, and between a label and its value.
const PAD: f32 = 9.0;
const AROUND: f32 = 7.0;
const BETWEEN: f32 = 4.0;
/// The strip takes no more of the picture's width than this: what matters least goes first.
const MOST_WIDE: f32 = 0.60;

/// Always dark, whatever the theme: it lies over bright skies too.
const GROUND: [u8; 3] = [9, 10, 16];
const VALUE: [u8; 4] = [246, 247, 252, 255];
const LABEL: [u8; 4] = [168, 178, 202, 255];
const DANGER: [u8; 4] = [255, 112, 112, 255];
const LINE: [u8; 4] = [255, 255, 255, 60];
const HALO: [u8; 4] = [0, 0, 0, 200];

fn set_off(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false"))
}

/// Whether F9's first size is this bar (else the small card).
pub(super) fn wanted() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| !set_off("LARP_PERF_MINI"))
}

fn detail() -> bool {
    static DETAIL: OnceLock<bool> = OnceLock::new();
    *DETAIL.get_or_init(|| !set_off("LARP_PANEL_SMALL_DETAIL"))
}

/// The corner a text names, as the setting `panel_corner` numbers them: 1 is the right side, 2 the bottom. None: it names none.
pub fn corner_named(said: &str) -> Option<u32> {
    match said.trim().to_ascii_lowercase().as_str() {
        "top-left" | "left" => Some(0),
        "top-right" | "right" => Some(1),
        "bottom-left" => Some(2),
        "bottom-right" => Some(3),
        _ => None,
    }
}

/// What was asked for last. Until then `LARP_PANEL_CORNER` counts by itself.
static CORNER: AtomicU32 = AtomicU32::new(NOT_ASKED);
const NOT_ASKED: u32 = u32::MAX;

/// [`super::ask_panel_corner`].
pub(super) fn ask_corner(corner: u32) {
    CORNER.store(if corner < 4 { corner } else { 0 }, Ordering::Relaxed);
}

/// Whether F9's panels are at the right, and at the bottom. The upper left corner unless the player says another.
pub(super) fn corner() -> [bool; 2] {
    static STARTS: OnceLock<u32> = OnceLock::new();
    let at = match CORNER.load(Ordering::Relaxed) {
        NOT_ASKED => *STARTS.get_or_init(|| std::env::var("LARP_PANEL_CORNER").ok().and_then(|said| corner_named(&said)).unwrap_or(0)),
        asked => asked,
    };
    [at & 1 != 0, at & 2 != 0]
}

/// Where a panel of this size goes. `top`: how far down it is in an upper corner.
pub(super) fn place([right, bottom]: [bool; 2], out: [u32; 2], size: [u32; 2], inset: u32, top: u32) -> (u32, u32) {
    let far = |i: usize| out[i].saturating_sub(size[i] + inset);
    (if right { far(0) } else { inset }, if bottom { far(1) } else { top })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Plain,
    /// In the theme's accent: the frame rate, and the one with generated frames.
    Accent,
    /// The advisor says that this is full.
    Danger,
}

/// One figure between two separators.
#[derive(Clone, Debug)]
struct Item {
    label: &'static str,
    value: DrawText,
    /// The narrowest its value gets, so that the strip does not shift with every digit.
    least: &'static str,
    tone: Tone,
    /// What there is no room for goes from the highest of these down; 0 stays.
    spare: u8,
}

impl PartialEq for Item {
    fn eq(&self, other: &Item) -> bool {
        (self.label, &*self.value, self.tone) == (other.label, &*other.value, other.tone)
    }
}

type Items = smallvec::SmallVec<[Item; 8]>;

/// What a strip is painted from: with the same key it is the same strip.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Key {
    items: Items,
    pills: Pills,
    opacity: u32,
    shown: Option<(u32, u32)>,
}

pub(super) fn key(snap: &PerfSnapshot) -> Key {
    Key { items: items(snap, detail()), pills: feature_pills(snap), opacity: super::panel_opacity().to_bits(), shown: crate::host::shown_dpi() }
}

/// What it says. A sensor this PC does not have has no place in it; the frame rate always has.
fn items(snap: &PerfSnapshot, detail: bool) -> Items {
    let positive = |v: Option<f32>| v.filter(|v| v.is_finite() && *v > 0.0);
    let percent = |v: Option<f32>| v.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 100.0));
    let gb = |bytes: u64| bytes as f64 / f64::from(1u32 << 30);
    let tag = snap.limiter.as_ref().filter(|l| l.is_memory).map(|l| l.tag);
    let full = |of: bool| if of { Tone::Danger } else { Tone::Plain };
    let mut out = Items::new();

    let rate = |v: f32| draw_text!("{:.0}", v.min(9999.0));
    let none = || draw_text!("--");
    out.push(Item { label: "FPS", value: positive(snap.fps).map_or_else(none, rate), least: "00", tone: Tone::Accent, spare: 0 });
    if let Some(shown) = positive(snap.fg_shown_fps) {
        out.push(Item { label: "FG", value: rate(shown), least: "000", tone: Tone::Accent, spare: 0 });
    }
    if detail {
        if let Some(ms) = positive(snap.frame_ms) {
            let value = if ms < 99.95 { draw_text!("{ms:.1} ms") } else { draw_text!("{:.0} ms", ms.min(9999.0)) };
            out.push(Item { label: "", value, least: "00.0 ms", tone: Tone::Plain, spare: 2 });
        }
        // (There are none before a hundred frames; its place is kept.)
        let low = positive(snap.low_1pct_ms).map_or_else(none, |ms| rate(1000.0 / ms));
        out.push(Item { label: "1%", value: low, least: "00", tone: Tone::Plain, spare: 3 });
    }
    if let Some(busy) = percent(snap.gpu_busy_pct) {
        let value = match snap.gpu_temp_c.filter(|c| (1..=125).contains(c)) {
            Some(c) => draw_text!("{busy:.0}% {c}\u{00B0}"),
            None => draw_text!("{busy:.0}%"),
        };
        out.push(Item { label: "GPU", value, least: "00%", tone: Tone::Plain, spare: 0 });
    }
    if let Some(busy) = percent(snap.cpu_pc_pct).or(percent(snap.cpu_game_pct)) {
        out.push(Item { label: "CPU", value: draw_text!("{busy:.0}%"), least: "00%", tone: Tone::Plain, spare: 1 });
    }
    if let Some(vram) = snap.vram.as_ref().filter(|v| v.used_bytes > 0 || v.budget_bytes > 0) {
        let value = match vram.budget_bytes {
            0 => draw_text!("{:.1}G", gb(vram.used_bytes)),
            budget => draw_text!("{:.1}/{:.1}G", gb(vram.used_bytes), gb(budget)),
        };
        out.push(Item { label: "VRAM", value, least: "0.0G", tone: full(tag == Some("VRAM FULL")), spare: 0 });
    }
    if detail && let Some(ram) = positive(snap.ram_used_gb) {
        out.push(Item { label: "RAM", value: draw_text!("{ram:.1}G"), least: "00.0G", tone: full(tag == Some("LOW MEMORY")), spare: 4 });
    }
    out
}

fn wide(style: FontStyle, size: f32, text: &str) -> f32 {
    if text.is_empty() { 0.0 } else { Canvas::measure_text(style, size, text).0 }
}

/// How wide an item is at a scale: its label with the room after it, and its value.
fn widths(item: &Item, s: f32) -> [f32; 2] {
    let label = wide(FontStyle::UiBold, LABEL_FONT * s, item.label);
    let value = wide(FontStyle::Numeric, FONT * s, &item.value).max(wide(FontStyle::Numeric, FONT * s, item.least));
    [if label > 0.0 { label + BETWEEN * s } else { 0.0 }, value].map(f32::ceil)
}

fn whole(items: &[Item], s: f32) -> f32 {
    let inside: f32 = items.iter().flat_map(|item| widths(item, s)).sum();
    (2.0 * PAD * s + inside + items.len().saturating_sub(1) as f32 * 2.0 * AROUND * s).ceil()
}

/// The pills that go into what the figures leave of the strip's share of the picture.
fn pill_row<'a>(pills: &'a Pills, items: &[Item], s: f32, out_w: u32) -> PillRow<'a> {
    let room = out_w as f32 * MOST_WIDE - whole(items, s) - (2.0 * AROUND * s).ceil();
    fit_pills(pills, PillSize::STRIP, s, room)
}

/// How wide the strip is with its pills and the separator before them.
fn with_pills(items: &[Item], row: &PillRow<'_>, s: f32) -> f32 {
    whole(items, s) + if row.is_empty() { 0.0 } else { (2.0 * AROUND * s).ceil() + row.width }
}

/// The strip for a picture of this size, and how far it is from the picture's edges: it lies at them. None: the picture is too small for any.
pub(super) fn render(
    snap: &PerfSnapshot,
    (out_w, out_h): (u32, u32),
    dpi: u32,
    client_height: u32,
    percent: u32,
    theme: &GlassTheme,
) -> Option<(Canvas, u32)> {
    let mut items = items(snap, detail());
    let mut pills = feature_pills(snap);
    let scale = loop {
        // (At the size that is asked for, not at what would fit: figures go before the letters get smaller.)
        let (asked, _) = compute_scale(1.0, HEIGHT, out_w, out_h, dpi, client_height, percent)?;
        let mut wide = whole(&items, asked);
        let least = items.iter().map(|item| item.spare).max().unwrap_or(0);
        if wide > out_w as f32 * MOST_WIDE && least > 0 {
            items.retain(|item| item.spare != least);
            // (The features go before any figure does.)
            pills.clear();
            continue;
        }
        wide = with_pills(&items, &pill_row(&pills, &items, asked, out_w), asked);
        break compute_scale(wide / asked, HEIGHT, out_w, out_h, dpi, client_height, percent)?.0;
    };
    let row = pill_row(&pills, &items, scale, out_w);
    let size = [with_pills(&items, &row, scale).min(out_w as f32), (HEIGHT * scale).round()];
    Some((paint(&items, &row, size, scale, theme), 0))
}

fn paint(items: &[Item], row: &PillRow<'_>, [w, h]: [f32; 2], s: f32, theme: &GlassTheme) -> Canvas {
    let mut c = Canvas::new(w as u32, h as u32);
    // The opacity of F9's settings, a little stronger than the panel's glass: there is little around these letters.
    let [r, g, b] = GROUND;
    let covers = (super::panel_opacity() * 1.1 * 255.0).round().clamp(0.0, 255.0) as u8;
    c.fill_rounded_rect(Rect::new(0.0, 0.0, w, h), 0.0, [r, g, b, covers]);
    let [ar, ag, ab] = if theme.is_light { [0x7d, 0xd3, 0xfc] } else { theme.accent_primary };
    let one = s.round().max(1.0);
    let mut x = PAD * s;
    let separator = |c: &mut Canvas, x: &mut f32| {
        *x += AROUND * s;
        let line = Rect::new(x.round(), (h * 0.26).round(), one, (h * 0.48).round());
        c.fill_rounded_rect(line, 0.0, LINE);
        *x += AROUND * s;
    };
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            separator(&mut c, &mut x);
        }
        let [label, value] = widths(item, s);
        let mut put = |x: f32, style: FontStyle, size: f32, text: &str, colour: [u8; 4]| {
            let y = ((h - Canvas::measure_text(style, size, text).1) * 0.5).round();
            // (A dark edge, for when the player wants the ground faint.)
            c.draw_text(x.round() + one, y + one, style, size, HALO, TextAlign::Left, text);
            c.draw_text(x.round(), y, style, size, colour, TextAlign::Left, text);
        };
        if !item.label.is_empty() {
            put(x, FontStyle::UiBold, LABEL_FONT * s, item.label, LABEL);
        }
        let colour = match item.tone {
            Tone::Plain => VALUE,
            Tone::Accent => [ar, ag, ab, 255],
            Tone::Danger => DANGER,
        };
        put(x + label, FontStyle::Numeric, FONT * s, &item.value, colour);
        x += label + value;
    }
    if !row.is_empty() {
        separator(&mut c, &mut x);
        // (The strip's ground is dark under every theme.)
        draw_pills(&mut c, x, h * 0.5, s, row, false, VALUE);
    }
    c
}

#[cfg(test)]
mod tests {
    use super::super::tequila_perf::{HudMode, LimiterInfo, VramInfo};
    use super::super::theme::{GlassTheme, OverlayPalette};
    use super::*;

    const GB: u64 = 1 << 30;

    fn vram(used: u64, budget: u64) -> Option<VramInfo> {
        Some(VramInfo::from_live(used, None, budget, 0, 0, Vec::new(), 0, 0))
    }

    fn snapshot() -> PerfSnapshot {
        PerfSnapshot {
            mode: HudMode::Mini,
            fps: Some(59.9),
            frame_ms: Some(16.7),
            fg_shown_fps: Some(118.2),
            low_1pct_ms: Some(20.0),
            gpu_busy_pct: Some(97.4),
            cpu_pc_pct: Some(55.2),
            cpu_game_pct: Some(41.0),
            ram_used_gb: Some(9.44),
            vram: vram(GB * 84 / 10, 16 * GB),
            ..PerfSnapshot::default()
        }
    }

    fn said(snap: &PerfSnapshot, detail: bool) -> String {
        items(snap, detail).iter().map(|i| format!("{} {}", i.label, &*i.value).trim().to_owned()).collect::<Vec<_>>().join(" | ")
    }

    #[test]
    fn it_says_the_essentials_in_one_row() {
        assert_eq!(said(&snapshot(), true), "FPS 60 | FG 118 | 16.7 ms | 1% 50 | GPU 97% | CPU 55% | VRAM 8.4/16.0G | RAM 9.4G");
        assert_eq!(said(&snapshot(), false), "FPS 60 | FG 118 | GPU 97% | CPU 55% | VRAM 8.4/16.0G");
        let warm = PerfSnapshot { gpu_temp_c: Some(64), fg_shown_fps: None, ..snapshot() };
        assert!(said(&warm, true).starts_with("FPS 60 | 16.7 ms | 1% 50 | GPU 97% 64\u{00B0} | CPU"));
    }

    #[test]
    fn missing_and_senseless_readings_are_left_out_or_clamped() {
        assert_eq!(said(&PerfSnapshot::default(), true), "FPS -- | 1% --");
        let odd = PerfSnapshot {
            fps: Some(f32::INFINITY),
            frame_ms: Some(f32::NAN),
            fg_shown_fps: Some(-3.0),
            low_1pct_ms: Some(0.0),
            gpu_busy_pct: Some(173.0),
            gpu_temp_c: Some(400),
            cpu_pc_pct: Some(f32::NAN),
            cpu_game_pct: Some(-4.0),
            ram_used_gb: Some(f32::NAN),
            vram: vram(3 * GB, 0),
            ..snapshot()
        };
        assert_eq!(said(&odd, true), "FPS -- | 1% -- | GPU 100% | CPU 0% | VRAM 3.0G");
        assert_eq!(said(&PerfSnapshot { vram: vram(0, 0), ..PerfSnapshot::default() }, false), "FPS --");
    }

    #[test]
    fn full_memory_is_red_only_when_the_advisor_says_so() {
        let tone = |snap: &PerfSnapshot, label| items(snap, true).iter().find(|i| i.label == label).map(|i| i.tone);
        let over = PerfSnapshot { vram: vram(17 * GB, 16 * GB), ..snapshot() };
        assert_eq!(tone(&over, "VRAM"), Some(Tone::Plain));
        use super::super::advisor::{Diagnosis, Usage, VramFix};
        let full = Diagnosis::VramFull { usage: Usage { used: 17 * GB, budget: 16 * GB }, fix: VramFix::RayReconstruction };
        let over = PerfSnapshot { limiter: LimiterInfo::from_diagnosis(&full), ..over };
        assert_eq!((tone(&over, "VRAM"), tone(&over, "RAM")), (Some(Tone::Danger), Some(Tone::Plain)));
        let low = LimiterInfo::from_diagnosis(&Diagnosis::LowMemory { left: GB, shared: false });
        assert_eq!(tone(&PerfSnapshot { limiter: low, ..snapshot() }, "RAM"), Some(Tone::Danger));
    }

    #[test]
    fn it_is_thin_and_leaves_most_of_the_picture_free() {
        let theme = GlassTheme::from_palette(OverlayPalette::SUNSET);
        let at = |snap: &PerfSnapshot, w, h, dpi, percent| render(snap, (w, h), dpi, h, percent, &theme);
        let (bar, inset) = at(&snapshot(), 1920, 1080, 96, 100).unwrap();
        assert_eq!((bar.height, inset), (28, 0));
        assert!(bar.width < 1920 * 40 / 100, "{}", bar.width);
        for (w, h, dpi) in [(1280, 720, 96), (1920, 1080, 96), (1920, 1080, 144), (2560, 1440, 120), (3440, 1440, 120), (3840, 2160, 144), (3840, 2160, 96), (640, 360, 96)] {
            for percent in [75, 100, 125, 150, 200] {
                let (bar, _) = at(&snapshot(), w, h, dpi, percent).unwrap_or_else(|| panic!("{w}x{h} {dpi} {percent}"));
                assert!(bar.width as f32 <= w as f32 * MOST_WIDE || w < 1280, "{w}x{h} {percent}%: {}", bar.width);
                assert!(bar.width <= w && (bar.height * 100 <= h * 9 || w < 1280), "{w}x{h} {percent}%: {}x{}", bar.width, bar.height);
                assert!(bar.width > 5 * bar.height, "one row: {}x{}", bar.width, bar.height);
            }
        }
        assert!(at(&snapshot(), 320, 200, 96, 100).is_none());
    }

    #[test]
    fn letters_stay_legible_over_a_bright_sky() {
        let theme = GlassTheme::from_palette(OverlayPalette::SUNSET);
        let (bar, _) = render(&snapshot(), (1920, 1080), 96, 1080, 100, &theme).unwrap();
        assert!(bar.pixels.iter().all(|p| p[3] >= 200), "dark all over");
        let over = bar.composite_over_rgb([235, 244, 255]);
        let light = |p: &&[u8; 3]| p.iter().all(|&c| c > 200);
        assert!(over.iter().filter(light).count() > 40, "white figures");
        assert!(over.iter().filter(|p| p.iter().all(|&c| c < 70)).count() * 2 > over.len(), "over a dark ground");
    }

    #[test]
    fn the_same_figures_are_the_same_strip() {
        let first = key(&snapshot());
        assert_eq!(first, key(&PerfSnapshot { fps: Some(60.2), frame_times_ms: vec![1.0], ..snapshot() }));
        assert_ne!(first, key(&PerfSnapshot { fps: Some(61.0), ..snapshot() }));
        // A digit more or less does not move it: 9% is as wide as 55%.
        let wide = |cpu| whole(&items(&PerfSnapshot { cpu_pc_pct: Some(cpu), ..snapshot() }, true), 1.0);
        assert_eq!(wide(9.0), wide(55.0));
    }

    fn featured() -> PerfSnapshot {
        PerfSnapshot {
            upscaler: Some("DLSS".to_owned()),
            upscaler_preset: Some("F".to_owned()),
            rt_active: true,
            ray_reconstruction: true,
            neural_rendering: true,
            hdr_active: true,
            fg_multiplier: Some(2.0),
            ..snapshot()
        }
    }

    #[test]
    fn a_toggled_feature_repaints_the_strip() {
        let first = key(&featured());
        for changed in [
            PerfSnapshot { upscaler: Some("FSR".to_owned()), ..featured() },
            PerfSnapshot { upscaler_preset: Some("K".to_owned()), ..featured() },
            PerfSnapshot { rt_active: false, ..featured() },
            PerfSnapshot { ray_reconstruction: false, ..featured() },
            PerfSnapshot { path_tracing: true, ..featured() },
            PerfSnapshot { max_ray_tracing: true, ..featured() },
            PerfSnapshot { neural_rendering: false, ..featured() },
            PerfSnapshot { hdr_active: false, ..featured() },
            PerfSnapshot { fg_multiplier: Some(3.0), ..featured() },
        ] {
            assert_ne!(first, key(&changed));
        }
    }

    #[test]
    fn features_go_before_any_figure_does() {
        let theme = GlassTheme::from_palette(OverlayPalette::SUNSET);
        let (snap, plain) = (featured(), snapshot());
        let pills = feature_pills(&snap);
        for (w, h) in [(640, 360), (1280, 720), (1920, 1080), (2560, 1440), (3840, 2160)] {
            for percent in [75, 100, 150, 200] {
                let at = |snap| render(snap, (w, h), 96, h, percent, &theme).unwrap().0;
                let (with, without) = (at(&snap), at(&plain));
                assert_eq!(with.height, without.height, "{w}x{h} {percent}%");
                assert!(with.width >= without.width, "{w}x{h} {percent}%");
                assert!(with.width == without.width || with.width as f32 <= w as f32 * MOST_WIDE, "{w}x{h} {percent}%: {}", with.width);
            }
        }
        let all = items(&snap, true);
        assert!(pill_row(&pills, &all, 1.0, 1920).width > 0.0);
        let narrow = whole(&all, 1.0) / MOST_WIDE;
        assert!(pill_row(&pills, &all, 1.0, narrow as u32).is_empty());
    }

    #[test]
    fn it_lies_flush_in_the_corner_that_is_asked_for() {
        // (No other test of this program asks for a corner or needs one.)
        let at = |said: &str| {
            ask_corner(corner_named(said).unwrap_or(0));
            place(corner(), [1920, 1080], [600, 28], 0, 0)
        };
        assert_eq!([at(" Top-Right "), at("bottom-left"), at("bottom-right"), at("right")], [(1320, 0), (0, 1052), (1320, 1052), (1320, 0)]);
        assert_eq!([at(""), at("top-left"), at("left"), at("nonsense")], [(0, 0); 4]);
        assert_eq!((corner_named(""), corner_named("nonsense")), (None, None), "what names no corner leaves the setting");
        ask_corner(9);
        assert_eq!(corner(), [false; 2]);
        // The full panel keeps its inset, and what an alert below it asks for.
        assert_eq!(place([false; 2], [1280, 720], [300, 600], 6, 2), (6, 2));
        assert_eq!(place([true; 2], [1280, 720], [300, 600], 6, 2), (974, 114));
    }

    #[test]
    fn preview_when_requested() {
        let Some(path) = std::env::var_os("TEQUILA_MINIBAR_PREVIEW_OUT") else { return };
        let theme = GlassTheme::from_palette(OverlayPalette::SUNSET);
        let mut scene = Canvas::new(1200, 380);
        scene.fill_rounded_rect(Rect::new(0.0, 0.0, 1200.0, 380.0), 0.0, [214, 232, 250, 255]);
        let full = super::super::advisor::Diagnosis::LowMemory { left: GB, shared: false };
        let bare = PerfSnapshot { fg_shown_fps: None, limiter: LimiterInfo::from_diagnosis(&full), ..snapshot() };
        for (i, (snap, percent)) in [(snapshot(), 100), (bare, 100), (snapshot(), 125)].into_iter().enumerate() {
            let (bar, _) = render(&snap, (1920, 1080), 96, 1080, percent, &theme).unwrap();
            bar.composite_onto(&mut scene, 0, i as i32 * 60);
        }
        // Everything on: with room, on narrower pictures and at a larger scale; then under a light theme.
        let light = GlassTheme::from_palette(OverlayPalette::parse("paper"));
        for (i, (w, h, percent, theme)) in
            [(1920, 1080, 100, &theme), (1600, 900, 100, &theme), (1920, 1080, 150, &theme), (1920, 1080, 100, &light)]
                .into_iter()
                .enumerate()
        {
            let (bar, _) = render(&featured(), (w, h), 96, h, percent, theme).unwrap();
            bar.composite_onto(&mut scene, 0, 190 + i as i32 * 48);
        }
        std::fs::write(path, super::super::tequila_perf::tests::encode_png_rgb(1200, 380, &scene.composite_over_rgb([0; 3]))).unwrap();
    }
}
