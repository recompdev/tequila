// Adapted from VODKA v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later
//! Brand-new Tequila F10 In-Game Menu: Top-Bar Navigation + Glassmorphism Bento
//! Card Layout.
//!
//! Renders either:
//! - Live settings menus constructed by `larp_hle::settings::menu` (parsed from
//!   [`super::Panel`] via [`MenuModel::from_panel`] with zero changes to callers), or
//! - Interactive [`TequilaMenuState`] instances (tab switching, row selection,
//!   toggle switches, segmented pickers, sliders, mouse hover & hit-testing,
//!   keyboard/controller navigation, and zero work when closed).
//!
//! Visual language matches Tequila's launcher (`launcher/src/tequila-ui.css` and
//! `launcher/src/shell.css`): deep midnight navy translucent glass, ice-blue
//! specular glass borders, signature 2px Chrome-Pink-Cobalt-Amber horizon beam,
//! Vice Sunset pink & Tequila amber accents, and full adaptation across all
//! `LARP_OVERLAY_THEME` presets.

use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};

use super::tequila_perf::draw_text;
use super::canvas::{Canvas, FontStyle, Rect, TextAlign};
use super::theme::{GlassTheme, blend, glass_theme, metrics, rgba};
use super::{Band, MenuStyle, Panel, Place, Row, Span, Tone};

/// Embedded high-DPI chrome Tequila script logo (`320×156` premultiplied RGBA,
/// zlib-compressed from `launcher/src/assets/tequila-logo.png`).
const TEQUILA_LOGO_W: u32 = 320;
const TEQUILA_LOGO_H: u32 = 156;
static TEQUILA_LOGO_ZLIB: &[u8] = include_bytes!("tequila_logo.rgba.zlib");

fn tequila_logo_pixels() -> &'static [[u8; 4]] {
    static PIXELS: OnceLock<Vec<[u8; 4]>> = OnceLock::new();
    PIXELS.get_or_init(|| {
        let count = (TEQUILA_LOGO_W as usize) * (TEQUILA_LOGO_H as usize);
        let mut raw = vec![0u8; count * 4];
        let (out, rc) = zlib_rs::decompress_slice(
            &mut raw,
            TEQUILA_LOGO_ZLIB,
            zlib_rs::InflateConfig::default(),
        );
        if rc != zlib_rs::ReturnCode::Ok || out.len() != count * 4 {
            return vec![[0, 0, 0, 0]; count];
        }
        raw.chunks_exact(4)
            .map(|c| [c[0], c[1], c[2], c[3]])
            .collect()
    })
}

/// Logical design size of the floating Tequila F10 menu shell (before outer
/// drop-shadow padding and resolution scaling).
pub(crate) const SHELL_W: f32 = 1320.0;
pub(crate) const SHELL_H: f32 = 760.0;
const SHADOW_PAD: f32 = 24.0;
const VISIBLE_ROWS: usize = 14;
/// The menu keeps a little more of the glass than F9: it holds more text.
const MENU_OPACITY: f32 = 0.90;

/// Live GPU/system telemetry displayed in the Tequila F10 top bar and ribbon.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct TelemetrySnapshot {
    pub(crate) fps: Option<f32>,
    pub(crate) frame_ms: Option<f32>,
    pub(crate) gpu_busy: Option<f32>,
    pub(crate) vram_used_gb: Option<f32>,
    pub(crate) vram_budget_gb: Option<f32>,
    pub(crate) output_label: Option<String>,
    pub(crate) upscaler_badge: Option<String>,
    pub(crate) fg_badge: Option<String>,
    pub(crate) rt_badge: Option<String>,
    pub(crate) hdr_badge: Option<String>,
}

impl TelemetrySnapshot {
    /// Captures live runtime telemetry from the GPU layer without blocking or
    /// issuing new heavy queries on the present thread.
    pub(crate) fn capture_live() -> Self {
        let sample = super::advisor::latest_sample();
        let perf_rate = super::perf::latest_rate();
        let (fps, frame_ms) = match perf_rate {
            Some((f, ms)) if f.is_finite() && f > 0.0 => (Some(f), Some(ms)),
            _ => match sample.and_then(|s| s.fps).filter(|f| f.is_finite() && *f > 0.0) {
                Some(f) => (Some(f), Some(1000.0 / f)),
                None => (None, None),
            },
        };
        let gpu_busy = sample
            .and_then(|s| s.gpu_busy)
            .or_else(super::perf::gpu_busy)
            .filter(|b| b.is_finite());

        let (vram_used_gb, vram_budget_gb) = match sample.and_then(|s| s.vram) {
            Some(u) if u.budget > 0 => (
                Some(u.used as f32 / (1u64 << 30) as f32),
                Some(u.budget as f32 / (1u64 << 30) as f32),
            ),
            _ => (None, None),
        };

        let output_label = crate::dlss::dispatch_sizes()
            .map(|[rw, rh, ow, oh]| {
                if rw == ow && rh == oh {
                    format!("Native {}", short_res(ow, oh))
                } else {
                    format!("{} -> {}", short_res(rw, rh), short_res(ow, oh))
                }
            })
            .or_else(|| crate::dlss::output_size().map(|(ow, oh)| short_res(ow, oh)));

        let upscaler_badge = if crate::dlss::upscaler() == crate::dlss::ANR {
            Some("ANR".to_owned())
        } else {
            crate::dlss::active_preset().map(|preset| format!("DLSS · {preset}"))
        };

        let fg_badge = fg_badge(
            crate::xefg::badge(),
            crate::dlssfg::generated_each(),
            crate::dlssfg::running().map_or("FG", crate::dlssfg::Generator::name),
        );

        let rt_badge = if sample.is_some_and(|s| s.ray_reconstruction) {
            Some("RR ON".to_owned())
        } else if sample.is_some_and(|s| s.neural_rendering) {
            Some("NR ON".to_owned())
        } else {
            None
        };

        let hdr_badge = crate::hdr::hdr_active().then(|| "HDR10".to_owned());

        Self {
            fps,
            frame_ms,
            gpu_busy,
            vram_used_gb,
            vram_budget_gb,
            output_label,
            upscaler_badge,
            fg_badge,
            rt_badge,
            hdr_badge,
        }
    }
}

fn short_res(w: u32, h: u32) -> String {
    match (w, h) {
        (3840, 2160) => "4K".to_owned(),
        (2560, 1440) => "1440p".to_owned(),
        (3440, 1440) => "3440x1440".to_owned(),
        (1920, 1080) => "1080p".to_owned(),
        (1280, 720) => "720p".to_owned(),
        _ => format!("{w}x{h}"),
    }
}

/// Interactive visual control rendered on the right half of a setting row.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum RowControl {
    /// Pill toggle switch (`ON` / `OFF`).
    Toggle { on: bool, is_default: bool },
    /// Recessed glass choice pill (`borderless`, `quality`, `DLSS`, etc.).
    Choice { value: String },
    /// Active inline segmented selector (`< value >`) with vector chevrons.
    SegmentedEdit { value: String },
    /// Tactile rounded slider with live value pill and clickable `[Reset]` pill.
    Slider {
        value_text: String,
        fraction: f32,
        start_col: u16,
        end_col: u16,
        reset_col: u16,
        reset_enabled: bool,
        editing: bool,
    },
    /// Environment-locked option (`LARP_*` override).
    EnvLocked { value: String },
    /// Live key/mouse rebind capture state.
    RebindListening { prompt: String },
}

/// One visible setting entry in the left Bento card.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MenuRowView {
    pub(crate) label: String,
    pub(crate) control: RowControl,
    pub(crate) when_text: String,
    pub(crate) when_tone: Tone,
    pub(crate) selected: bool,
    pub(crate) hovered: bool,
}

/// One keycap + label pair in the bottom hint footer bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HintItem {
    pub(crate) key: String,
    pub(crate) action: String,
}

/// Semantic, theme-independent model rendered by [`render_menu`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MenuModel {
    pub(crate) tabs: Vec<String>,
    pub(crate) active_tab: usize,
    pub(crate) hovered_tab: Option<usize>,
    pub(crate) page_subtitle: String,
    pub(crate) cursor_one_based: usize,
    pub(crate) total_items: usize,
    pub(crate) scroll_top: usize,
    pub(crate) rows: Vec<MenuRowView>,
    pub(crate) selected_about: String,
    pub(crate) selected_effect: String,
    pub(crate) effect_tone: Tone,
    pub(crate) status_note: String,
    pub(crate) status_tone: Tone,
    pub(crate) limiter_text: String,
    pub(crate) limiter_tone: Tone,
    pub(crate) hints: Vec<HintItem>,
    pub(crate) telemetry: TelemetrySnapshot,
}

/// Routes the middle slot to the glass renderer. Only F10 has a menu model.
pub(crate) fn is_settings_menu(panel: &Panel) -> bool {
    is_f10(panel) || is_screenshot_toast(panel)
}

pub(crate) fn is_f10(panel: &Panel) -> bool {
    panel.columns >= 70
        && panel.rows.first().is_some_and(|r| {
            r.band == Band::Title
                && (!panel.tabs.is_empty() || r.spans.len() >= 2)
                && r.spans
                    .first()
                    .is_some_and(|s| s.text.eq_ignore_ascii_case("Settings"))
        })
        && panel.rows.iter().filter(|r| r.band == Band::Rule).count() >= 2
}

impl MenuModel {
    /// Parses a live [`Panel`] from `larp_hle::settings::menu` or native
    /// `tequila-pc` into a structured [`MenuModel`] enriched with `telemetry`.
    pub(crate) fn from_panel(panel: &Panel, telemetry: TelemetrySnapshot) -> Option<Self> {
        if !is_f10(panel) {
            return None;
        }
        // Prefer structured tabs on Panel when supplied (no 76-col title-bar truncation).
        let (tabs, active_tab) = if !panel.tabs.is_empty() {
            (panel.tabs.clone(), panel.active_tab.min(panel.tabs.len() - 1))
        } else {
            // Legacy fallback: parse Row 0 spans.
            let mut parsed = Vec::new();
            let mut active = 0usize;
            for span in panel.rows[0].spans.iter().skip(1) {
                let trimmed = span.text.trim();
                let is_active = (trimmed.starts_with('[') && trimmed.ends_with(']'))
                    || span.tone == Tone::Value;
                let name = trimmed
                    .strip_prefix('[')
                    .and_then(|s| s.strip_suffix(']'))
                    .unwrap_or(trimmed)
                    .trim()
                    .to_owned();
                if is_active {
                    active = parsed.len();
                }
                parsed.push(name);
            }
            (parsed, active)
        };
        if tabs.is_empty() {
            return None;
        }

        // Locate rule indices separating header, rows, inspector, and footer hints.
        let mut rules = panel
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| (r.band == Band::Rule).then_some(i));
        let r0 = rules.next()?;
        let r1 = rules.next()?;
        let r2 = rules.next().unwrap_or(panel.rows.len());

        // Header rows between title and first rule: Limiter + page subtitle/counter.
        let mut limiter_text = "measuring...".to_owned();
        let mut limiter_tone = Tone::Dim;
        let mut page_subtitle = String::new();
        let mut cursor_one_based = 1usize;
        let mut total_items = 0usize;

        for row in &panel.rows[1..r0] {
            if let Some(first) = row.spans.first() {
                if first.text.trim().eq_ignore_ascii_case("Limiter:") {
                    if let Some(val) = row.spans.get(1) {
                        limiter_text = val.text.trim().to_owned();
                        limiter_tone = val.tone;
                    }
                } else {
                    page_subtitle = first.text.trim().to_owned();
                    if let Some(counter) = row.spans.get(1)
                        && let Some((a, b)) = counter.text.trim().split_once('/')
                    {
                        cursor_one_based = a.trim().parse().unwrap_or(1);
                        total_items = b.trim().parse().unwrap_or(0);
                    }
                }
            }
        }

        // Visible setting rows between r0 and r1.
        let mut rows = Vec::with_capacity(VISIBLE_ROWS);
        let mut selected_in_view = 0usize;
        for row in &panel.rows[r0 + 1..r1] {
            match row.band {
                Band::Slider {
                    selected,
                    start,
                    end,
                    mark,
                } => {
                    let label = row
                        .spans
                        .first()
                        .map_or_else(String::new, |s| s.text.trim().to_owned());
                    let value_text = row
                        .spans
                        .get(1)
                        .map_or_else(String::new, |s| s.text.trim().to_owned());
                    let reset_span = row.spans.get(2);
                    let reset_col = reset_span.map_or(60, |s| s.column);
                    let reset_enabled = reset_span.is_some_and(|s| s.tone != Tone::Dim);
                    let (when_text, when_tone) = row
                        .spans
                        .get(3)
                        .map_or_else(|| ("now".to_owned(), Tone::Now), |s| {
                            (s.text.trim().to_owned(), s.tone)
                        });
                    if selected {
                        selected_in_view = rows.len();
                    }
                    rows.push(MenuRowView {
                        label,
                        control: RowControl::Slider {
                            value_text,
                            fraction: f32::from(mark) / f32::from(u16::MAX),
                            start_col: start,
                            end_col: end,
                            reset_col,
                            reset_enabled,
                            editing: selected,
                        },
                        when_text,
                        when_tone,
                        selected,
                        hovered: false,
                    });
                }
                Band::Plain | Band::Selected => {
                    if row.spans.is_empty() {
                        continue;
                    }
                    let selected = row.band == Band::Selected;
                    if selected {
                        selected_in_view = rows.len();
                    }
                    let label = row.spans[0].text.trim().to_owned();
                    let val_span = row.spans.get(1);
                    let when_span = row.spans.get(2);
                    let val_text = val_span.map_or("", |s| s.text.trim());
                    let val_tone = val_span.map_or(Tone::Value, |s| s.tone);
                    let when_text = when_span.map_or_else(String::new, |s| s.text.trim().to_owned());
                    let when_tone = when_span.map_or(Tone::Dim, |s| s.tone);

                    let control = classify_row_control(val_text, val_tone, &when_text);
                    rows.push(MenuRowView {
                        label,
                        control,
                        when_text,
                        when_tone,
                        selected,
                        hovered: false,
                    });
                }
                _ => {}
            }
        }

        if total_items == 0 {
            total_items = rows.len();
        }
        let scroll_top = cursor_one_based
            .saturating_sub(1)
            .saturating_sub(selected_in_view);

        // Inspector rows between r1 and r2: 2 about lines, 2 effect lines, 1 status line.
        let inspector = &panel.rows[r1 + 1..r2.min(panel.rows.len())];
        let join_lines = |slice: &[super::Row]| -> (String, Tone) {
            let mut out = String::new();
            let mut tone = Tone::Text;
            for r in slice {
                if let Some(s) = r.spans.first() {
                    let t = s.text.trim();
                    if !t.is_empty() {
                        if out.is_empty() {
                            tone = s.tone;
                        } else {
                            out.push(' ');
                        }
                        out.push_str(t);
                    }
                }
            }
            (out, tone)
        };
        let about_end = inspector.len().min(2);
        let effect_end = inspector.len().min(4);
        let (selected_about, _) = join_lines(&inspector[..about_end]);
        let (selected_effect, effect_tone) = join_lines(&inspector[about_end..effect_end]);
        let (status_note, status_tone) = if inspector.len() > 4 {
            join_lines(&inspector[4..])
        } else {
            (String::new(), Tone::Dim)
        };

        // Footer hints after r2.
        let hints_raw = panel
            .rows
            .get(r2 + 1)
            .and_then(|r| r.spans.first())
            .map_or("", |s| s.text.trim());
        let hints = parse_hints(hints_raw);

        Some(Self {
            tabs,
            active_tab,
            hovered_tab: None,
            page_subtitle,
            cursor_one_based,
            total_items,
            scroll_top,
            rows,
            selected_about,
            selected_effect,
            effect_tone,
            status_note,
            status_tone,
            limiter_text,
            limiter_tone,
            hints,
            telemetry,
        })
    }

    pub(crate) fn selected_row(&self) -> Option<&MenuRowView> {
        self.rows.iter().find(|r| r.selected).or_else(|| self.rows.first())
    }
}

fn classify_row_control(val_text: &str, val_tone: Tone, when_text: &str) -> RowControl {
    if when_text.eq_ignore_ascii_case("listening")
        || (val_text.starts_with('[') && val_text.contains("Press"))
    {
        return RowControl::RebindListening {
            prompt: val_text
                .trim_matches(|c| c == '[' || c == ']')
                .trim()
                .to_owned(),
        };
    }
    if let Some(inner) = val_text
        .strip_prefix('<')
        .and_then(|s| s.strip_suffix('>'))
    {
        return RowControl::SegmentedEdit {
            value: inner.trim().to_owned(),
        };
    }
    if val_tone == Tone::Fixed || when_text.eq_ignore_ascii_case("environment") {
        return RowControl::EnvLocked {
            value: val_text.to_owned(),
        };
    }
    if val_text.eq_ignore_ascii_case("on") {
        return RowControl::Toggle {
            on: true,
            is_default: false,
        };
    }
    if val_text.eq_ignore_ascii_case("off") {
        return RowControl::Toggle {
            on: false,
            is_default: false,
        };
    }
    if val_text.eq_ignore_ascii_case("default (on)") {
        return RowControl::Toggle {
            on: true,
            is_default: true,
        };
    }
    if val_text.eq_ignore_ascii_case("default (off)") {
        return RowControl::Toggle {
            on: false,
            is_default: true,
        };
    }
    RowControl::Choice {
        value: val_text.to_owned(),
    }
}

/// The key that the last of the hints says hides the menu: F10 unless the player has another one for it.
fn hide_key(raw: &str) -> &str {
    raw.rsplit("  ").next().and_then(|last| last.trim().strip_suffix(" hide")).unwrap_or("F10")
}

fn parse_hints(raw: &str) -> Vec<HintItem> {
    let tr = super::tr;
    let lower = raw.to_ascii_lowercase();
    if lower.contains("mouse1") || lower.contains("delete clear") {
        return vec![
            HintItem { key: tr("menu.f10.key.key_mouse", "Key / Mouse").into(), action: tr("menu.f10.hint.bind", "Bind").into() },
            HintItem { key: "Del".into(), action: tr("menu.f10.hint.clear", "Clear").into() },
            HintItem { key: "Esc".into(), action: tr("menu.f10.hint.cancel", "Cancel").into() },
        ];
    }
    if lower.contains("down reset") {
        return vec![
            HintItem { key: "Left/Right".into(), action: tr("menu.f10.hint.adjust", "Adjust").into() },
            HintItem { key: "Down".into(), action: tr("menu.f10.hint.reset", "Reset").into() },
            HintItem { key: "Enter / A".into(), action: tr("menu.f10.hint.save", "Save").into() },
            HintItem { key: "Esc / B".into(), action: tr("menu.f10.hint.cancel", "Cancel").into() },
        ];
    }
    if lower.contains("preview") && lower.contains("cancel") {
        return vec![
            HintItem {
                key: "Left/Right".into(),
                action: tr("menu.f10.hint.preview", "Preview").into(),
            },
            HintItem {
                key: "Enter / A".into(),
                action: tr("menu.f10.hint.keep", "Keep").into(),
            },
            HintItem {
                key: "Esc / B".into(),
                action: tr("menu.f10.hint.cancel", "Cancel").into(),
            },
        ];
    }
    if lower.contains("choose") && lower.contains("cancel") {
        return vec![
            HintItem { key: "Left/Right".into(), action: tr("menu.f10.hint.choose", "Choose").into() },
            HintItem { key: "Enter / A".into(), action: tr("menu.f10.hint.apply", "Apply").into() },
            HintItem { key: "Esc / B".into(), action: tr("menu.f10.hint.cancel", "Cancel").into() },
        ];
    }
    // The page "Mods" of Tequila Native: nothing there is changed.
    if lower.contains("filter/refresh") {
        return vec![
            HintItem { key: "Arrows / D-Pad".into(), action: tr("menu.f10.hint.navigate", "Navigate").into() },
            HintItem { key: "L/R / LB·RB".into(), action: tr("menu.f10.hint.tab", "Tab").into() },
            HintItem { key: "Enter / A".into(), action: tr("menu.f10.hint.filter_refresh", "Filter / Refresh").into() },
            HintItem { key: "Esc / B".into(), action: tr("menu.f10.hint.close", "Close").into() },
            HintItem { key: hide_key(raw).into(), action: tr("menu.f10.hint.hide", "Hide").into() },
        ];
    }
    vec![
        HintItem { key: "Arrows / D-Pad".into(), action: tr("menu.f10.hint.navigate", "Navigate").into() },
        HintItem { key: "L/R / LB·RB".into(), action: tr("menu.f10.hint.tab", "Tab").into() },
        HintItem { key: "Enter / A".into(), action: tr("menu.f10.hint.toggle_edit", "Toggle / Edit").into() },
        HintItem { key: "Esc / B".into(), action: tr("menu.f10.hint.close", "Close").into() },
        HintItem { key: hide_key(raw).into(), action: tr("menu.f10.hint.hide", "Hide").into() },
    ]
}

// ============================================================================
// Exact Layout Geometry & Hit-Testing (Single Source of Truth)
// ============================================================================

/// Exact slider pixel bounds in output-frame coordinates (used by
/// `overlay::menu_slider_column` so mouse dragging & `[Reset]` clicks align to
/// the exact painted Tequila slider!).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SliderHitBox {
    pub(crate) row_index: usize,
    pub(crate) row_rect: Rect,
    pub(crate) track_rect: Rect,
    pub(crate) reset_rect: Rect,
    pub(crate) start_col: f32,
    pub(crate) end_col: f32,
    pub(crate) reset_col: f32,
}

/// Interactive hit target inside the rendered Tequila F10 menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HitTarget {
    Tab(usize),
    Row(usize),
    Toggle(usize),
    SliderTrack(usize),
    SliderReset(usize),
}

/// Computed pixel layout of the Tequila F10 menu in both canvas-local and
/// output-screen coordinates.
#[derive(Debug, Clone, Default)]
pub(crate) struct MenuLayout {
    pub(crate) scale: f32,
    pub(crate) canvas_w: u32,
    pub(crate) canvas_h: u32,
    /// Top-left of the canvas when centered in the output frame.
    pub(crate) origin_x: f32,
    pub(crate) origin_y: f32,
    pub(crate) shell: Rect,
    pub(crate) header: Rect,
    pub(crate) ribbon: Rect,
    pub(crate) left_card: Rect,
    pub(crate) right_inspector: Rect,
    pub(crate) right_advisor: Rect,
    pub(crate) right_status: Rect,
    pub(crate) footer: Rect,
    #[allow(dead_code)]
    pub(crate) tab_rail: Rect,
    pub(crate) tab_rects: smallvec::SmallVec<[Rect; 16]>,
    pub(crate) row_rects: smallvec::SmallVec<[Rect; 16]>,
    pub(crate) toggle_rects: smallvec::SmallVec<[Option<Rect>; 16]>,
    pub(crate) sliders: smallvec::SmallVec<[SliderHitBox; 16]>,
}

impl MenuLayout {
    /// Computes responsive layout scaling for output `(out_w, out_h)` using the
    /// default Tequila style.
    pub(crate) fn compute(model: &MenuModel, out_w: u32, out_h: u32) -> Option<Self> {
        Self::compute_for_style(model, out_w, out_h, MenuStyle::Tequila)
    }

    /// Computes responsive layout scaling for output `(out_w, out_h)` and `style`.
    /// Returns `None` only for impossibly tiny outputs (< 640x360).
    pub(crate) fn compute_for_style(
        model: &MenuModel,
        out_w: u32,
        out_h: u32,
        style: MenuStyle,
    ) -> Option<Self> {
        if out_w < 640 || out_h < 360 {
            return None;
        }
        // Target clean studio proportions at 1080p (1320x760), scaling smoothly
        // up to 4K and gracefully down to 720p with zero clipping on ultrawide.
        let natural = (out_h as f32 / 1080.0).min(out_w as f32 / 1600.0);
        let max_fit_w = (out_w as f32 * 0.94) / (SHELL_W + 2.0 * SHADOW_PAD);
        let max_fit_h = (out_h as f32 * 0.94) / (SHELL_H + 2.0 * SHADOW_PAD);
        let min_fit = max_fit_w.min(max_fit_h);
        let scale = if natural > min_fit {
            min_fit
        } else {
            natural.max(min_fit.min(0.84))
        }
        .clamp(0.48, 2.25);

        let pad = (SHADOW_PAD * scale).round();
        let sw = (SHELL_W * scale).round();
        let sh = (SHELL_H * scale).round();
        let canvas_w = ((sw + 2.0 * pad).round() as u32).min(out_w);
        let canvas_h = ((sh + 2.0 * pad).round() as u32).min(out_h);
        let origin_x = ((out_w.saturating_sub(canvas_w)) / 2) as f32;
        let origin_y = ((out_h.saturating_sub(canvas_h)) / 2) as f32;

        let s = |v: f32| v * scale;
        let shell = Rect::new(pad, pad, sw, sh);
        let header_h = if style == MenuStyle::Game { s(62.0) } else { s(68.0) };
        let header = Rect::new(shell.x, shell.y, shell.w, header_h);
        let footer_h = s(46.0);
        let footer = Rect::new(shell.x, shell.bottom() - footer_h, shell.w, footer_h);

        let mx = s(22.0);
        let ribbon_y = header.bottom() + s(8.0);
        let ribbon_h = if style == MenuStyle::Game { s(30.0) } else { s(34.0) };
        let ribbon = Rect::new(shell.x + mx, ribbon_y, shell.w - 2.0 * mx, ribbon_h);

        let body_y = ribbon.bottom() + s(10.0);
        let body_bottom = footer.y - s(12.0);
        let body_h = (body_bottom - body_y).max(s(200.0));
        let col_gap = s(14.0);
        let body_w = shell.w - 2.0 * mx;

        // 3-column layout: Left category rail | Center settings card | Right inspector column.
        let rail_w = s(196.0).round();
        let tab_rail = Rect::new(shell.x + mx, body_y, rail_w, body_h);
        let remaining_w = (body_w - rail_w - 2.0 * col_gap).max(s(400.0));
        let left_w = (remaining_w * 0.655).round();
        let right_w = remaining_w - left_w;
        let left_card = Rect::new(tab_rail.right() + col_gap, body_y, left_w, body_h);

        let right_x = left_card.right() + col_gap;
        let card_gap = s(12.0);
        let inspector_h = (body_h * 0.465).round();
        let advisor_h = (body_h * 0.255).round();
        let status_h = (body_h - inspector_h - advisor_h - 2.0 * card_gap).max(s(80.0));
        let right_inspector = Rect::new(right_x, body_y, right_w, inspector_h);
        let right_advisor = Rect::new(
            right_x,
            right_inspector.bottom() + card_gap,
            right_w,
            advisor_h,
        );
        let right_status = Rect::new(
            right_x,
            right_advisor.bottom() + card_gap,
            right_w,
            status_h,
        );

        // Vertical category rail inside `tab_rail` (fits all 11+ categories with zero overflow).
        let rail_head_h = s(38.0);
        let rail_rows_top = tab_rail.y + rail_head_h + s(8.0);
        let rail_rows_bottom = tab_rail.bottom() - s(10.0);
        let avail_rail_h = (rail_rows_bottom - rail_rows_top).max(s(100.0));
        let tab_count = model.tabs.len().max(1);
        let tab_slot = (avail_rail_h / tab_count as f32).min(s(44.0));
        let tab_gap = s(3.0).min(tab_slot * 0.14);
        let tab_h = (tab_slot - tab_gap).max(s(18.0));
        let tab_x = if style == MenuStyle::Game {
            tab_rail.x + s(6.0)
        } else {
            tab_rail.x + s(8.0)
        };
        let tab_w = if style == MenuStyle::Game {
            tab_rail.w - s(12.0)
        } else {
            tab_rail.w - s(16.0)
        };
        let mut tab_rects = smallvec::SmallVec::new();
        for i in 0..model.tabs.len() {
            let ty = rail_rows_top + i as f32 * tab_slot;
            tab_rects.push(Rect::new(tab_x, ty, tab_w, tab_h));
        }

        // Setting rows inside the center settings card.
        let card_head_h = s(42.0);
        let rows_top = left_card.y + card_head_h + s(6.0);
        let rows_bottom = left_card.bottom() - s(8.0);
        let slot_h = (rows_bottom - rows_top) / VISIBLE_ROWS as f32;
        let row_h = (slot_h - if style == MenuStyle::Game { s(1.0) } else { s(2.5) }).max(s(18.0));
        let row_x = left_card.x + if style == MenuStyle::Game { s(6.0) } else { s(10.0) };
        let row_w = left_card.w - if style == MenuStyle::Game { s(18.0) } else { s(26.0) };

        let mut row_rects = smallvec::SmallVec::new();
        let mut toggle_rects = smallvec::SmallVec::new();
        let mut sliders = smallvec::SmallVec::new();

        for (i, row) in model.rows.iter().take(VISIBLE_ROWS).enumerate() {
            let ry = rows_top + i as f32 * slot_h + (slot_h - row_h) * 0.5;
            let r = Rect::new(row_x, ry, row_w, row_h);
            row_rects.push(r);

            // Control zone sits between 44% and 84.5% of row width; timing sits on the right.
            let ctrl_x0 = r.x + r.w * 0.44;
            let ctrl_x1 = r.x + r.w * 0.845;

            match &row.control {
                RowControl::Toggle { .. } => {
                    let sw_w = if style == MenuStyle::Game { s(52.0) } else { s(44.0) };
                    let sw_h = s(22.0).min(r.h - s(6.0));
                    let sw_rect = Rect::new(ctrl_x1 - sw_w, r.center_y() - sw_h * 0.5, sw_w, sw_h);
                    toggle_rects.push(Some(sw_rect));
                }
                RowControl::Slider {
                    start_col,
                    end_col,
                    reset_col,
                    ..
                } => {
                    toggle_rects.push(None);
                    let val_w = s(76.0);
                    let reset_w = s(52.0);
                    let reset_h = s(22.0).min(r.h - s(6.0));
                    let gap = s(8.0);
                    let track_x = ctrl_x0 + val_w + gap;
                    let reset_x = ctrl_x1 - reset_w;
                    let track_w = (reset_x - gap - track_x).max(s(48.0));
                    let track_h = if style == MenuStyle::Game {
                        s(9.0).max(5.0)
                    } else {
                        s(6.0).max(4.0)
                    };
                    let track_rect = Rect::new(
                        track_x,
                        r.center_y() - track_h * 0.5,
                        track_w,
                        track_h,
                    );
                    let reset_rect = Rect::new(
                        reset_x,
                        r.center_y() - reset_h * 0.5,
                        reset_w,
                        reset_h,
                    );
                    sliders.push(SliderHitBox {
                        row_index: i,
                        row_rect: r,
                        track_rect,
                        reset_rect,
                        start_col: f32::from(*start_col),
                        end_col: f32::from(*end_col),
                        reset_col: f32::from(*reset_col),
                    });
                }
                _ => {
                    toggle_rects.push(None);
                }
            }
        }

        Some(Self {
            scale,
            canvas_w,
            canvas_h,
            origin_x,
            origin_y,
            shell,
            header,
            ribbon,
            left_card,
            right_inspector,
            right_advisor,
            right_status,
            footer,
            tab_rail,
            tab_rects,
            row_rects,
            toggle_rects,
            sliders,
        })
    }

    /// Converts normalized output cursor `[u, v]` in `[0, 1]` to canvas-local pixels.
    #[inline]
    pub(crate) fn cursor_to_local(&self, out_w: u32, out_h: u32, [u, v]: [f32; 2]) -> (f32, f32) {
        let px = u * out_w as f32;
        let py = v * out_h as f32;
        (px - self.origin_x, py - self.origin_y)
    }

    /// Hit-tests a normalized output cursor `[u, v]` against all interactive
    /// elements in the Tequila menu.
    pub(crate) fn hit_test(&self, out_w: u32, out_h: u32, cursor: [f32; 2]) -> Option<HitTarget> {
        let (lx, ly) = self.cursor_to_local(out_w, out_h, cursor);
        if !self.shell.contains(lx, ly) {
            return None;
        }
        for (i, rect) in self.tab_rects.iter().enumerate() {
            if rect.contains(lx, ly) {
                return Some(HitTarget::Tab(i));
            }
        }
        for slider in &self.sliders {
            if slider.reset_rect.contains(lx, ly) {
                return Some(HitTarget::SliderReset(slider.row_index));
            }
            let hit_track = Rect::new(
                slider.track_rect.x - 8.0 * self.scale,
                slider.row_rect.y,
                slider.track_rect.w + 16.0 * self.scale,
                slider.row_rect.h,
            );
            if hit_track.contains(lx, ly) {
                return Some(HitTarget::SliderTrack(slider.row_index));
            }
        }
        for (i, rect) in self.row_rects.iter().enumerate() {
            if rect.contains(lx, ly) {
                if self.toggle_rects.get(i).and_then(|o| *o).is_some_and(|t| t.contains(lx, ly)) {
                    return Some(HitTarget::Toggle(i));
                }
                return Some(HitTarget::Row(i));
            }
        }
        None
    }

    /// Maps normalized output cursor `[u, v]` onto the synthetic grid column
    /// expected by `larp_hle::settings::menu::fov` (`start_col..=end_col` for
    /// the slider track and `reset_col..reset_col+7` for the `[Reset]` pill).
    pub(crate) fn slider_column(
        &self,
        out_w: u32,
        out_h: u32,
        cursor: [f32; 2],
        dragging: bool,
    ) -> Option<f32> {
        let slider = self.sliders.first()?;
        let (lx, ly) = self.cursor_to_local(out_w, out_h, cursor);
        if !dragging && !(slider.row_rect.y..=slider.row_rect.bottom()).contains(&ly) {
            return None;
        }
        if !dragging && slider.reset_rect.contains(lx, ly) {
            return Some(slider.reset_col + 2.0);
        }
        let span = slider.track_rect.w.max(1.0);
        let t = (lx - slider.track_rect.x) / span;
        if !dragging {
            let pad_t = (8.0 * self.scale) / span;
            if t < -pad_t {
                return Some(slider.start_col - 4.0);
            }
            if t > 1.0 + pad_t {
                // In the gap between track and Reset pill (or past Reset): return
                // a value strictly outside both [start, end] and [reset, reset+7].
                return Some(if lx < slider.reset_rect.x {
                    (slider.end_col + slider.reset_col) * 0.5
                } else {
                    slider.reset_col + 12.0
                });
            }
            let clamped = t.clamp(0.0, 1.0);
            return Some(slider.start_col + clamped * (slider.end_col - slider.start_col));
        }
        Some(slider.start_col + t * (slider.end_col - slider.start_col))
    }
}

// ============================================================================
// Painted Glassmorphism Bento Renderer
// ============================================================================

/// Cached static shell backdrop (drop shadow, corner radial glows, header/footer
/// surfaces, specular glass border, and dividers) keyed by canvas geometry & theme.
/// Avoids recomputing millions of per-pixel SDF / radial-glow math on every hover,
/// navigation, or telemetry tick at 4K.
#[derive(Clone)]
struct BackdropCache {
    canvas_w: u32,
    canvas_h: u32,
    scale_bits: u32,
    theme_name: &'static str,
    style: MenuStyle,
    canvas: Canvas,
}

static BACKDROP_CACHE: std::sync::Mutex<Option<BackdropCache>> = std::sync::Mutex::new(None);

fn backdrop_canvas(layout: &MenuLayout, theme: &GlassTheme, style: MenuStyle) -> Canvas {
    let scale_bits = layout.scale.to_bits();
    let theme_name = theme.palette.name;
    {
        let guard = BACKDROP_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = guard.as_ref()
            && cached.canvas_w == layout.canvas_w
            && cached.canvas_h == layout.canvas_h
            && cached.scale_bits == scale_bits
            && cached.theme_name == theme_name
            && cached.style == style
        {
            return cached.canvas.clone();
        }
    }

    let mut canvas = Canvas::new(layout.canvas_w, layout.canvas_h);
    let s = layout.scale;

    match style {
        MenuStyle::Tequila => {
            // Same quiet shell as F9: translucent midnight glass, the horizon beam
            // on top and a hairline rim; hairlines mark the header and footer.
            super::tequila_perf::paint_shell(&mut canvas, layout.shell, s, theme, MENU_OPACITY);
            canvas.fill_hline(
                layout.shell.x + 1.0,
                layout.header.bottom().round(),
                layout.shell.w - 2.0,
                1.0,
                theme.divider,
            );
            canvas.fill_hline(
                layout.shell.x + 1.0,
                layout.footer.y.round(),
                layout.shell.w - 2.0,
                1.0,
                theme.divider,
            );
        }
        MenuStyle::Game => {
            // Authentic game matte dark obsidian backdrop (~92% alpha), sharp 3px
            // corners, subtle 1px hairline border. No neon beam, no corner glows.
            let r = (3.0 * s).max(2.0);
            canvas.drop_shadow_rounded_rect(
                layout.shell,
                r,
                10.0 * s,
                3.0 * s,
                [0, 0, 0],
                0.68,
            );
            canvas.fill_rounded_rect(layout.shell, r, [0x0a, 0x0b, 0x0f, 235]);
            canvas.stroke_rounded_rect(layout.shell, r, 1.0, [255, 255, 255, 34]);
            canvas.fill_hline(
                layout.shell.x + 1.0,
                layout.header.bottom().round(),
                layout.shell.w - 2.0,
                1.0,
                [255, 255, 255, 30],
            );
            canvas.fill_hline(
                layout.shell.x + 1.0,
                layout.footer.y.round(),
                layout.shell.w - 2.0,
                1.0,
                [255, 255, 255, 30],
            );
        }
    }

    let mut guard = BACKDROP_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(BackdropCache {
        canvas_w: layout.canvas_w,
        canvas_h: layout.canvas_h,
        scale_bits,
        theme_name,
        style,
        canvas: canvas.clone(),
    });
    canvas
}

/// Paints the full F10 In-Game Menu into a premultiplied RGBA [`Canvas`]
/// along with its computed [`MenuLayout`], using the default Tequila style.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn render_menu(
    model: &MenuModel,
    out_w: u32,
    out_h: u32,
    theme: &GlassTheme,
) -> Option<(Canvas, MenuLayout)> {
    render_menu_styled(model, out_w, out_h, theme, MenuStyle::Tequila)
}

/// Paints the full F10 In-Game Menu in the requested [`MenuStyle`].
pub(crate) fn render_menu_styled(
    model: &MenuModel,
    out_w: u32,
    out_h: u32,
    theme: &GlassTheme,
    style: MenuStyle,
) -> Option<(Canvas, MenuLayout)> {
    let layout = MenuLayout::compute_for_style(model, out_w, out_h, style)?;
    Some((paint_menu_styled(model, &layout, theme, style), layout))
}

// Repeated telemetry refreshes can reuse the parsed panel and its hit boxes.
// Panel equality includes every span, tone and band (including restart notices).
struct LiveMenu {
    source: Panel,
    size: (u32, u32),
    style: MenuStyle,
    model: MenuModel,
    layout: MenuLayout,
}

fn render_live_menu(
    panel: &Panel,
    w: u32,
    h: u32,
    theme: &GlassTheme,
    telemetry: TelemetrySnapshot,
) -> Option<(Canvas, MenuLayout)> {
    let style = super::menu_style();
    thread_local! {
        static LAST: std::cell::RefCell<Option<LiveMenu>> = const { std::cell::RefCell::new(None) };
    }
    LAST.with_borrow_mut(|slot| {
        if let Some(last) = slot.as_mut().filter(|last| last.source == *panel) {
            if last.size != (w, h) || last.style != style {
                last.layout = MenuLayout::compute_for_style(&last.model, w, h, style)?;
                last.size = (w, h);
                last.style = style;
            }
            last.model.telemetry = telemetry;
        } else {
            let model = MenuModel::from_panel(panel, telemetry)?;
            let layout = MenuLayout::compute_for_style(&model, w, h, style)?;
            *slot = Some(LiveMenu { source: panel.clone(), size: (w, h), style, model, layout });
        }
        let last = slot.as_ref()?;
        Some((paint_menu_styled(&last.model, &last.layout, theme, style), last.layout.clone()))
    })
}

fn paint_menu_styled(
    model: &MenuModel,
    layout: &MenuLayout,
    theme: &GlassTheme,
    style: MenuStyle,
) -> Canvas {
    match style {
        MenuStyle::Tequila => paint_menu(model, layout, theme),
        MenuStyle::Game => paint_game_menu(model, layout, theme),
    }
}

fn paint_menu(model: &MenuModel, layout: &MenuLayout, theme: &GlassTheme) -> Canvas {
    let mut canvas = backdrop_canvas(layout, theme, MenuStyle::Tequila);
    let p = &theme.palette;

    // 4. Header content: Chrome Tequila logo, active category title, live FPS readout.
    paint_header(&mut canvas, model, layout, theme);

    // 5. Compact Live Telemetry Ribbon.
    paint_telemetry_ribbon(&mut canvas, model, layout, theme);

    // 6. Left Glass Category Rail (scales cleanly for all 11+ categories).
    paint_category_rail(&mut canvas, model, layout, theme);

    // 7. Center Bento Card: Settings Rows.
    paint_settings_card(&mut canvas, model, layout, theme);

    // 8. Right Bento Column: Selected Inspector + Performance Advisor + Engine/Status.
    paint_inspector_card(&mut canvas, model, layout, theme);
    paint_advisor_card(&mut canvas, model, layout, theme);
    paint_status_card(&mut canvas, model, layout, theme);

    // 9. Bottom Control Hints Bar.
    paint_footer(&mut canvas, model, layout, theme, p.name);

    canvas
}

fn paint_category_rail(
    canvas: &mut Canvas,
    model: &MenuModel,
    layout: &MenuLayout,
    theme: &GlassTheme,
) {
    let s = layout.scale;
    let p = &theme.palette;
    let rail = layout.tab_rail;
    let rail_r = metrics::RADIUS_CARD * s;
    draw_glass_card(canvas, rail, rail_r, theme);

    // Eyebrow header
    let head_h = 38.0 * s;
    let eye_font = 10.5 * s;
    let categories_label = super::tr("menu.f10.categories", "CATEGORIES");
    let (_, eh) = Canvas::measure_text(FontStyle::UiBold, eye_font, categories_label);
    canvas.draw_text(
        rail.x + 16.0 * s,
        rail.y + head_h * 0.5 - eh * 0.5,
        FontStyle::UiBold,
        eye_font,
        rgba(p.fg_subtle, 240),
        TextAlign::Left,
        categories_label,
    );
    canvas.fill_hline(
        rail.x + 10.0 * s,
        rail.y + head_h,
        rail.w - 20.0 * s,
        1.0,
        theme.divider,
    );

    let tab_font = 13.0 * s;
    for (i, (name, &rect)) in model.tabs.iter().zip(&layout.tab_rects).enumerate() {
        let active = i == model.active_tab;
        let hovered = model.hovered_tab == Some(i) && !active;
        let r = metrics::RADIUS_TILE * s;
        if active {
            canvas.fill_rounded_rect_grad_h(
                rect,
                r,
                rgba(theme.accent_primary, if theme.is_light { 34 } else { 52 }),
                rgba(theme.active_tab_end, if theme.is_light { 20 } else { 32 }),
            );
            let bar_w = 3.5 * s;
            let bar_h = rect.h - 10.0 * s;
            canvas.fill_rounded_rect_grad_v(
                Rect::new(rect.x + 2.0 * s, rect.center_y() - bar_h * 0.5, bar_w, bar_h),
                bar_w * 0.5,
                rgba(theme.accent_primary, 255),
                rgba(theme.accent_warm, 255),
            );
        } else if hovered {
            canvas.fill_rounded_rect(rect, r, theme.row_hover);
        }

        let style = if active { FontStyle::UiBold } else { FontStyle::UiSemi };
        let fg = if active {
            p.fg
        } else if hovered {
            p.text()
        } else {
            p.fg_muted
        };
        let (_, th) = Canvas::measure_text(style, tab_font, name);
        canvas.draw_text_ellipsis(
            rect.x + 14.0 * s,
            rect.center_y() - th * 0.5,
            (rect.w - 22.0 * s).max(20.0),
            style,
            tab_font,
            rgba(fg, 255),
            name,
        );
    }
}

fn paint_header(canvas: &mut Canvas, model: &MenuModel, layout: &MenuLayout, theme: &GlassTheme) {
    let s = layout.scale;
    let p = &theme.palette;
    let cy = layout.header.center_y() + 1.0 * s;

    // Chrome Tequila script logo.
    let logo_h = 40.0 * s;
    let logo_w = logo_h * (TEQUILA_LOGO_W as f32 / TEQUILA_LOGO_H as f32);
    let logo_rect = Rect::new(layout.shell.x + 22.0 * s, cy - logo_h * 0.5, logo_w, logo_h);
    canvas.draw_premul_rgba_bilinear(logo_rect, TEQUILA_LOGO_W, TEQUILA_LOGO_H, tequila_logo_pixels());

    // Active category breadcrumb beside logo (all 11 categories live in the left glass rail).
    if let Some(active_name) = model.tabs.get(model.active_tab) {
        let sep_x = logo_rect.right() + 18.0 * s;
        canvas.fill_hline(sep_x, cy - 11.0 * s, 1.0, 22.0 * s, theme.divider);
        let crumb_font = 11.0 * s;
        let settings_label = super::tr("menu.f10.settings_upper", "SETTINGS");
        let (_, ch) = Canvas::measure_text(FontStyle::UiBold, crumb_font, settings_label);
        canvas.draw_text(
            sep_x + 16.0 * s,
            cy - ch - 1.5 * s,
            FontStyle::UiBold,
            crumb_font,
            rgba(p.fg_subtle, 235),
            TextAlign::Left,
            settings_label,
        );
        let active_font = 16.5 * s;
        let active_upper = active_name.to_uppercase();
        let (_, ah) = Canvas::measure_text(FontStyle::Display, active_font, &active_upper);
        canvas.draw_text(
            sep_x + 16.0 * s,
            cy + 1.5 * s - ah * 0.08,
            FontStyle::Display,
            active_font,
            rgba(p.fg, 255),
            TextAlign::Left,
            &active_upper,
        );
    }

    // Live FPS and frame time on the right, as plain text.
    let right = layout.shell.right() - 24.0 * s;
    match (model.telemetry.fps, model.telemetry.frame_ms) {
        (Some(fps), Some(ms)) => {
            let ms_txt = draw_text!("{ms:.1} ms");
            let ms_font = 12.5 * s;
            let (mw, mh) = Canvas::measure_text(FontStyle::Numeric, ms_font, &ms_txt);
            canvas.draw_text(right, cy - mh * 0.5, FontStyle::Numeric, ms_font, rgba(p.fg_muted, 245), TextAlign::Right, &ms_txt);
            let unit_font = 10.5 * s;
            let (uw, uh) = Canvas::measure_text(FontStyle::UiBold, unit_font, "FPS");
            let unit_x = right - mw - 14.0 * s - uw;
            let unit_rgb = if theme.is_light { p.accent } else { theme.accent_primary };
            let fps_txt = draw_text!("{fps:.0}");
            let fps_font = 20.0 * s;
            let (_, fh) = Canvas::measure_text(FontStyle::Numeric, fps_font, &fps_txt);
            let fps_y = cy - fh * 0.5;
            canvas.draw_text(unit_x, fps_y + fh - uh - 3.0 * s, FontStyle::UiBold, unit_font, rgba(unit_rgb, 255), TextAlign::Left, "FPS");
            canvas.draw_text(unit_x - 5.0 * s, fps_y, FontStyle::Numeric, fps_font, rgba(p.fg, 255), TextAlign::Right, &fps_txt);
        }
        _ => {
            let settings_label = super::tr("menu.f10.title", "Settings");
            let (_, th) = Canvas::measure_text(FontStyle::UiSemi, 12.0 * s, settings_label);
            canvas.draw_text(right, cy - th * 0.5, FontStyle::UiSemi, 12.0 * s, rgba(p.fg_muted, 240), TextAlign::Right, settings_label);
        }
    }
}

fn paint_telemetry_ribbon(
    canvas: &mut Canvas,
    model: &MenuModel,
    layout: &MenuLayout,
    theme: &GlassTheme,
) {
    let s = layout.scale;
    let p = &theme.palette;
    let rib = layout.ribbon;
    let pill_h = 28.0 * s;
    let py = rib.center_y() - pill_h * 0.5;
    let mut x = rib.x;
    let gap = 8.0 * s;
    let font_lbl = 11.5 * s;
    let font_val = 12.5 * s;

    // 1. VRAM Pill with inline progress bar.
    if let (Some(used), Some(budget)) = (model.telemetry.vram_used_gb, model.telemetry.vram_budget_gb) {
        let ratio = if budget > 0.0 { (used / budget).clamp(0.0, 1.0) } else { 0.0 };
        let val_txt = draw_text!("{used:.1} / {budget:.1} GB");
        let (lw, lh) = Canvas::measure_text(FontStyle::UiSemi, font_lbl, "VRAM");
        let (vw, vh) = Canvas::measure_text(FontStyle::Numeric, font_val, &val_txt);
        let bar_w = 56.0 * s;
        let pill_w = 12.0 * s + lw + 7.0 * s + vw + 10.0 * s + bar_w + 12.0 * s;
        let rect = Rect::new(x - 12.0 * s, py, pill_w, pill_h);

        let mut cx = rect.x + 12.0 * s;
        canvas.draw_text(
            cx,
            rect.center_y() - lh * 0.5,
            FontStyle::UiSemi,
            font_lbl,
            rgba(p.fg_muted, 255),
            TextAlign::Left,
            "VRAM",
        );
        cx += lw + 7.0 * s;
        let val_rgb = p.fg;
        canvas.draw_text(
            cx,
            rect.center_y() - vh * 0.5,
            FontStyle::Numeric,
            font_val,
            rgba(val_rgb, 255),
            TextAlign::Left,
            &val_txt,
        );
        cx += vw + 10.0 * s;
        // Single-colour VRAM meter (no value thresholds).
        let meter_h = metrics::METER_H * s;
        canvas.draw_progress_bar(
            Rect::new(cx, rect.center_y() - meter_h * 0.5, bar_w, meter_h),
            ratio,
            theme.metric,
            theme.metric,
            theme.meter_track,
        );
        x += pill_w + gap;
    }

    // 2. Output / Resolution pill.
    if let Some(out) = &model.telemetry.output_label {
        x += draw_status_chip(
            canvas,
            x,
            py,
            pill_h,
            s,
            theme.accent_cool,
            out,
            theme,
            false,
        ) + gap;
    }

    // 3. Upscaler pill.
    if let Some(up) = &model.telemetry.upscaler_badge {
        x += draw_status_chip(
            canvas,
            x,
            py,
            pill_h,
            s,
            theme.accent_primary,
            up,
            theme,
            false,
        ) + gap;
    }

    // 4. RT / RR / NR badge pill.
    if let Some(rt) = &model.telemetry.rt_badge {
        x += draw_status_chip(canvas, x, py, pill_h, s, p.ok, rt, theme, true) + gap;
    }

    // 5. Frame Gen badge pill.
    if let Some(fg) = &model.telemetry.fg_badge {
        x += draw_status_chip(canvas, x, py, pill_h, s, theme.accent_primary, fg, theme, true)
            + gap;
    }

    // 6. HDR10 badge pill.
    if let Some(hdr) = &model.telemetry.hdr_badge {
        x += draw_status_chip(canvas, x, py, pill_h, s, theme.accent_warm, hdr, theme, true)
            + gap;
    }

    // Right-aligned GPU Busy chip (if room remains cleanly).
    if let Some(busy) = model.telemetry.gpu_busy {
        let txt = draw_text!("GPU {busy:.0}%");
        let dot = theme.metric;
        let (tw, _) = Canvas::measure_text(FontStyle::Numeric, 12.0 * s, &txt);
        let chip_w = tw + 34.0 * s;
        let rx = rib.right() - chip_w;
        if rx > x + 8.0 * s {
            draw_status_chip(canvas, rx, py, pill_h, s, dot, &txt, theme, false);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_status_chip(
    canvas: &mut Canvas,
    x: f32,
    y: f32,
    h: f32,
    s: f32,
    dot_rgb: [u8; 3],
    label: &str,
    theme: &GlassTheme,
    tinted: bool,
) -> f32 {
    let font = 12.0 * s;
    let (tw, th) = Canvas::measure_text(FontStyle::Numeric, font, label);
    let w = 12.0 * s + 6.0 * s + 7.0 * s + tw + 12.0 * s;
    let rect = Rect::new(x, y, w, h);
    let _ = tinted;
    let dot_x = rect.x + 12.0 * s;
    canvas.fill_circle(dot_x, rect.center_y(), 3.0 * s, rgba(dot_rgb, 255));
    let fg = theme.palette.fg;
    canvas.draw_text(
        dot_x + 9.0 * s,
        rect.center_y() - th * 0.5,
        FontStyle::Numeric,
        font,
        rgba(fg, 255),
        TextAlign::Left,
        label,
    );
    w
}

fn draw_glass_card(canvas: &mut Canvas, rect: Rect, radius: f32, theme: &GlassTheme) {
    use super::tequila_perf::faded;
    canvas.fill_rounded_rect(rect, radius, faded(theme.card_bottom, 0.45));
}

fn paint_settings_card(
    canvas: &mut Canvas,
    model: &MenuModel,
    layout: &MenuLayout,
    theme: &GlassTheme,
) {
    let s = layout.scale;
    let p = &theme.palette;
    let card = layout.left_card;
    let card_r = metrics::RADIUS_CARD * s;
    draw_glass_card(canvas, card, card_r, theme);

    // Card header bar.
    let head_h = 44.0 * s;
    let active_name = model
        .tabs
        .get(model.active_tab)
        .map_or_else(|| super::tr("menu.f10.settings_upper", "SETTINGS"), String::as_str);
    let title_upper = active_name.to_uppercase();
    let head_font = 11.5 * s;
    let sub_font = 12.0 * s;
    let (_, hh) = Canvas::measure_text(FontStyle::UiBold, head_font, &title_upper);
    let title_x = card.x + 18.0 * s;
    let title_w = canvas.draw_text(
        title_x,
        card.y + head_h * 0.5 - hh * 0.5,
        FontStyle::UiBold,
        head_font,
        rgba(theme.accent_primary, 255),
        TextAlign::Left,
        &title_upper,
    );

    // Item counter pill on right of card header.
    let count_txt = draw_text!("{} / {}", model.cursor_one_based, model.total_items.max(1));
    let (cw, ch) = Canvas::measure_text(FontStyle::Numeric, 11.5 * s, &count_txt);
    let count_pill_w = cw + 18.0 * s;
    let count_pill_h = 22.0 * s;
    let count_rect = Rect::new(
        card.right() - 16.0 * s - count_pill_w,
        card.y + (head_h - count_pill_h) * 0.5,
        count_pill_w,
        count_pill_h,
    );
    canvas.draw_text(
        count_rect.right(),
        count_rect.center_y() - ch * 0.5,
        FontStyle::Numeric,
        11.5 * s,
        rgba(p.fg_subtle, 255),
        TextAlign::Right,
        &count_txt,
    );

    // Subtle page subtitle between title and counter.
    if !model.page_subtitle.is_empty() {
        let sub_x = title_x + title_w + 14.0 * s;
        let sub_max_w = (count_rect.x - 14.0 * s - sub_x).max(0.0);
        if sub_max_w > 40.0 * s {
            let (_, sh) = Canvas::measure_text(FontStyle::Ui, sub_font, &model.page_subtitle);
            canvas.fill_circle(
                sub_x - 7.0 * s,
                card.y + head_h * 0.5,
                1.5 * s,
                rgba(p.fg_subtle, 180),
            );
            canvas.draw_text_ellipsis(
                sub_x,
                card.y + head_h * 0.5 - sh * 0.5,
                sub_max_w,
                FontStyle::Ui,
                sub_font,
                rgba(p.fg_muted, 225),
                &model.page_subtitle,
            );
        }
    }

    canvas.fill_hline(
        card.x + 12.0 * s,
        card.y + head_h,
        card.w - 24.0 * s,
        1.0,
        theme.divider,
    );

    // Setting rows.
    let label_font = 14.0 * s;
    let val_font = 13.0 * s;
    let when_font = 11.0 * s;
    let mut slider_iter = layout.sliders.iter();

    for (i, (row, &rect)) in model.rows.iter().zip(&layout.row_rects).enumerate() {
        let row_r = metrics::RADIUS_TILE * s;
        if row.selected {
            canvas.fill_rounded_rect(rect, row_r, rgba(theme.accent_primary, if theme.is_light { 18 } else { 24 }));
            // Left vertical Sunset pink->amber active bar.
            let bar_w = 3.5 * s;
            let bar_h = rect.h - 10.0 * s;
            canvas.fill_rounded_rect_grad_v(
                Rect::new(rect.x + 2.0 * s, rect.center_y() - bar_h * 0.5, bar_w, bar_h),
                bar_w * 0.5,
                rgba(theme.accent_primary, 255),
                rgba(theme.accent_warm, 255),
            );
        } else if row.hovered {
            canvas.fill_rounded_rect(rect, row_r, theme.row_hover);
        }

        // Setting Label (left column).
        let label_x = rect.x + 14.0 * s;
        let ctrl_x0 = rect.x + rect.w * 0.44;
        let ctrl_x1 = rect.x + rect.w * 0.855;
        let label_max_w = (ctrl_x0 - label_x - 10.0 * s).max(20.0);
        let label_style = if row.selected { FontStyle::UiSemi } else { FontStyle::Ui };
        let label_rgb = if row.selected { p.fg } else { p.text() };
        let (_, lh) = Canvas::measure_text(label_style, label_font, &row.label);
        canvas.draw_text_ellipsis(
            label_x,
            rect.center_y() - lh * 0.5,
            label_max_w,
            label_style,
            label_font,
            rgba(label_rgb, 255),
            &row.label,
        );

        // Control Widget (middle-right column).
        match &row.control {
            RowControl::Toggle { on, is_default } => {
                if let Some(sw_rect) = layout.toggle_rects.get(i).and_then(|o| *o) {
                    canvas.draw_pill_switch(sw_rect, *on, row.selected, theme);
                    let state_txt = if *on { "ON" } else { "OFF" };
                    let state_rgb = if *on {
                        if theme.is_light { p.ok } else { p.fg }
                    } else {
                        p.fg_muted
                    };
                    let (stw, sth) = Canvas::measure_text(FontStyle::Numeric, 11.5 * s, state_txt);
                    let st_x = sw_rect.x - 10.0 * s - stw;
                    canvas.draw_text(
                        st_x,
                        rect.center_y() - sth * 0.5,
                        FontStyle::Numeric,
                        11.5 * s,
                        rgba(state_rgb, 255),
                        TextAlign::Left,
                        state_txt,
                    );
                    if *is_default {
                        let def_txt = "default";
                        let (_, dh) = Canvas::measure_text(FontStyle::Ui, 11.0 * s, def_txt);
                        canvas.draw_text(
                            st_x - 8.0 * s,
                            rect.center_y() - dh * 0.5,
                            FontStyle::Ui,
                            11.0 * s,
                            rgba(blend(p.fg_muted, p.fg_subtle, 0.40), 235),
                            TextAlign::Right,
                            def_txt,
                        );
                    }
                }
            }
            RowControl::Slider {
                value_text,
                fraction,
                reset_enabled,
                ..
            } => {
                if let Some(sl) = slider_iter.next() {
                    // Value pill on left of slider track
                    let val_pill = Rect::new(
                        ctrl_x0,
                        rect.center_y() - 11.5 * s,
                        84.0 * s,
                        23.0 * s,
                    );
                    let (vw, vh) = Canvas::measure_text(FontStyle::Numeric, 12.0 * s, value_text);
                    // A value wider than its place grows to the left, away from the track.
                    canvas.draw_text(
                        val_pill.right() - val_pill.w.max(vw) * 0.5,
                        val_pill.center_y() - vh * 0.5,
                        FontStyle::Numeric,
                        12.0 * s,
                        rgba(theme.accent_primary, 255),
                        TextAlign::Center,
                        value_text,
                    );

                    // Tactile rounded slider
                    canvas.draw_slider(sl.track_rect, *fraction, row.selected, theme);

                    // Clickable [Reset] pill
                    let rr = sl.reset_rect;
                    canvas.fill_rounded_rect(
                        rr,
                        rr.h * 0.5,
                        super::tequila_perf::faded(if *reset_enabled { theme.border_card } else { theme.divider }, 0.6),
                    );
                    let reset_label = super::tr("menu.f10.hint.reset", "Reset");
                    let (_, rh) = Canvas::measure_text(FontStyle::UiSemi, 11.0 * s, reset_label);
                    canvas.draw_text(
                        rr.x + rr.w * 0.5,
                        rr.center_y() - rh * 0.5,
                        FontStyle::UiSemi,
                        11.0 * s,
                        rgba(if *reset_enabled { p.fg } else { p.fg_subtle }, 240),
                        TextAlign::Center,
                        reset_label,
                    );
                }
            }
            RowControl::SegmentedEdit { value } => {
                let pill_h = 25.0 * s;
                let max_w = (ctrl_x1 - ctrl_x0).max(80.0 * s);
                let (vw, vh) = Canvas::measure_text(FontStyle::UiBold, val_font, value);
                let pill_w = (vw + 54.0 * s).clamp(112.0 * s, max_w);
                let pill = Rect::new(ctrl_x1 - pill_w, rect.center_y() - pill_h * 0.5, pill_w, pill_h);
                canvas.fill_rounded_rect_grad_h(
                    pill,
                    pill_h * 0.5,
                    rgba(theme.accent_primary, if theme.is_light { 30 } else { 54 }),
                    rgba(theme.accent_warm, if theme.is_light { 24 } else { 44 }),
                );
                let chev_size = 7.5 * s;
                canvas.draw_chevron(
                    pill.x + 14.0 * s,
                    pill.center_y(),
                    chev_size,
                    false,
                    1.6 * s,
                    rgba(theme.accent_warm, 255),
                );
                canvas.draw_chevron(
                    pill.right() - 14.0 * s,
                    pill.center_y(),
                    chev_size,
                    true,
                    1.6 * s,
                    rgba(theme.accent_warm, 255),
                );
                let inner_max = (pill.w - 42.0 * s).max(16.0);
                let (tw, _) = Canvas::measure_text(FontStyle::UiBold, val_font, value);
                if tw <= inner_max {
                    canvas.draw_text(
                        pill.x + pill.w * 0.5,
                        pill.center_y() - vh * 0.5,
                        FontStyle::UiBold,
                        val_font,
                        rgba(p.fg, 255),
                        TextAlign::Center,
                        value,
                    );
                } else {
                    canvas.draw_text_ellipsis(
                        pill.x + 22.0 * s,
                        pill.center_y() - vh * 0.5,
                        inner_max,
                        FontStyle::UiBold,
                        val_font,
                        rgba(p.fg, 255),
                        value,
                    );
                }
            }
            RowControl::RebindListening { prompt } => {
                let pill_h = 24.0 * s;
                let pill_w = (ctrl_x1 - ctrl_x0).min(196.0 * s);
                let pill = Rect::new(ctrl_x1 - pill_w, rect.center_y() - pill_h * 0.5, pill_w, pill_h);
                canvas.fill_rounded_rect(pill, pill_h * 0.5, rgba(p.warn, 38));
                let (_, vh) = Canvas::measure_text(FontStyle::UiSemi, 12.0 * s, prompt);
                canvas.draw_text(
                    pill.x + pill.w * 0.5,
                    pill.center_y() - vh * 0.5,
                    FontStyle::UiSemi,
                    12.0 * s,
                    rgba(p.warn, 255),
                    TextAlign::Center,
                    prompt,
                );
            }
            RowControl::EnvLocked { value } => {
                let pill_h = 23.0 * s;
                let max_w = (ctrl_x1 - ctrl_x0).max(60.0 * s);
                let (vw, vh) = Canvas::measure_text(FontStyle::UiSemi, 12.5 * s, value);
                let pill_w = (vw + 34.0 * s).min(max_w);
                let pill = Rect::new(ctrl_x1 - pill_w, rect.center_y() - pill_h * 0.5, pill_w, pill_h);
                let pill_r = metrics::RADIUS_INNER * s;
                canvas.fill_rounded_rect(pill, pill_r, rgba(p.warn, if theme.is_light { 24 } else { 32 }));
                canvas.fill_circle(pill.x + 11.0 * s, pill.center_y(), 2.8 * s, rgba(p.warn, 255));
                canvas.draw_text_ellipsis(
                    pill.x + 19.0 * s,
                    pill.center_y() - vh * 0.5,
                    (pill.w - 28.0 * s).max(10.0),
                    FontStyle::UiSemi,
                    12.5 * s,
                    rgba(p.warn, 255),
                    value,
                );
            }
            RowControl::Choice { value } => {
                let pill_h = 23.0 * s;
                let max_w = (ctrl_x1 - ctrl_x0).max(60.0 * s);
                let style = if row.selected { FontStyle::UiSemi } else { FontStyle::Ui };
                let (vw, vh) = Canvas::measure_text(style, val_font, value);
                let pill_w = (vw + 24.0 * s).clamp(58.0 * s, max_w);
                let pill = Rect::new(ctrl_x1 - pill_w, rect.center_y() - pill_h * 0.5, pill_w, pill_h);
                if row.selected {
                    canvas.fill_rounded_rect(pill, metrics::RADIUS_INNER * s, super::tequila_perf::faded(theme.border_focus, 0.22));
                }
                let val_rgb = if row.selected { p.fg } else { blend(p.fg, p.fg_muted, 0.25) };
                if vw <= pill.w - 18.0 * s {
                    canvas.draw_text(
                        pill.x + pill.w * 0.5,
                        pill.center_y() - vh * 0.5,
                        style,
                        val_font,
                        rgba(val_rgb, 255),
                        TextAlign::Center,
                        value,
                    );
                } else {
                    canvas.draw_text_ellipsis(
                        pill.x + 10.0 * s,
                        pill.center_y() - vh * 0.5,
                        (pill.w - 18.0 * s).max(10.0),
                        style,
                        val_font,
                        rgba(val_rgb, 255),
                        value,
                    );
                }
            }
        }

        // Right-aligned timing micro-badge (`now`, `resets`, `next start`, `env`, `rebind`).
        if !row.when_text.is_empty() {
            let (short_when, dot_rgb) = compact_when(&row.when_text, row.when_tone, theme);
            let (ww, wh) = Canvas::measure_text(FontStyle::UiSemi, when_font, short_when);
            let wx = rect.right() - 10.0 * s;
            let text_left = wx - ww;
            canvas.draw_text(
                wx,
                rect.center_y() - wh * 0.5,
                FontStyle::UiSemi,
                when_font,
                rgba(
                    if row.selected { dot_rgb } else { blend(dot_rgb, p.fg_muted, 0.35) },
                    245,
                ),
                TextAlign::Right,
                short_when,
            );
            canvas.fill_circle(
                text_left - 8.5 * s,
                rect.center_y(),
                2.3 * s,
                rgba(dot_rgb, 235),
            );
        }
    }

    // Slim rounded scrollbar track + thumb when the page scrolls past VISIBLE_ROWS.
    if model.total_items > VISIBLE_ROWS {
        let track_x = card.right() - 8.5 * s;
        let track_y = card.y + head_h + 10.0 * s;
        let track_h = card.bottom() - 12.0 * s - track_y;
        let track_w = 3.5 * s;
        canvas.fill_rounded_rect(
            Rect::new(track_x, track_y, track_w, track_h),
            track_w * 0.5,
            theme.divider,
        );
        let visible_frac = (VISIBLE_ROWS as f32 / model.total_items as f32).clamp(0.14, 1.0);
        let thumb_h = (track_h * visible_frac).max(24.0 * s);
        let max_scroll = model.total_items.saturating_sub(VISIBLE_ROWS).max(1) as f32;
        let pos_frac = (model.scroll_top as f32 / max_scroll).clamp(0.0, 1.0);
        let thumb_y = track_y + (track_h - thumb_h) * pos_frac;
        canvas.fill_rounded_rect_grad_v(
            Rect::new(track_x, thumb_y, track_w, thumb_h),
            track_w * 0.5,
            rgba(theme.accent_primary, 220),
            rgba(theme.accent_warm, 220),
        );
    }
}

// ============================================================================
// Authentic game "Game Style" Monochrome Pause / Settings Menu Theme
// ============================================================================

const GAME_CARD_BG: [u8; 4] = [0x0f, 0x11, 0x17, 224];
const GAME_BORDER: [u8; 4] = [255, 255, 255, 30];
const GAME_HAIRLINE: [u8; 4] = [255, 255, 255, 20];
const GAME_BAR_BG: [u8; 4] = [0xf4, 0xf5, 0xf7, 255];
const GAME_BAR_INK: [u8; 3] = [0x0b, 0x0c, 0x10];
const GAME_FG: [u8; 3] = [0xf4, 0xf5, 0xf7];
const GAME_MUTED: [u8; 3] = [0xac, 0xb2, 0xbe];
const GAME_SUBTLE: [u8; 3] = [0x76, 0x7c, 0x88];
const GAME_HOVER: [u8; 4] = [255, 255, 255, 26];
const GAME_KEYCAP_BG: [u8; 4] = [0x1c, 0x1f, 0x26, 240];
const GAME_KEYCAP_BORDER: [u8; 4] = [255, 255, 255, 48];

fn game_card(canvas: &mut Canvas, rect: Rect, s: f32) {
    let r = (2.5 * s).max(2.0);
    canvas.fill_rounded_rect(rect, r, GAME_CARD_BG);
    canvas.stroke_rounded_rect(rect, r, 1.0, GAME_BORDER);
}

fn game_when_label<'a>(raw: &'a str) -> &'a str {
    let tr = super::tr;
    match raw.trim().to_ascii_lowercase().as_str() {
        "now" => tr("menu.f10.timing.live_upper", "LIVE"),
        "now, resets" => tr("menu.f10.timing.reset_upper", "RESET"),
        "next start" => tr("menu.f10.timing.restart_upper", "RESTART"),
        "environment" => tr("menu.f10.timing.env_upper", "ENV"),
        "rebind" => tr("menu.f10.timing.rebind_upper", "REBIND"),
        "listening" => tr("menu.f10.timing.listen_upper", "LISTEN"),
        "active" => tr("menu.f10.badge.active", "active"),
        "ready" => tr("menu.f10.badge.ready", "ready"),
        "paused" => tr("menu.f10.badge.paused", "paused"),
        "inactive" => tr("menu.f10.badge.inactive", "inactive"),
        "off" => tr("menu.f10.badge.off", "off"),
        _ => raw.trim(),
    }
}

fn paint_game_menu(model: &MenuModel, layout: &MenuLayout, theme: &GlassTheme) -> Canvas {
    let mut canvas = backdrop_canvas(layout, theme, MenuStyle::Game);
    paint_game_header(&mut canvas, model, layout);
    paint_game_status_strip(&mut canvas, model, layout);
    paint_game_category_rail(&mut canvas, model, layout);
    paint_game_settings_list(&mut canvas, model, layout);
    paint_game_inspector(&mut canvas, model, layout);
    paint_game_advisor(&mut canvas, model, layout);
    paint_game_status(&mut canvas, model, layout);
    paint_game_footer(&mut canvas, model, layout);
    canvas
}

fn paint_game_header(canvas: &mut Canvas, model: &MenuModel, layout: &MenuLayout) {
    let s = layout.scale;
    let cy = layout.header.center_y();
    let left_x = layout.shell.x + 22.0 * s;

    let title_font = 21.0 * s;
    let settings_label = super::tr("menu.f10.settings_upper", "SETTINGS");
    let (tw, th) = Canvas::measure_text(FontStyle::Display, title_font, settings_label);
    canvas.draw_text(
        left_x,
        cy - th * 0.5,
        FontStyle::Display,
        title_font,
        rgba(GAME_FG, 255),
        TextAlign::Left,
        settings_label,
    );

    if let Some(active) = model.tabs.get(model.active_tab) {
        let sep_x = left_x + tw + 16.0 * s;
        canvas.fill_hline(sep_x, cy - 10.0 * s, 1.0, 20.0 * s, GAME_BORDER);
        let cat_upper = active.to_uppercase();
        let cat_font = 13.5 * s;
        let (_, ch) = Canvas::measure_text(FontStyle::UiBold, cat_font, &cat_upper);
        canvas.draw_text(
            sep_x + 16.0 * s,
            cy - ch * 0.5,
            FontStyle::UiBold,
            cat_font,
            rgba(GAME_MUTED, 255),
            TextAlign::Left,
            &cat_upper,
        );
    }

    // Minimal monochrome FPS / frame-time / VRAM readout on right.
    let mut rx = layout.shell.right() - 22.0 * s;
    if let (Some(used), Some(budget)) = (model.telemetry.vram_used_gb, model.telemetry.vram_budget_gb) {
        let vram_txt = draw_text!("VRAM  {used:.1}/{budget:.1} GB");
        let font = 11.5 * s;
        let (vw, vh) = Canvas::measure_text(FontStyle::Numeric, font, &vram_txt);
        canvas.draw_text(rx, cy - vh * 0.5, FontStyle::Numeric, font, rgba(GAME_MUTED, 240), TextAlign::Right, &vram_txt);
        rx -= vw + 18.0 * s;
        canvas.fill_hline(rx, cy - 8.0 * s, 1.0, 16.0 * s, GAME_BORDER);
        rx -= 16.0 * s;
    }
    if let (Some(fps), Some(ms)) = (model.telemetry.fps, model.telemetry.frame_ms) {
        let ms_txt = draw_text!("{ms:.1} MS");
        let (mw, mh) = Canvas::measure_text(FontStyle::Numeric, 11.0 * s, &ms_txt);
        canvas.draw_text(rx, cy - mh * 0.5, FontStyle::Numeric, 11.0 * s, rgba(GAME_SUBTLE, 240), TextAlign::Right, &ms_txt);
        rx -= mw + 12.0 * s;
        let fps_txt = draw_text!("{fps:.0} FPS");
        let (_, fh) = Canvas::measure_text(FontStyle::Numeric, 14.0 * s, &fps_txt);
        canvas.draw_text(rx, cy - fh * 0.5, FontStyle::Numeric, 14.0 * s, rgba(GAME_FG, 255), TextAlign::Right, &fps_txt);
    }
}

fn paint_game_status_strip(canvas: &mut Canvas, model: &MenuModel, layout: &MenuLayout) {
    let s = layout.scale;
    let rib = layout.ribbon;
    let cy = rib.center_y();
    let mut x = rib.x + 2.0 * s;
    let font = 11.0 * s;

    let mut chips: smallvec::SmallVec<[String; 6]> = smallvec::SmallVec::new();
    if let Some(out) = &model.telemetry.output_label {
        chips.push(out.to_ascii_uppercase());
    }
    if let Some(up) = &model.telemetry.upscaler_badge {
        chips.push(up.to_ascii_uppercase());
    }
    if let Some(rt) = &model.telemetry.rt_badge {
        chips.push(rt.to_ascii_uppercase());
    }
    if let Some(fg) = &model.telemetry.fg_badge {
        chips.push(fg.to_ascii_uppercase());
    }
    if let Some(hdr) = &model.telemetry.hdr_badge {
        chips.push(hdr.to_ascii_uppercase());
    }

    for (idx, chip) in chips.iter().enumerate() {
        if idx > 0 {
            canvas.fill_hline(x, cy - 5.5 * s, 1.0, 11.0 * s, GAME_BORDER);
            x += 12.0 * s;
        }
        let (cw, ch) = Canvas::measure_text(FontStyle::Numeric, font, chip);
        canvas.draw_text(x, cy - ch * 0.5, FontStyle::Numeric, font, rgba(GAME_MUTED, 235), TextAlign::Left, chip);
        x += cw + 12.0 * s;
    }

    if let Some(busy) = model.telemetry.gpu_busy {
        let gpu_txt = draw_text!("GPU {busy:.0}%");
        let (_, gh) = Canvas::measure_text(FontStyle::Numeric, font, &gpu_txt);
        canvas.draw_text(
            rib.right() - 2.0 * s,
            cy - gh * 0.5,
            FontStyle::Numeric,
            font,
            rgba(GAME_FG, 240),
            TextAlign::Right,
            &gpu_txt,
        );
    }
}

fn paint_game_category_rail(canvas: &mut Canvas, model: &MenuModel, layout: &MenuLayout) {
    let s = layout.scale;
    let rail = layout.tab_rail;
    game_card(canvas, rail, s);

    let head_h = 38.0 * s;
    let categories_label = super::tr("menu.f10.categories", "CATEGORIES");
    let (_, eh) = Canvas::measure_text(FontStyle::UiBold, 10.5 * s, categories_label);
    canvas.draw_text(
        rail.x + 14.0 * s,
        rail.y + head_h * 0.5 - eh * 0.5,
        FontStyle::UiBold,
        10.5 * s,
        rgba(GAME_SUBTLE, 255),
        TextAlign::Left,
        categories_label,
    );
    canvas.fill_hline(rail.x + 1.0, rail.y + head_h, rail.w - 2.0, 1.0, GAME_BORDER);

    let tab_font = 12.0 * s;
    for (i, (name, &rect)) in model.tabs.iter().zip(&layout.tab_rects).enumerate() {
        let active = i == model.active_tab;
        let hovered = model.hovered_tab == Some(i) && !active;
        let r = (2.0 * s).max(1.5);
        if active {
            canvas.fill_rounded_rect(rect, r, GAME_BAR_BG);
        } else if hovered {
            canvas.fill_rounded_rect(rect, r, GAME_HOVER);
        } else if i + 1 < model.tabs.len() {
            canvas.fill_hline(rect.x + 6.0 * s, rect.bottom() + 1.0, rect.w - 12.0 * s, 1.0, GAME_HAIRLINE);
        }

        let upper = name.to_uppercase();
        let style = if active { FontStyle::UiBold } else { FontStyle::UiSemi };
        let fg = if active { GAME_BAR_INK } else if hovered { GAME_FG } else { GAME_MUTED };
        let (_, th) = Canvas::measure_text(style, tab_font, &upper);
        canvas.draw_text_ellipsis(
            rect.x + 12.0 * s,
            rect.center_y() - th * 0.5,
            (rect.w - 20.0 * s).max(20.0),
            style,
            tab_font,
            rgba(fg, 255),
            &upper,
        );
    }
}

fn paint_game_settings_list(canvas: &mut Canvas, model: &MenuModel, layout: &MenuLayout) {
    let s = layout.scale;
    let card = layout.left_card;
    game_card(canvas, card, s);

    let head_h = 42.0 * s;
    let active_name = model.tabs.get(model.active_tab).map_or_else(|| super::tr("menu.f10.settings_upper", "SETTINGS"), String::as_str);
    let title_upper = active_name.to_uppercase();
    let (_, hh) = Canvas::measure_text(FontStyle::UiBold, 12.0 * s, &title_upper);
    let title_w = canvas.draw_text(
        card.x + 16.0 * s,
        card.y + head_h * 0.5 - hh * 0.5,
        FontStyle::UiBold,
        12.0 * s,
        rgba(GAME_FG, 255),
        TextAlign::Left,
        &title_upper,
    );

    let count_txt = draw_text!("{} / {}", model.cursor_one_based, model.total_items.max(1));
    let (cw, ch) = Canvas::measure_text(FontStyle::Numeric, 11.5 * s, &count_txt);
    let count_x = card.right() - 16.0 * s;
    canvas.draw_text(
        count_x,
        card.y + head_h * 0.5 - ch * 0.5,
        FontStyle::Numeric,
        11.5 * s,
        rgba(GAME_MUTED, 255),
        TextAlign::Right,
        &count_txt,
    );

    if !model.page_subtitle.is_empty() {
        let sub_x = card.x + 16.0 * s + title_w + 14.0 * s;
        let sub_max_w = (count_x - cw - 16.0 * s - sub_x).max(0.0);
        if sub_max_w > 40.0 * s {
            let (_, sh) = Canvas::measure_text(FontStyle::Ui, 11.5 * s, &model.page_subtitle);
            canvas.draw_text_ellipsis(
                sub_x,
                card.y + head_h * 0.5 - sh * 0.5,
                sub_max_w,
                FontStyle::Ui,
                11.5 * s,
                rgba(GAME_SUBTLE, 240),
                &model.page_subtitle,
            );
        }
    }

    canvas.fill_hline(card.x + 1.0, card.y + head_h, card.w - 2.0, 1.0, GAME_BORDER);

    let label_font = 13.0 * s;
    let val_font = 12.5 * s;
    let when_font = 10.0 * s;
    let mut slider_iter = layout.sliders.iter();

    for (i, (row, &rect)) in model.rows.iter().zip(&layout.row_rects).enumerate() {
        let sel = row.selected;
        let r = (2.0 * s).max(1.5);
        if sel {
            // The game's solid crisp white highlight bar with dark ink.
            canvas.fill_rounded_rect(rect, r, GAME_BAR_BG);
        } else if row.hovered {
            canvas.fill_rounded_rect(rect, r, GAME_HOVER);
        }
        if !sel && i + 1 < model.rows.len() {
            canvas.fill_hline(rect.x + 6.0 * s, rect.bottom() + 0.5, rect.w - 12.0 * s, 1.0, GAME_HAIRLINE);
        }

        let ink = if sel { GAME_BAR_INK } else { GAME_FG };
        let ink_muted = if sel { [0x38, 0x3c, 0x46] } else { GAME_MUTED };
        let label_x = rect.x + 14.0 * s;
        let ctrl_x0 = rect.x + rect.w * 0.44;
        let ctrl_x1 = rect.x + rect.w * 0.845;
        let label_max_w = (ctrl_x0 - label_x - 10.0 * s).max(20.0);
        let label_style = if sel { FontStyle::UiBold } else { FontStyle::UiSemi };
        let (_, lh) = Canvas::measure_text(label_style, label_font, &row.label);
        canvas.draw_text_ellipsis(
            label_x,
            rect.center_y() - lh * 0.5,
            label_max_w,
            label_style,
            label_font,
            rgba(ink, 255),
            &row.label,
        );

        match &row.control {
            RowControl::Toggle { on, is_default } => {
                if let Some(badge) = layout.toggle_rects.get(i).and_then(|o| *o) {
                    let (bg, fg, border) = match (sel, *on) {
                        (true, true) => (rgba(GAME_BAR_INK, 255), rgba(GAME_FG, 255), rgba(GAME_BAR_INK, 255)),
                        (true, false) => ([0, 0, 0, 0], rgba(GAME_BAR_INK, 220), rgba(GAME_BAR_INK, 120)),
                        (false, true) => (GAME_BAR_BG, rgba(GAME_BAR_INK, 255), GAME_BAR_BG),
                        (false, false) => ([0x1c, 0x1f, 0x26, 220], rgba(GAME_MUTED, 255), GAME_BORDER),
                    };
                    if bg[3] > 0 {
                        canvas.fill_rounded_rect(badge, 2.0 * s, bg);
                    }
                    canvas.stroke_rounded_rect(badge, 2.0 * s, 1.0, border);
                    let txt = if *on { "ON" } else { "OFF" };
                    let (_, th) = Canvas::measure_text(FontStyle::UiBold, 10.5 * s, txt);
                    canvas.draw_text(
                        badge.x + badge.w * 0.5,
                        badge.center_y() - th * 0.5,
                        FontStyle::UiBold,
                        10.5 * s,
                        fg,
                        TextAlign::Center,
                        txt,
                    );
                    if *is_default {
                        let (_, dh) = Canvas::measure_text(FontStyle::Ui, 10.5 * s, "default");
                        canvas.draw_text(
                            badge.x - 10.0 * s,
                            rect.center_y() - dh * 0.5,
                            FontStyle::Ui,
                            10.5 * s,
                            rgba(ink_muted, 220),
                            TextAlign::Right,
                            "default",
                        );
                    }
                }
            }
            RowControl::Slider {
                value_text,
                fraction,
                reset_enabled,
                ..
            } => {
                if let Some(sl) = slider_iter.next() {
                    // Value label
                    let (_, vh) = Canvas::measure_text(FontStyle::Numeric, 12.0 * s, value_text);
                    canvas.draw_text(
                        ctrl_x0 + 38.0 * s,
                        rect.center_y() - vh * 0.5,
                        FontStyle::Numeric,
                        12.0 * s,
                        rgba(ink, 255),
                        TextAlign::Center,
                        value_text,
                    );

                    // GTA-style segmented horizontal step bar (16 crisp bars).
                    let segments = 16usize;
                    let gap = (2.5 * s).max(1.5);
                    let seg_w = ((sl.track_rect.w - gap * (segments - 1) as f32) / segments as f32).max(2.0);
                    let filled_count = ((*fraction).clamp(0.0, 1.0) * segments as f32).round() as usize;
                    let on_color = if sel { rgba(GAME_BAR_INK, 255) } else { GAME_BAR_BG };
                    let off_color = if sel { rgba(GAME_BAR_INK, 52) } else { [255, 255, 255, 42] };
                    for seg in 0..segments {
                        let sx = sl.track_rect.x + seg as f32 * (seg_w + gap);
                        let sr = Rect::new(sx, sl.track_rect.y, seg_w, sl.track_rect.h);
                        canvas.fill_rounded_rect(sr, (1.0 * s).max(0.5), if seg < filled_count { on_color } else { off_color });
                    }

                    // Minimal rectangular Reset button.
                    let rr = sl.reset_rect;
                    let reset_border = if sel { rgba(GAME_BAR_INK, 120) } else { GAME_BORDER };
                    canvas.stroke_rounded_rect(rr, 2.0 * s, 1.0, reset_border);
                    let reset_label = super::tr("menu.f10.timing.reset_upper", "RESET");
                    let (_, rh) = Canvas::measure_text(FontStyle::UiBold, 10.0 * s, reset_label);
                    let reset_fg = if *reset_enabled { ink } else { ink_muted };
                    canvas.draw_text(
                        rr.x + rr.w * 0.5,
                        rr.center_y() - rh * 0.5,
                        FontStyle::UiBold,
                        10.0 * s,
                        rgba(reset_fg, if *reset_enabled { 255 } else { 150 }),
                        TextAlign::Center,
                        reset_label,
                    );
                }
            }
            RowControl::SegmentedEdit { value } | RowControl::Choice { value } => {
                let chev_zone = (ctrl_x1 - ctrl_x0).max(80.0 * s);
                let style = if sel { FontStyle::UiBold } else { FontStyle::UiSemi };
                let (vw, vh) = Canvas::measure_text(style, val_font, value);
                let chev_size = 7.0 * s;
                let chev_col = if sel {
                    rgba(GAME_BAR_INK, 255)
                } else {
                    rgba(GAME_MUTED, 140)
                };
                // Draw crisp < Value > chevrons (always visible on selected row or during edit).
                let show_chevrons = sel || matches!(row.control, RowControl::SegmentedEdit { .. });
                let box_w = if show_chevrons {
                    (vw + 40.0 * s).clamp(96.0 * s, chev_zone)
                } else {
                    (vw + 12.0 * s).min(chev_zone)
                };
                let bx = ctrl_x1 - box_w;
                if show_chevrons {
                    canvas.draw_chevron(bx + 8.0 * s, rect.center_y(), chev_size, false, 1.5 * s, chev_col);
                    canvas.draw_chevron(ctrl_x1 - 8.0 * s, rect.center_y(), chev_size, true, 1.5 * s, chev_col);
                }
                let inner_max = (box_w - if show_chevrons { 30.0 * s } else { 8.0 * s }).max(16.0);
                if vw <= inner_max {
                    canvas.draw_text(
                        bx + box_w * 0.5,
                        rect.center_y() - vh * 0.5,
                        style,
                        val_font,
                        rgba(ink, 255),
                        TextAlign::Center,
                        value,
                    );
                } else {
                    canvas.draw_text_ellipsis(
                        bx + if show_chevrons { 16.0 * s } else { 4.0 * s },
                        rect.center_y() - vh * 0.5,
                        inner_max,
                        style,
                        val_font,
                        rgba(ink, 255),
                        value,
                    );
                }
            }
            RowControl::RebindListening { prompt } => {
                let (_, vh) = Canvas::measure_text(FontStyle::UiBold, 11.5 * s, prompt);
                canvas.draw_text(
                    ctrl_x1,
                    rect.center_y() - vh * 0.5,
                    FontStyle::UiBold,
                    11.5 * s,
                    rgba(ink, 255),
                    TextAlign::Right,
                    prompt,
                );
            }
            RowControl::EnvLocked { value } => {
                let (_, vh) = Canvas::measure_text(FontStyle::UiSemi, 12.0 * s, value);
                canvas.draw_text_ellipsis(
                    ctrl_x0,
                    rect.center_y() - vh * 0.5,
                    (ctrl_x1 - ctrl_x0).max(40.0),
                    FontStyle::UiSemi,
                    12.0 * s,
                    rgba(ink_muted, 255),
                    value,
                );
            }
        }

        if !row.when_text.is_empty() {
            let tag = game_when_label(&row.when_text);
            let (_, wh) = Canvas::measure_text(FontStyle::UiBold, when_font, tag);
            canvas.draw_text(
                rect.right() - 10.0 * s,
                rect.center_y() - wh * 0.5,
                FontStyle::UiBold,
                when_font,
                rgba(ink_muted, 235),
                TextAlign::Right,
                tag,
            );
        }
    }

    // Minimal rectangular monochrome scrollbar.
    if model.total_items > VISIBLE_ROWS {
        let track_x = card.right() - 7.0 * s;
        let track_y = card.y + head_h + 8.0 * s;
        let track_h = card.bottom() - 10.0 * s - track_y;
        let track_w = (3.0 * s).max(2.0);
        canvas.fill_rounded_rect(Rect::new(track_x, track_y, track_w, track_h), 0.0, [255, 255, 255, 26]);
        let visible_frac = (VISIBLE_ROWS as f32 / model.total_items as f32).clamp(0.14, 1.0);
        let thumb_h = (track_h * visible_frac).max(22.0 * s);
        let max_scroll = model.total_items.saturating_sub(VISIBLE_ROWS).max(1) as f32;
        let pos_frac = (model.scroll_top as f32 / max_scroll).clamp(0.0, 1.0);
        let thumb_y = track_y + (track_h - thumb_h) * pos_frac;
        canvas.fill_rounded_rect(Rect::new(track_x, thumb_y, track_w, thumb_h), 0.0, GAME_BAR_BG);
    }
}

fn paint_game_inspector(canvas: &mut Canvas, model: &MenuModel, layout: &MenuLayout) {
    let s = layout.scale;
    let card = layout.right_inspector;
    game_card(canvas, card, s);

    let pad_x = 18.0 * s;
    let content_w = card.w - 2.0 * pad_x;
    let mut y = card.y + 16.0 * s;

    let inspector_label = super::tr("menu.f10.inspector", "INSPECTOR");
    let (_, eh) = Canvas::measure_text(FontStyle::UiBold, 10.0 * s, inspector_label);
    canvas.draw_text(card.x + pad_x, y, FontStyle::UiBold, 10.0 * s, rgba(GAME_SUBTLE, 255), TextAlign::Left, inspector_label);
    y += eh + 8.0 * s;

    let Some(sel) = model.selected_row() else { return };

    let title_upper = sel.label.to_uppercase();
    let title_font = 17.0 * s;
    let (_, th) = Canvas::measure_text(FontStyle::Display, title_font, &title_upper);
    canvas.draw_text_ellipsis(
        card.x + pad_x,
        y,
        content_w,
        FontStyle::Display,
        title_font,
        rgba(GAME_FG, 255),
        &title_upper,
    );
    y += th + 10.0 * s;

    // Monochrome timing tag + current value tag
    let tag_h = 20.0 * s;
    let mut tx = card.x + pad_x;
    if !sel.when_text.is_empty() {
        let lbl = game_when_label(&sel.when_text);
        let (lw, lh) = Canvas::measure_text(FontStyle::UiBold, 10.0 * s, lbl);
        let tag = Rect::new(tx, y, lw + 14.0 * s, tag_h);
        canvas.fill_rounded_rect(tag, 2.0 * s, GAME_BAR_BG);
        canvas.draw_text(tag.x + tag.w * 0.5, tag.center_y() - lh * 0.5, FontStyle::UiBold, 10.0 * s, rgba(GAME_BAR_INK, 255), TextAlign::Center, lbl);
        tx += tag.w + 8.0 * s;
    }
    let val_str = match &sel.control {
        RowControl::Toggle { on, is_default } => {
            if *is_default {
                if *on {
                    super::tr("menu.f10.value.default_on_upper", "DEFAULT (ON)")
                } else {
                    super::tr("menu.f10.value.default_off_upper", "DEFAULT (OFF)")
                }
            } else if *on {
                super::tr("menu.f10.value.enabled_upper", "ENABLED")
            } else {
                super::tr("menu.f10.value.disabled_upper", "DISABLED")
            }
        }
        RowControl::Choice { value } | RowControl::SegmentedEdit { value } | RowControl::EnvLocked { value } => value,
        RowControl::Slider { value_text, .. } => value_text,
        RowControl::RebindListening { prompt } => prompt,
    };
    let (vw, vh) = Canvas::measure_text(FontStyle::Numeric, 10.5 * s, val_str);
    let max_vw = (card.right() - pad_x - tx).max(20.0);
    if max_vw > 40.0 * s {
        let vtag = Rect::new(tx, y, (vw + 14.0 * s).min(max_vw), tag_h);
        canvas.stroke_rounded_rect(vtag, 2.0 * s, 1.0, GAME_BORDER);
        canvas.draw_text_ellipsis(vtag.x + 7.0 * s, vtag.center_y() - vh * 0.5, (vtag.w - 14.0 * s).max(10.0), FontStyle::Numeric, 10.5 * s, rgba(GAME_FG, 255), val_str);
    }
    y += tag_h + 12.0 * s;

    canvas.fill_hline(card.x + pad_x, y, content_w, 1.0, GAME_BORDER);
    y += 12.0 * s;

    let desc_font = 12.5 * s;
    let line_h = 18.0 * s;
    let effect_box_h = 52.0 * s;
    let max_desc_h = (card.bottom() - 14.0 * s - effect_box_h - 10.0 * s - y).max(line_h);
    let max_lines = (max_desc_h / line_h).floor().clamp(1.0, 4.0) as usize;
    let about = if model.selected_about.is_empty() {
        "Configure this option to adjust visual fidelity, latency, or frame pacing."
    } else {
        &model.selected_about
    };
    for line in Canvas::wrap_text(FontStyle::Ui, desc_font, about, content_w, max_lines) {
        canvas.draw_text(card.x + pad_x, y, FontStyle::Ui, desc_font, rgba(GAME_MUTED, 255), TextAlign::Left, &line);
        y += line_h;
    }

    // Crisp bottom effect notice box.
    let eff_rect = Rect::new(card.x + pad_x, card.bottom() - 14.0 * s - effect_box_h, content_w, effect_box_h);
    canvas.fill_rounded_rect(eff_rect, 2.0 * s, [255, 255, 255, 14]);
    canvas.fill_hline(eff_rect.x, eff_rect.y, (2.5 * s).max(2.0), eff_rect.h, GAME_BAR_BG);
    let eff_text = if model.selected_effect.is_empty() {
        "Saved automatically to settings.ini."
    } else {
        &model.selected_effect
    };
    let eff_lines = Canvas::wrap_text(FontStyle::UiSemi, 11.5 * s, eff_text, eff_rect.w - 22.0 * s, 2);
    let eff_lh = 16.0 * s;
    let mut ey = eff_rect.center_y() - eff_lines.len() as f32 * eff_lh * 0.5;
    for line in eff_lines {
        canvas.draw_text(eff_rect.x + 12.0 * s, ey, FontStyle::UiSemi, 11.5 * s, rgba(GAME_FG, 240), TextAlign::Left, &line);
        ey += eff_lh;
    }
}

fn paint_game_advisor(canvas: &mut Canvas, model: &MenuModel, layout: &MenuLayout) {
    let s = layout.scale;
    let card = layout.right_advisor;
    game_card(canvas, card, s);

    let pad_x = 18.0 * s;
    let content_w = card.w - 2.0 * pad_x;
    let mut y = card.y + 14.0 * s;

    let badge = advisor_tag(&model.limiter_text);
    let (_, eh) = Canvas::measure_text(FontStyle::UiBold, 10.0 * s, "PERFORMANCE");
    canvas.draw_text(card.x + pad_x, y, FontStyle::UiBold, 10.0 * s, rgba(GAME_SUBTLE, 255), TextAlign::Left, "PERFORMANCE");

    let (bw, bh) = Canvas::measure_text(FontStyle::Numeric, 10.0 * s, badge);
    let chip = Rect::new(card.right() - pad_x - (bw + 14.0 * s), y - 3.0 * s, bw + 14.0 * s, 19.0 * s);
    canvas.stroke_rounded_rect(chip, 2.0 * s, 1.0, GAME_BORDER);
    canvas.draw_text(chip.x + chip.w * 0.5, chip.center_y() - bh * 0.5, FontStyle::Numeric, 10.0 * s, rgba(GAME_FG, 255), TextAlign::Center, badge);
    y += eh + 12.0 * s;

    let display_limiter = model.limiter_text.replace(" - ", " \u{2014} ");
    for (idx, line) in Canvas::wrap_text(FontStyle::UiSemi, 12.5 * s, &display_limiter, content_w, 3).iter().enumerate() {
        canvas.draw_text(
            card.x + pad_x,
            y,
            if idx == 0 { FontStyle::UiSemi } else { FontStyle::Ui },
            12.5 * s,
            rgba(if idx == 0 { GAME_FG } else { GAME_MUTED }, 250),
            TextAlign::Left,
            line,
        );
        y += 17.5 * s;
    }

    if let Some(busy) = model.telemetry.gpu_busy {
        let bar_y = card.bottom() - 18.0 * s;
        if bar_y > y + 2.0 * s {
            let pct = draw_text!("{busy:.0}%");
            canvas.draw_text(card.x + pad_x, bar_y - 14.0 * s, FontStyle::UiBold, 9.5 * s, rgba(GAME_SUBTLE, 255), TextAlign::Left, "GPU LOAD");
            canvas.draw_text(card.right() - pad_x, bar_y - 15.0 * s, FontStyle::Numeric, 10.5 * s, rgba(GAME_FG, 255), TextAlign::Right, &pct);
            // Segmented monochrome GPU bar
            let segments = 20usize;
            let gap = (2.0 * s).max(1.0);
            let seg_w = ((content_w - gap * (segments - 1) as f32) / segments as f32).max(2.0);
            let filled = ((busy / 100.0).clamp(0.0, 1.0) * segments as f32).round() as usize;
            for seg in 0..segments {
                let sx = card.x + pad_x + seg as f32 * (seg_w + gap);
                canvas.fill_rounded_rect(
                    Rect::new(sx, bar_y, seg_w, 6.0 * s),
                    0.5,
                    if seg < filled { GAME_BAR_BG } else { [255, 255, 255, 32] },
                );
            }
        }
    }
}

fn paint_game_status(canvas: &mut Canvas, model: &MenuModel, layout: &MenuLayout) {
    let s = layout.scale;
    let card = layout.right_status;
    game_card(canvas, card, s);

    let pad_x = 18.0 * s;
    let content_w = card.w - 2.0 * pad_x;
    let mut y = card.y + 14.0 * s;

    let (heading, restart) = status_heading(&model.status_note);
    let (_, eh) = Canvas::measure_text(FontStyle::UiBold, 10.0 * s, heading);
    if restart {
        let band = Rect::new(card.x + pad_x - 4.0 * s, y - 3.0 * s, content_w + 8.0 * s, eh + 6.0 * s);
        canvas.fill_rounded_rect(band, 2.0 * s, GAME_BAR_BG);
        canvas.draw_text(card.x + pad_x, y, FontStyle::UiBold, 10.0 * s, rgba(GAME_BAR_INK, 255), TextAlign::Left, heading);
    } else {
        canvas.draw_text(card.x + pad_x, y, FontStyle::UiBold, 10.0 * s, rgba(GAME_SUBTLE, 255), TextAlign::Left, heading);
    }
    y += eh + 10.0 * s;

    if !model.status_note.trim().is_empty() {
        for line in Canvas::wrap_text(FontStyle::UiSemi, 12.0 * s, &model.status_note, content_w, 3) {
            canvas.draw_text(card.x + pad_x, y, FontStyle::UiSemi, 12.0 * s, rgba(GAME_FG, 240), TextAlign::Left, &line);
            y += 16.5 * s;
        }
    }

    let tile_h = 36.0 * s;
    let tile_y = card.bottom() - 12.0 * s - tile_h;
    if tile_y > y + 4.0 * s {
        let gap = 10.0 * s;
        let tile_w = (content_w - gap) * 0.5;
        let left_val = model.telemetry.output_label.as_deref().unwrap_or_else(|| super::tr("menu.f10.auto_display", "Auto Display"));
        let right_val = model
            .telemetry
            .fg_badge
            .as_deref()
            .or(model.telemetry.upscaler_badge.as_deref())
            .or(model.telemetry.hdr_badge.as_deref())
            .unwrap_or_else(|| super::tr("menu.f10.standard_pipeline", "Standard Pipeline"));
        let out_lbl = super::tr("menu.f10.tile.output", "OUTPUT");
        let pipe_lbl = super::tr("menu.f10.tile.pipeline", "PIPELINE");
        for (idx, (k, v)) in [(out_lbl, left_val), (pipe_lbl, right_val)].into_iter().enumerate() {
            let rect = Rect::new(card.x + pad_x + idx as f32 * (tile_w + gap), tile_y, tile_w, tile_h);
            canvas.fill_rounded_rect(rect, 2.0 * s, [255, 255, 255, 10]);
            canvas.stroke_rounded_rect(rect, 2.0 * s, 1.0, GAME_HAIRLINE);
            canvas.draw_text(rect.x + 10.0 * s, rect.y + 4.5 * s, FontStyle::UiBold, 9.0 * s, rgba(GAME_SUBTLE, 255), TextAlign::Left, k);
            canvas.draw_text_ellipsis(rect.x + 10.0 * s, rect.y + 17.5 * s, (rect.w - 18.0 * s).max(12.0), FontStyle::Numeric, 11.5 * s, rgba(GAME_FG, 255), v);
        }
    }
}

fn paint_game_footer(canvas: &mut Canvas, model: &MenuModel, layout: &MenuLayout) {
    let s = layout.scale;
    let foot = layout.footer;
    let cy = foot.center_y();

    // Subtle monochrome build tag on bottom-left.
    let sig = draw_text!("TEQUILA v{}  ·  GAME STYLE", env!("CARGO_PKG_VERSION"));
    let (_, sh) = Canvas::measure_text(FontStyle::Numeric, 10.5 * s, &sig);
    canvas.draw_text(foot.x + 22.0 * s, cy - sh * 0.5, FontStyle::Numeric, 10.5 * s, rgba(GAME_SUBTLE, 240), TextAlign::Left, &sig);

    // Minimalist dark-keycap prompt strip on bottom-right.
    let tr = super::tr;
    // (F10 closes it whatever the player's key is.)
    let hide = tr("menu.f10.hint.hide", "Hide");
    let hide_key = model.hints.iter().find(|hint| hint.action == hide).map_or_else(|| "F10".to_owned(), |hint| hint.key.to_uppercase());
    let prompts: [(&str, &str); 5] = [
        ("ESC", tr("menu.f10.hint.back", "Back")),
        ("ENTER", tr("menu.f10.hint.select", "Select")),
        ("<-/->", tr("menu.f10.hint.change", "Change")),
        ("Q/E · LB/RB", tr("menu.f10.hint.category", "Category")),
        (&hide_key, tr("menu.f10.hint.close", "Close")),
    ];
    let key_font = 10.0 * s;
    let act_font = 11.5 * s;
    let cap_h = 20.0 * s;
    let mut rx = foot.right() - 22.0 * s;
    for (key, action) in prompts.iter().rev() {
        let (aw, ah) = Canvas::measure_text(FontStyle::UiSemi, act_font, action);
        let (kw, kh) = Canvas::measure_text(FontStyle::Mono, key_font, key);
        let cap_w = kw + 12.0 * s;
        canvas.draw_text(rx, cy - ah * 0.5, FontStyle::UiSemi, act_font, rgba(GAME_MUTED, 250), TextAlign::Right, action);
        rx -= aw + 6.0 * s + cap_w;
        let cap = Rect::new(rx, cy - cap_h * 0.5, cap_w, cap_h);
        canvas.fill_rounded_rect(cap, 2.0 * s, GAME_KEYCAP_BG);
        canvas.stroke_rounded_rect(cap, 2.0 * s, 1.0, GAME_KEYCAP_BORDER);
        canvas.draw_text(cap.x + cap.w * 0.5, cap.center_y() - kh * 0.5, FontStyle::Mono, key_font, rgba(GAME_FG, 255), TextAlign::Center, key);
        rx -= 16.0 * s;
    }
}

/// The top bar's frame generation pill: XeSS's while it is in play (its rate, or what holds it), else the layer's
/// generator `name` at `extra` generated frames to each of the game's; none while nothing generates.
fn fg_badge(xess: Option<String>, extra: u32, name: &str) -> Option<String> {
    xess.or_else(|| (extra > 0).then(|| format!("{name} FG {}x", extra + 1)))
}

/// A status line a restart would change starts with this (`larp_gpu::xefg::menu_status`).
const RESTART_PREFIX: &str = "restart required";

/// The status card's heading for `note`, and whether it warns: a restart-required line is a banner, so F10 never
/// shows a choice as running that only a restart can start.
fn status_heading(note: &str) -> (&'static str, bool) {
    let note = note.trim();
    if note.is_empty() {
        (super::tr("menu.f10.status.session", "SESSION SNAPSHOT"), false)
    } else if note.get(..RESTART_PREFIX.len()).is_some_and(|head| head.eq_ignore_ascii_case(RESTART_PREFIX)) {
        (super::tr("menu.f10.status.restart", "RESTART REQUIRED"), true)
    } else {
        (super::tr("menu.f10.status.engine", "ENGINE & STATUS"), false)
    }
}

fn compact_when<'a>(raw: &'a str, tone: Tone, theme: &GlassTheme) -> (&'a str, [u8; 3]) {
    let p = &theme.palette;
    let tr = super::tr;
    match raw.trim().to_ascii_lowercase().as_str() {
        "now" => (tr("menu.f10.timing.live", "live"), p.ok),
        "now, resets" => (tr("menu.f10.timing.reset", "reset"), theme.accent_cool),
        "next start" => (tr("menu.f10.timing.restart", "restart"), p.warn),
        "environment" => (tr("menu.f10.timing.env", "env"), p.warn),
        "rebind" => (tr("menu.f10.timing.rebind", "rebind"), p.fg_muted),
        "listening" => (tr("menu.f10.timing.listen", "listen"), p.warn),
        "active" => (tr("menu.f10.badge.active", "active"), p.ok),
        "ready" => (tr("menu.f10.badge.ready", "ready"), p.ok),
        "paused" => (tr("menu.f10.badge.paused", "paused"), p.warn),
        "inactive" => (tr("menu.f10.badge.inactive", "inactive"), p.warn),
        "off" => (tr("menu.f10.badge.off", "off"), p.fg_muted),
        _ => (raw.trim(), tone_rgb(tone, theme)),
    }
}

fn tone_rgb(t: Tone, theme: &GlassTheme) -> [u8; 3] {
    let p = &theme.palette;
    match t {
        Tone::Heading => p.fg,
        Tone::Text => p.text(),
        Tone::Dim => p.fg_muted,
        Tone::Value => theme.accent_primary,
        Tone::Fixed => p.warn,
        Tone::Now => p.ok,
        Tone::Later => p.warn,
        Tone::Rgb(rgb) => rgb,
    }
}

fn paint_inspector_card(
    canvas: &mut Canvas,
    model: &MenuModel,
    layout: &MenuLayout,
    theme: &GlassTheme,
) {
    let s = layout.scale;
    let p = &theme.palette;
    let card = layout.right_inspector;
    draw_glass_card(canvas, card, metrics::RADIUS_CARD * s, theme);

    let pad_x = 18.0 * s;
    let content_w = card.w - 2.0 * pad_x;
    let mut y = card.y + 16.0 * s;

    // Eyebrow header
    let eye_font = 10.5 * s;
    let selected_label = super::tr("menu.f10.selected_setting", "SELECTED SETTING");
    let (_, eh) = Canvas::measure_text(FontStyle::UiBold, eye_font, selected_label);
    canvas.draw_text(
        card.x + pad_x,
        y,
        FontStyle::UiBold,
        eye_font,
        rgba(theme.accent_primary, 240),
        TextAlign::Left,
        selected_label,
    );
    y += eh + 8.0 * s;

    let Some(sel) = model.selected_row() else {
        return;
    };

    // Option Title
    let title_font = 18.0 * s;
    let (_, th) = Canvas::measure_text(FontStyle::Display, title_font, &sel.label);
    canvas.draw_text_ellipsis(
        card.x + pad_x,
        y,
        content_w,
        FontStyle::Display,
        title_font,
        rgba(p.fg, 255),
        &sel.label,
    );
    y += th + 10.0 * s;

    // Current Value + Timing Pills
    let val_str: &str = match &sel.control {
        RowControl::Toggle { on, is_default } => {
            if *is_default {
                if *on {
                    super::tr("menu.f10.value.default_on", "Default (ON)")
                } else {
                    super::tr("menu.f10.value.default_off", "Default (OFF)")
                }
            } else if *on {
                super::tr("menu.f10.value.enabled", "Enabled")
            } else {
                super::tr("menu.f10.value.disabled", "Disabled")
            }
        }
        RowControl::Choice { value }
        | RowControl::SegmentedEdit { value }
        | RowControl::EnvLocked { value } => value,
        RowControl::Slider { value_text, .. } => value_text,
        RowControl::RebindListening { prompt } => prompt,
    };
    let pill_h = 24.0 * s;
    let w1 = draw_status_chip(
        canvas,
        card.x + pad_x,
        y,
        pill_h,
        s,
        theme.accent_primary,
        val_str,
        theme,
        true,
    );
    if !sel.when_text.is_empty() {
        let (short_when, dot) = compact_when(&sel.when_text, sel.when_tone, theme);
        let when_label = match sel.when_text.trim().to_ascii_lowercase().as_str() {
            "now" => super::tr("menu.f10.timing.instant", "Instant"),
            "now, resets" => super::tr("menu.f10.timing.instant_reset", "Instant Reset"),
            "next start" => super::tr("menu.f10.timing.next_launch", "Next Launch"),
            "environment" => super::tr("menu.f10.timing.env_locked", "Env Locked"),
            _ => short_when,
        };
        let next_x = card.x + pad_x + w1 + 8.0 * s;
        if next_x + 90.0 * s < card.right() - pad_x {
            draw_status_chip(canvas, next_x, y, pill_h, s, dot, when_label, theme, false);
        }
    }
    y += pill_h + 12.0 * s;

    canvas.fill_hline(card.x + pad_x, y, content_w, 1.0, theme.divider);
    y += 12.0 * s;

    // Description (cleanly word-wrapped at exact proportional pixel width).
    let desc_font = 13.0 * s;
    let line_h = 18.5 * s;
    let effect_box_h = 54.0 * s;
    let max_desc_h = (card.bottom() - 14.0 * s - effect_box_h - 10.0 * s - y).max(line_h);
    let max_desc_lines = (max_desc_h / line_h).floor().clamp(1.0, 4.0) as usize;
    let about_text = if model.selected_about.is_empty() {
        super::tr("menu.f10.default_about", "Configure this option to tune visual fidelity, latency, or frame pacing.")
    } else {
        &model.selected_about
    };
    for line in Canvas::wrap_text(FontStyle::Ui, desc_font, about_text, content_w, max_desc_lines) {
        canvas.draw_text(
            card.x + pad_x,
            y,
            FontStyle::Ui,
            desc_font,
            rgba(p.fg_muted, 248),
            TextAlign::Left,
            &line,
        );
        y += line_h;
    }

    // Apply-timing callout box anchored cleanly to bottom of Card 1.
    let eff_rect = Rect::new(
        card.x + pad_x,
        card.bottom() - 14.0 * s - effect_box_h,
        content_w,
        effect_box_h,
    );
    let eff_rgb = tone_rgb(model.effect_tone, theme);
    canvas.fill_rounded_rect(
        eff_rect,
        10.0 * s,
        rgba(eff_rgb, if theme.is_light { 22 } else { 28 }),
    );
    // Left vertical tint accent inside effect callout.
    canvas.fill_rounded_rect(
        Rect::new(eff_rect.x + 1.0, eff_rect.y + 8.0 * s, 3.0 * s, eff_rect.h - 16.0 * s),
        1.5 * s,
        rgba(eff_rgb, 240),
    );
    let eff_text = if model.selected_effect.is_empty() {
        "Saved automatically to settings.ini."
    } else {
        &model.selected_effect
    };
    let eff_font = 12.0 * s;
    let eff_lines = Canvas::wrap_text(FontStyle::UiSemi, eff_font, eff_text, eff_rect.w - 22.0 * s, 2);
    let eff_lh = 16.5 * s;
    let total_eh = eff_lines.len() as f32 * eff_lh;
    let mut ey = eff_rect.center_y() - total_eh * 0.5;
    for line in eff_lines {
        canvas.draw_text(
            eff_rect.x + 12.0 * s,
            ey,
            FontStyle::UiSemi,
            eff_font,
            rgba(if theme.is_light { p.fg } else { blend(p.fg, eff_rgb, 0.35) }, 255),
            TextAlign::Left,
            &line,
        );
        ey += eff_lh;
    }
}

fn paint_advisor_card(
    canvas: &mut Canvas,
    model: &MenuModel,
    layout: &MenuLayout,
    theme: &GlassTheme,
) {
    let s = layout.scale;
    let p = &theme.palette;
    let card = layout.right_advisor;
    draw_glass_card(canvas, card, metrics::RADIUS_CARD * s, theme);

    let pad_x = 18.0 * s;
    let content_w = card.w - 2.0 * pad_x;
    let mut y = card.y + 14.0 * s;

    // Classify limiter badge text & colour from advisor summary.
    let lim_rgb = tone_rgb(model.limiter_tone, theme);
    let badge = advisor_tag(&model.limiter_text);
    let eye_font = 10.5 * s;
    let (_, eh) = Canvas::measure_text(FontStyle::UiBold, eye_font, "PERFORMANCE ADVISOR");
    canvas.draw_text(
        card.x + pad_x,
        y,
        FontStyle::UiBold,
        eye_font,
        rgba(p.fg_muted, 240),
        TextAlign::Left,
        "PERFORMANCE ADVISOR",
    );

    // Compact severity chip on top-right of card.
    let (bw, bh) = Canvas::measure_text(FontStyle::Numeric, 10.5 * s, badge);
    let chip_w = bw + 22.0 * s;
    let chip_h = 20.0 * s;
    let chip = Rect::new(
        card.right() - pad_x - chip_w,
        y - (chip_h - eh) * 0.5,
        chip_w,
        chip_h,
    );
    canvas.fill_rounded_rect(chip, chip_h * 0.5, rgba(lim_rgb, if theme.is_light { 26 } else { 38 }));
    canvas.fill_circle(chip.x + 8.0 * s, chip.center_y(), 2.5 * s, rgba(lim_rgb, 255));
    canvas.draw_text(
        chip.x + 15.0 * s,
        chip.center_y() - bh * 0.5,
        FontStyle::Numeric,
        10.5 * s,
        rgba(if theme.is_light { p.fg } else { blend(p.fg, lim_rgb, 0.30) }, 255),
        TextAlign::Left,
        badge,
    );

    y += eh + 12.0 * s;

    // Advisor diagnosis + fix wrapped cleanly.
    let body_font = 13.0 * s;
    let line_h = 18.5 * s;
    let display_limiter = model.limiter_text.replace(" - ", " \u{2014} ");
    let lines = Canvas::wrap_text(FontStyle::UiSemi, body_font, &display_limiter, content_w, 3);
    for (idx, line) in lines.iter().enumerate() {
        let rgb = if idx == 0 { p.fg } else { p.fg_muted };
        canvas.draw_text(
            card.x + pad_x,
            y,
            if idx == 0 { FontStyle::UiSemi } else { FontStyle::Ui },
            body_font,
            rgba(rgb, 250),
            TextAlign::Left,
            line,
        );
        y += line_h;
    }

    // Subtle GPU load meter bar along the bottom of the Advisor card when available.
    if let Some(busy) = model.telemetry.gpu_busy {
        let bar_y = card.bottom() - 18.0 * s;
        if bar_y > y + 2.0 * s {
            let pct = draw_text!("{busy:.0}%");
            let (_, lh) = Canvas::measure_text(FontStyle::UiBold, 9.5 * s, "GPU UTILIZATION");
            let (_, ph) = Canvas::measure_text(FontStyle::Numeric, 11.0 * s, &pct);
            canvas.draw_text(
                card.x + pad_x,
                bar_y - lh - 5.0 * s,
                FontStyle::UiBold,
                9.5 * s,
                rgba(p.fg_subtle, 240),
                TextAlign::Left,
                "GPU UTILIZATION",
            );
            canvas.draw_text(
                card.right() - pad_x,
                bar_y - ph - 4.0 * s,
                FontStyle::Numeric,
                11.0 * s,
                rgba(p.fg, 250),
                TextAlign::Right,
                &pct,
            );
            canvas.draw_progress_bar(
                Rect::new(card.x + pad_x, bar_y, content_w, metrics::METER_H * s),
                (busy / 100.0).clamp(0.0, 1.0),
                theme.metric,
                theme.metric,
                theme.meter_track,
            );
        }
    }
}

fn advisor_tag(summary: &str) -> &'static str {
    let up = summary.to_ascii_uppercase();
    if up.contains("VRAM") {
        "VRAM FULL"
    } else if up.contains("SHARED GPU MEMORY") {
        "SHARED FULL"
    } else if up.contains("VIRTUAL MEMORY") {
        "LOW MEMORY"
    } else if up.contains("COMPILING") {
        "SHADERS"
    } else if up.starts_with("IDLE") {
        "IDLE SAVER"
    } else if up.contains("CAP") {
        "FPS CAP"
    } else if up.starts_with("GPU") {
        "GPU BOUND"
    } else if up.starts_with("CPU") {
        "CPU BOUND"
    } else if up.starts_with("NO PROBLEM") {
        "OK"
    } else {
        "LIVE"
    }
}

fn paint_status_card(
    canvas: &mut Canvas,
    model: &MenuModel,
    layout: &MenuLayout,
    theme: &GlassTheme,
) {
    let s = layout.scale;
    let p = &theme.palette;
    let card = layout.right_status;
    draw_glass_card(canvas, card, metrics::RADIUS_CARD * s, theme);

    let pad_x = 18.0 * s;
    let content_w = card.w - 2.0 * pad_x;
    let mut y = card.y + 14.0 * s;

    let has_note = !model.status_note.trim().is_empty();
    let (heading, restart) = status_heading(&model.status_note);
    let eye_font = 10.5 * s;
    let (_, eh) = Canvas::measure_text(FontStyle::UiBold, eye_font, heading);
    if restart {
        // A warning band behind the heading: the choice is saved, not running.
        canvas.fill_rounded_rect(
            Rect::new(card.x + pad_x - 6.0 * s, y - 3.0 * s, content_w + 12.0 * s, eh + 6.0 * s),
            6.0 * s,
            rgba(p.warn, if theme.is_light { 40 } else { 52 }),
        );
    }
    canvas.draw_text(
        card.x + pad_x,
        y,
        FontStyle::UiBold,
        eye_font,
        rgba(if restart { p.warn } else { theme.accent_warm }, 240),
        TextAlign::Left,
        heading,
    );
    y += eh + 10.0 * s;

    if has_note {
        let note_rgb = if restart { p.warn } else { tone_rgb(model.status_tone, theme) };
        let note_font = 12.5 * s;
        let line_h = 17.5 * s;
        for line in Canvas::wrap_text(FontStyle::UiSemi, note_font, &model.status_note, content_w, 3) {
            canvas.draw_text(
                card.x + pad_x,
                y,
                FontStyle::UiSemi,
                note_font,
                rgba(if theme.is_light { p.fg } else { blend(p.fg, note_rgb, 0.30) }, 255),
                TextAlign::Left,
                &line,
            );
            y += line_h;
        }
    }

    // Compact 2-column pipeline readout tiles at bottom of Status card.
    let tile_h = 38.0 * s;
    let tile_y = card.bottom() - 12.0 * s - tile_h;
    if tile_y > y + 4.0 * s {
        let gap = 10.0 * s;
        let tile_w = (content_w - gap) * 0.5;
        let left_val = model
            .telemetry
            .output_label
            .as_deref()
            .unwrap_or_else(|| super::tr("menu.f10.auto_display", "Auto Display"));
        let right_val = model
            .telemetry
            .fg_badge
            .as_deref()
            .or(model.telemetry.upscaler_badge.as_deref())
            .or(model.telemetry.hdr_badge.as_deref())
            .unwrap_or_else(|| super::tr("menu.f10.standard_pipeline", "Standard Pipeline"));

        draw_mini_tile(
            canvas,
            Rect::new(card.x + pad_x, tile_y, tile_w, tile_h),
            super::tr("menu.f10.tile.output", "OUTPUT"),
            left_val,
            s,
            theme,
        );
        draw_mini_tile(
            canvas,
            Rect::new(card.x + pad_x + tile_w + gap, tile_y, tile_w, tile_h),
            super::tr("menu.f10.tile.pipeline", "PIPELINE"),
            right_val,
            s,
            theme,
        );
    }
}

fn draw_mini_tile(
    canvas: &mut Canvas,
    rect: Rect,
    k: &str,
    v: &str,
    s: f32,
    theme: &GlassTheme,
) {
    let p = &theme.palette;
    canvas.fill_rounded_rect(rect, metrics::RADIUS_TILE * s, super::tequila_perf::faded(theme.pill_rail_bg, 0.5));
    canvas.draw_text(
        rect.x + 11.0 * s,
        rect.y + 5.0 * s,
        FontStyle::UiBold,
        9.0 * s,
        rgba(p.fg_subtle, 245),
        TextAlign::Left,
        k,
    );
    canvas.draw_text_ellipsis(
        rect.x + 11.0 * s,
        rect.y + 18.5 * s,
        (rect.w - 20.0 * s).max(12.0),
        FontStyle::Numeric,
        12.0 * s,
        rgba(p.fg, 255),
        v,
    );
}

fn paint_footer(
    canvas: &mut Canvas,
    model: &MenuModel,
    layout: &MenuLayout,
    theme: &GlassTheme,
    theme_name: &str,
) {
    let s = layout.scale;
    let p = &theme.palette;
    let foot = layout.footer;
    let cy = foot.center_y();
    let mut x = foot.x + 22.0 * s;

    let key_font = 10.5 * s;
    let act_font = 12.0 * s;
    let cap_h = 22.0 * s;

    // Right-aligned Tequila version & theme tag.
    let sig = draw_text!("TEQUILA v{} · {theme_name}", env!("CARGO_PKG_VERSION"));
    let (sig_w, sig_h) = Canvas::measure_text(FontStyle::Numeric, 11.0 * s, &sig);
    let sig_x = foot.right() - 22.0 * s;
    canvas.draw_text(
        sig_x,
        cy - sig_h * 0.5,
        FontStyle::Numeric,
        11.0 * s,
        rgba(p.fg_subtle, 240),
        TextAlign::Right,
        &sig,
    );
    canvas.fill_circle(
        sig_x - sig_w - 10.5 * s,
        cy,
        2.8 * s,
        rgba(theme.accent_primary, 235),
    );
    let hints_limit = sig_x - sig_w - 28.0 * s;

    for hint in &model.hints {
        let (kw, kh) = Canvas::measure_text(FontStyle::Mono, key_font, &hint.key);
        let (aw, ah) = Canvas::measure_text(FontStyle::Ui, act_font, &hint.action);
        let cap_w = kw + 14.0 * s;
        let item_w = cap_w + 7.0 * s + aw;
        if x + item_w > hints_limit {
            break;
        }
        let cap = Rect::new(x, cy - cap_h * 0.5, cap_w, cap_h);
        canvas.fill_rounded_rect(cap, metrics::RADIUS_INNER * s, theme.keycap_bg);
        canvas.draw_text(
            cap.x + cap.w * 0.5,
            cap.center_y() - kh * 0.5,
            FontStyle::Mono,
            key_font,
            rgba(p.fg, 250),
            TextAlign::Center,
            &hint.key,
        );
        canvas.draw_text(
            cap.right() + 7.0 * s,
            cy - ah * 0.5,
            FontStyle::Ui,
            act_font,
            rgba(p.fg_muted, 245),
            TextAlign::Left,
            &hint.action,
        );
        x += item_w + 18.0 * s;
    }
}

// Adapted from larp-more-better v0.7.0, GPL-3.0-or-later (862f596).
// The middle slot is the only public, alpha-blended panel path. Use a
// two-row panel so the legacy renderer also has a readable fallback. F10
// takes precedence, including when it replaces an already visible toast.
const SCREENSHOT_TOAST_COLUMNS: u16 = 56;
const TOAST_W: f32 = 560.0;

fn is_screenshot_toast(panel: &Panel) -> bool {
    panel.columns == SCREENSHOT_TOAST_COLUMNS
        && matches!(&panel.rows[..], [header, body]
            if header.band == Band::Title && header.spans.len() == 2
            && header.spans[1].column == 48 && body.band == Band::Plain
            && body.spans.len() == 1)
}

struct ToastGuard(u64);

impl Drop for ToastGuard {
    fn drop(&mut self) {
        let slot = &super::SLOTS[Place::Middle as usize];
        let current = slot.panel.lock().unwrap_or_else(|e| e.into_inner());
        if current
            .as_ref()
            .is_some_and(|(number, _)| *number == self.0)
        {
            super::hide();
        }
        drop(current);
        let mut cached = TOAST_CARD.lock().unwrap_or_else(|e| e.into_inner());
        if cached.as_ref().is_some_and(|card| card.number == self.0) {
            *cached = None;
        }
    }
}

struct ToastCard {
    number: u64,
    panel: Panel,
    compact: Canvas,
    first_upload: Option<Canvas>,
}

static TOAST_CARD: Mutex<Option<ToastCard>> = Mutex::new(None);

impl Panel {
    fn screenshot(heading: &str, path: &str, badge: &str, hdr: bool) -> Self {
        Self {
            columns: SCREENSHOT_TOAST_COLUMNS,
            rows: vec![
                Row {
                    band: Band::Title,
                    spans: vec![
                        Span {
                            column: 0,
                            text: heading.into(),
                            tone: Tone::Heading,
                        },
                        Span {
                            column: 48,
                            text: badge.into(),
                            tone: if hdr { Tone::Later } else { Tone::Value },
                        },
                    ],
                },
                Row {
                    band: Band::Plain,
                    spans: vec![Span {
                        column: 0,
                        text: path.into(),
                        tone: Tone::Text,
                    }],
                },
            ],
            tabs: Vec::new(),
            active_tab: 0,
        }
    }

    /// Shows a brief top-centered glass notification with the saved PNG path.
    /// Does not disturb an open F10 menu or another active toast.
    pub fn try_show_screenshot(
        heading: &str,
        path: &str,
        badge: &str,
        hdr: bool,
    ) -> Option<impl Drop + use<>> {
        let panel = Self::screenshot(heading, path, badge, hdr);
        Self::try_show_toast(panel)
    }

    fn try_show_toast(panel: Panel) -> Option<impl Drop + use<>> {
        if super::menu_shown() {
            return None;
        }
        let slot = &super::SLOTS[Place::Middle as usize];
        let previous = slot
            .panel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(number, _)| *number);
        // Rasterize text, gradients and shadows before publishing to Present.
        let height = crate::dlss::output_size()
            .map(|(_, h)| h)
            .or_else(|| crate::host::shown_dpi().map(|(_, h)| h))
            .filter(|h| (360..=16384).contains(h))
            .unwrap_or(1080);
        let scale = toast_scale(height);
        let compact = draw_screenshot(&panel, scale, glass_theme());
        let first_upload = (!super::legacy_menu_forced())
            .then(|| top_centered(compact.clone(), height, TOAST_W));
        let mut current = slot.panel.lock().unwrap_or_else(|e| e.into_inner());
        if super::menu_shown() || current.as_ref().map(|(n, _)| *n) != previous {
            return None;
        }
        let number = super::NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
        *TOAST_CARD.lock().unwrap_or_else(|e| e.into_inner()) = Some(ToastCard {
            number,
            panel: panel.clone(),
            compact,
            first_upload,
        });
        *current = Some((number, panel));
        super::mark_shown(Place::Middle);
        Some(ToastGuard(number))
    }
}

fn draw_screenshot(panel: &Panel, s: f32, theme: &GlassTheme) -> Canvas {
    let header = &panel.rows[0].spans;
    let badge = &header[1];
    let accent = if badge.tone == Tone::Later {
        theme.accent_warm
    } else {
        theme.accent_primary
    };
    let mut canvas = Canvas::new((TOAST_W * s).round() as u32, (108.0 * s).ceil() as u32);
    let r = |x, y, w, h| Rect::new(x * s, y * s, w * s, h * s);
    let card = r(12.0, 10.0, 536.0, 84.0);
    let radius = 22.0 * s;
    canvas.drop_shadow_rounded_rect(
        card,
        radius,
        11.0 * s,
        3.0 * s,
        theme.shadow_rgb,
        theme.shadow_alpha,
    );
    canvas.fill_rounded_rect_grad_v(card, radius, theme.shell_top, theme.shell_bottom);
    canvas.fill_radial_glow(
        50.0 * s,
        28.0 * s,
        180.0 * s,
        102.0 * s,
        rgba(accent, 45),
        card,
        radius,
    );
    canvas.fill_rounded_rect_stops_h(r(35.0, 10.0, 490.0, 2.0), s, &theme.horizon_stops);

    // Camera silhouette inside a tinted medal.
    let ink = rgba(blend(accent, theme.palette.fg, 0.32), 255);
    canvas.fill_circle(58.0 * s, 52.0 * s, 27.0 * s, rgba(accent, 34));
    canvas.stroke_circle(58.0 * s, 52.0 * s, 27.0 * s, s, rgba(accent, 120));
    canvas.fill_rounded_rect(r(43.0, 44.0, 30.0, 20.0), 4.0 * s, ink);
    canvas.fill_rounded_rect(r(50.0, 40.0, 12.0, 6.0), 2.0 * s, ink);
    canvas.fill_circle(58.0 * s, 54.0 * s, 6.0 * s, rgba(theme.palette.bg, 255));
    canvas.stroke_circle(58.0 * s, 54.0 * s, 6.0 * s, 1.5 * s, rgba(theme.palette.fg, 220));
    canvas.fill_circle(58.0 * s, 54.0 * s, 2.5 * s, ink);

    canvas.draw_text_ellipsis(
        101.0 * s,
        28.0 * s,
        345.0 * s,
        FontStyle::UiSemi,
        14.0 * s,
        ink,
        &header[0].text,
    );
    canvas.draw_text_ellipsis(
        100.0 * s,
        50.0 * s,
        345.0 * s,
        FontStyle::UiBold,
        15.0 * s,
        rgba(theme.palette.fg, 255),
        &panel.rows[1].spans[0].text,
    );
    let chip = r(459.0, 35.0, 72.0, 34.0);
    canvas.fill_rounded_rect(chip, 17.0 * s, rgba(accent, 34));
    let font = if badge.text.len() > 4 { 14.0 } else { 17.0 };
    let (_, h) = Canvas::measure_text(FontStyle::Numeric, font * s, &badge.text);
    canvas.draw_text(
        495.0 * s,
        chip.center_y() - h * 0.5,
        FontStyle::Numeric,
        font * s,
        rgba(theme.palette.fg, 255),
        TextAlign::Center,
        &badge.text,
    );
    canvas
}

fn toast_scale(height: u32) -> f32 {
    (height as f32 / 1080.0).clamp(0.75, 1.75)
}

// The compositor centers its upload. Extend only the narrow transparent
// strip below the card to anchor it at the top, clear of the reticle.
// Never add padding to the opaque copy fallback.
fn top_centered(mut card: Canvas, out_h: u32, card_w: f32) -> Canvas {
    let scale = card.width as f32 / card_w;
    card.height = out_h - 2 * (24.0 * scale).round() as u32;
    card.pixels
        .resize(card.width as usize * card.height as usize, [0; 4]);
    card
}

fn toast_canvas(
    panel: &Panel,
    out_w: u32,
    out_h: u32,
    blended: bool,
) -> Option<(Canvas, MenuLayout)> {
    if out_w < 640 || out_h < 360 {
        return None;
    }
    let scale = toast_scale(out_h).min(out_w as f32 / TOAST_W);
    // Move the prebuilt upload into the first present. Repaints on the F10
    // telemetry worker reuse the small card without rasterizing text.
    let ready = TOAST_CARD
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .filter(|c| c.panel == *panel && c.compact.width == (TOAST_W * scale).round() as u32)
        .map(|c| {
            if blended && let Some(upload) = c.first_upload.take() {
                return upload;
            }
            c.compact.clone()
        });
    let mut canvas = ready.unwrap_or_else(|| draw_screenshot(panel, scale, glass_theme()));
    if blended {
        canvas = top_centered(canvas, out_h, TOAST_W);
    }
    let layout = MenuLayout {
        scale,
        canvas_w: canvas.width,
        canvas_h: canvas.height,
        origin_x: ((out_w - canvas.width) / 2) as f32,
        origin_y: ((out_h - canvas.height) / 2) as f32,
        ..MenuLayout::default()
    };
    Some((canvas, layout))
}

/// Fast premultiplied RGBA render for hardware alpha-blended presentation:
/// skips both CPU un-premultiply division AND the unused opaque RGB fallback.
pub(crate) fn paint_settings_panel_premul(
    panel: &Panel,
    out_w: u32,
    out_h: u32,
) -> Option<(u32, u32, Vec<[u8; 4]>, MenuLayout)> {
    if is_screenshot_toast(panel) {
        let (canvas, layout) = toast_canvas(panel, out_w, out_h, true)?;
        return Some((canvas.width, canvas.height, canvas.pixels, layout));
    }
    let theme = glass_theme();
    let (canvas, layout) = render_live_menu(panel, out_w, out_h, theme, TelemetrySnapshot::capture_live())?;
    Some((canvas.width, canvas.height, canvas.pixels, layout))
}

/// Renders a live [`Panel`] using the Tequila Glassmorphism Bento renderer if
/// it is a settings menu, returning straight-alpha RGBA pixels, solid fallback
/// RGB pixels, and its computed [`MenuLayout`].
#[allow(dead_code)]
pub(crate) fn paint_settings_panel(
    panel: &Panel,
    out_w: u32,
    out_h: u32,
) -> Option<(u32, u32, Vec<[u8; 4]>, Vec<[u8; 3]>, MenuLayout)> {
    let theme = glass_theme();
    let (canvas, layout) = render_live_menu(panel, out_w, out_h, theme, TelemetrySnapshot::capture_live())?;
    let rgba = canvas.to_straight_rgba();
    let rgb = canvas.composite_over_rgb(theme.palette.bg);
    Some((canvas.width, canvas.height, rgba, rgb, layout))
}

/// Solid-RGB fallback render when the D3D12 alpha-blend pipeline is unavailable.
pub(crate) fn paint_settings_panel_solid(
    panel: &Panel,
    out_w: u32,
    out_h: u32,
) -> Option<(u32, u32, Vec<[u8; 3]>, MenuLayout)> {
    if is_screenshot_toast(panel) {
        let (canvas, layout) = toast_canvas(panel, out_w, out_h, false)?;
        let rgb = canvas.composite_over_rgb(glass_theme().palette.bg);
        return Some((canvas.width, canvas.height, rgb, layout));
    }
    let theme = glass_theme();
    let (canvas, layout) = render_live_menu(panel, out_w, out_h, theme, TelemetrySnapshot::capture_live())?;
    let rgb = canvas.composite_over_rgb(theme.palette.bg);
    Some((canvas.width, canvas.height, rgb, layout))
}

// ============================================================================
// Standalone Interactive State Machine (Keyboard, Controller & Mouse Support)
// ============================================================================

/// High-level navigation / edit actions from keyboard or controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum MenuAction {
    Up,
    Down,
    Left,
    Right,
    PrevTab,
    NextTab,
    Confirm,
    Back,
    ResetDefault,
}

/// Interactive setting control value inside [`TequilaMenuState`].
#[derive(Debug, Clone, PartialEq)]
#[allow(dead_code)]
pub(crate) enum SettingControl {
    Toggle { value: bool, default: bool },
    Segmented { choices: Vec<String>, index: usize, default: usize },
    Slider {
        value: f32,
        min: f32,
        max: f32,
        step: f32,
        default: f32,
        unit: String,
    },
}

/// Interactive setting item inside a [`MenuPage`].
#[derive(Debug, Clone, PartialEq)]
#[allow(dead_code)]
pub(crate) struct MenuItem {
    pub(crate) label: String,
    pub(crate) about: String,
    pub(crate) effect: String,
    pub(crate) when_text: String,
    pub(crate) when_tone: Tone,
    pub(crate) control: SettingControl,
}

/// One tab page inside [`TequilaMenuState`].
#[derive(Debug, Clone, PartialEq)]
#[allow(dead_code)]
pub(crate) struct MenuPage {
    pub(crate) name: String,
    pub(crate) subtitle: String,
    pub(crate) items: Vec<MenuItem>,
}

/// Full interactive Tequila F10 menu state machine with zero work when closed.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(crate) struct TequilaMenuState {
    open: bool,
    pub(crate) pages: Vec<MenuPage>,
    pub(crate) active_tab: usize,
    pub(crate) cursors: Vec<usize>,
    pub(crate) scroll_tops: Vec<usize>,
    pub(crate) editing: bool,
    pub(crate) hovered: Option<HitTarget>,
    pub(crate) dragging_slider: Option<usize>,
    pub(crate) telemetry: TelemetrySnapshot,
    pub(crate) limiter_text: String,
    pub(crate) limiter_tone: Tone,
    pub(crate) status_note: String,
    pub(crate) status_tone: Tone,
    generation: u64,
}

#[allow(dead_code)]
impl TequilaMenuState {
    pub(crate) fn new(pages: Vec<MenuPage>) -> Self {
        let n = pages.len();
        Self {
            open: false,
            pages,
            active_tab: 0,
            cursors: vec![0; n],
            scroll_tops: vec![0; n],
            editing: false,
            hovered: None,
            dragging_slider: None,
            telemetry: TelemetrySnapshot::default(),
            limiter_text: "measuring...".to_owned(),
            limiter_tone: Tone::Dim,
            status_note: String::new(),
            status_tone: Tone::Dim,
            generation: 0,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn open(&mut self) {
        if !self.open {
            self.open = true;
            self.generation += 1;
        }
    }

    pub(crate) fn close(&mut self) {
        if self.open {
            self.open = false;
            self.editing = false;
            self.hovered = None;
            self.dragging_slider = None;
            self.generation += 1;
        }
    }

    pub(crate) fn toggle(&mut self) {
        if self.open {
            self.close();
        } else {
            self.open();
        }
    }

    pub(crate) fn current_cursor(&self) -> usize {
        self.cursors.get(self.active_tab).copied().unwrap_or(0)
    }

    /// Paints the menu ONLY when open; returns `None` immediately with zero
    /// allocations when hidden.
    pub(crate) fn paint_if_open(
        &self,
        out_w: u32,
        out_h: u32,
        theme: &GlassTheme,
    ) -> Option<(Canvas, MenuLayout)> {
        if !self.open {
            return None;
        }
        let model = self.to_model();
        render_menu(&model, out_w, out_h, theme)
    }

    pub(crate) fn handle_action(&mut self, action: MenuAction) -> bool {
        if !self.open || self.pages.is_empty() {
            return false;
        }
        let page_count = self.pages.len();
        let tab = self.active_tab.min(page_count - 1);
        let item_count = self.pages[tab].items.len();

        if self.editing {
            if item_count == 0 {
                self.editing = false;
                return true;
            }
            let cur = self.cursors[tab].min(item_count - 1);
            match action {
                MenuAction::Left => self.adjust_item(tab, cur, -1),
                MenuAction::Right => self.adjust_item(tab, cur, 1),
                MenuAction::ResetDefault => self.reset_item(tab, cur),
                MenuAction::Confirm | MenuAction::Back => {
                    self.editing = false;
                }
                _ => return false,
            }
            self.generation += 1;
            return true;
        }

        match action {
            MenuAction::Up if item_count > 0 => {
                let c = &mut self.cursors[tab];
                *c = (*c + item_count - 1) % item_count;
                self.ensure_visible(tab);
            }
            MenuAction::Down if item_count > 0 => {
                let c = &mut self.cursors[tab];
                *c = (*c + 1) % item_count;
                self.ensure_visible(tab);
            }
            MenuAction::PrevTab | MenuAction::Left => {
                self.active_tab = (tab + page_count - 1) % page_count;
            }
            MenuAction::NextTab | MenuAction::Right => {
                self.active_tab = (tab + 1) % page_count;
            }
            MenuAction::Confirm if item_count > 0 => {
                let cur = self.cursors[tab].min(item_count - 1);
                if let SettingControl::Toggle { value, .. } = &mut self.pages[tab].items[cur].control {
                    *value = !*value;
                } else {
                    self.editing = true;
                }
            }
            MenuAction::ResetDefault if item_count > 0 => {
                let cur = self.cursors[tab].min(item_count - 1);
                self.reset_item(tab, cur);
            }
            MenuAction::Back => {
                self.close();
                return true;
            }
            _ => return false,
        }
        self.generation += 1;
        true
    }

    pub(crate) fn handle_pointer_move(
        &mut self,
        out_w: u32,
        out_h: u32,
        cursor: [f32; 2],
    ) -> Option<HitTarget> {
        if !self.open {
            return None;
        }
        let model = self.to_model();
        let layout = MenuLayout::compute(&model, out_w, out_h)?;
        if let Some(vis_idx) = self.dragging_slider {
            self.drag_slider_at(&layout, out_w, out_h, cursor, vis_idx);
            return Some(HitTarget::SliderTrack(vis_idx));
        }
        let hit = layout.hit_test(out_w, out_h, cursor);
        if self.hovered != hit {
            self.hovered = hit;
            self.generation += 1;
        }
        hit
    }

    pub(crate) fn handle_pointer_down(
        &mut self,
        out_w: u32,
        out_h: u32,
        cursor: [f32; 2],
    ) -> Option<HitTarget> {
        if !self.open {
            return None;
        }
        let model = self.to_model();
        let layout = MenuLayout::compute(&model, out_w, out_h)?;
        let hit = layout.hit_test(out_w, out_h, cursor)?;
        let tab = self.active_tab;
        let top = self.scroll_tops.get(tab).copied().unwrap_or(0);
        match hit {
            HitTarget::Tab(idx) => {
                if idx < self.pages.len() {
                    self.active_tab = idx;
                    self.editing = false;
                }
            }
            HitTarget::Toggle(vis_idx) => {
                let idx = top + vis_idx;
                if idx < self.pages[tab].items.len() {
                    self.cursors[tab] = idx;
                    self.editing = false;
                    if let SettingControl::Toggle { value, .. } = &mut self.pages[tab].items[idx].control {
                        *value = !*value;
                    }
                }
            }
            HitTarget::Row(vis_idx) => {
                let idx = top + vis_idx;
                if idx < self.pages[tab].items.len() {
                    let already = self.cursors[tab] == idx;
                    self.cursors[tab] = idx;
                    if already {
                        if let SettingControl::Toggle { value, .. } = &mut self.pages[tab].items[idx].control {
                            *value = !*value;
                        } else {
                            self.editing = !self.editing;
                        }
                    } else {
                        self.editing = false;
                    }
                }
            }
            HitTarget::SliderReset(vis_idx) => {
                let idx = top + vis_idx;
                if idx < self.pages[tab].items.len() {
                    self.cursors[tab] = idx;
                    self.reset_item(tab, idx);
                }
            }
            HitTarget::SliderTrack(vis_idx) => {
                let idx = top + vis_idx;
                if idx < self.pages[tab].items.len() {
                    self.cursors[tab] = idx;
                    self.dragging_slider = Some(vis_idx);
                    self.drag_slider_at(&layout, out_w, out_h, cursor, vis_idx);
                }
            }
        }
        self.hovered = Some(hit);
        self.generation += 1;
        Some(hit)
    }

    pub(crate) fn handle_pointer_up(&mut self) {
        if self.dragging_slider.take().is_some() {
            self.generation += 1;
        }
    }

    fn drag_slider_at(
        &mut self,
        layout: &MenuLayout,
        out_w: u32,
        out_h: u32,
        cursor: [f32; 2],
        vis_idx: usize,
    ) {
        let Some(sl) = layout.sliders.iter().find(|s| s.row_index == vis_idx) else {
            return;
        };
        let (lx, _) = layout.cursor_to_local(out_w, out_h, cursor);
        let frac = ((lx - sl.track_rect.x) / sl.track_rect.w.max(1.0)).clamp(0.0, 1.0);
        let tab = self.active_tab;
        let idx = self.scroll_tops.get(tab).copied().unwrap_or(0) + vis_idx;
        if let Some(item) = self.pages.get_mut(tab).and_then(|p| p.items.get_mut(idx))
            && let SettingControl::Slider {
                value,
                min,
                max,
                step,
                ..
            } = &mut item.control
        {
            let raw = *min + frac * (*max - *min);
            let snapped = if *step > 0.0 {
                (*min + ((raw - *min) / *step).round() * *step).clamp(*min, *max)
            } else {
                raw.clamp(*min, *max)
            };
            if (*value - snapped).abs() > 1e-4 {
                *value = snapped;
                self.generation += 1;
            }
        }
    }

    fn adjust_item(&mut self, tab: usize, cur: usize, delta: i32) {
        match &mut self.pages[tab].items[cur].control {
            SettingControl::Toggle { value, .. } => *value = !*value,
            SettingControl::Segmented { choices, index, .. } if !choices.is_empty() => {
                let n = choices.len() as i32;
                *index = ((*index as i32 + delta).rem_euclid(n)) as usize;
            }
            SettingControl::Slider {
                value,
                min,
                max,
                step,
                ..
            } => {
                *value = (*value + *step * delta as f32).clamp(*min, *max);
            }
            _ => {}
        }
    }

    fn reset_item(&mut self, tab: usize, cur: usize) {
        match &mut self.pages[tab].items[cur].control {
            SettingControl::Toggle { value, default } => *value = *default,
            SettingControl::Segmented { index, default, .. } => *index = *default,
            SettingControl::Slider { value, default, .. } => *value = *default,
        }
    }

    fn ensure_visible(&mut self, tab: usize) {
        let at = self.cursors[tab];
        let top = &mut self.scroll_tops[tab];
        if at < *top {
            *top = at;
        } else if at >= *top + VISIBLE_ROWS {
            *top = at + 1 - VISIBLE_ROWS;
        }
    }

    pub(crate) fn to_model(&self) -> MenuModel {
        let tabs: Vec<String> = self.pages.iter().map(|p| p.name.clone()).collect();
        let tab = self.active_tab.min(self.pages.len().saturating_sub(1));
        let page = self.pages.get(tab);
        let top = self.scroll_tops.get(tab).copied().unwrap_or(0);
        let cursor = self.cursors.get(tab).copied().unwrap_or(0);
        let hovered_tab = match self.hovered {
            Some(HitTarget::Tab(t)) => Some(t),
            _ => None,
        };
        let hovered_row = match self.hovered {
            Some(HitTarget::Row(r) | HitTarget::Toggle(r) | HitTarget::SliderTrack(r) | HitTarget::SliderReset(r)) => {
                Some(r)
            }
            _ => None,
        };

        let mut rows = Vec::new();
        let mut selected_about = String::new();
        let mut selected_effect = String::new();
        let mut effect_tone = Tone::Now;
        let mut total_items = 0usize;
        let mut page_subtitle = String::new();

        if let Some(page) = page {
            total_items = page.items.len();
            page_subtitle = page.subtitle.clone();
            if let Some(sel) = page.items.get(cursor) {
                selected_about = sel.about.clone();
                selected_effect = sel.effect.clone();
                effect_tone = sel.when_tone;
            }
            for (slot, item) in page.items.iter().skip(top).take(VISIBLE_ROWS).enumerate() {
                let selected = top + slot == cursor;
                let hovered = hovered_row == Some(slot);
                let control = match &item.control {
                    SettingControl::Toggle { value, default } => RowControl::Toggle {
                        on: *value,
                        is_default: *value == *default,
                    },
                    SettingControl::Segmented { choices, index, .. } => {
                        let text = choices
                            .get(*index)
                            .cloned()
                            .unwrap_or_else(|| "default".to_owned());
                        if selected && self.editing {
                            RowControl::SegmentedEdit { value: text }
                        } else {
                            RowControl::Choice { value: text }
                        }
                    }
                    SettingControl::Slider {
                        value,
                        min,
                        max,
                        default,
                        unit,
                        ..
                    } => {
                        let frac = if *max > *min {
                            ((*value - *min) / (*max - *min)).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let value_text = if unit.is_empty() {
                            format!("{value:.0}")
                        } else {
                            format!("{value:.0} {unit}")
                        };
                        RowControl::Slider {
                            value_text,
                            fraction: frac,
                            start_col: 34,
                            end_col: 57,
                            reset_col: 60,
                            reset_enabled: (*value - *default).abs() > 1e-3,
                            editing: selected && self.editing,
                        }
                    }
                };
                rows.push(MenuRowView {
                    label: item.label.clone(),
                    control,
                    when_text: item.when_text.clone(),
                    when_tone: item.when_tone,
                    selected,
                    hovered,
                });
            }
        }

        let hints = if self.editing {
            vec![
                HintItem { key: "Left/Right".into(), action: "Adjust".into() },
                HintItem { key: "Enter / A".into(), action: "Apply".into() },
                HintItem { key: "Esc / B".into(), action: "Cancel".into() },
            ]
        } else {
            vec![
                HintItem { key: "Arrows / D-Pad".into(), action: "Navigate".into() },
                HintItem { key: "L/R / LB·RB".into(), action: "Tab".into() },
                HintItem { key: "Enter / A".into(), action: "Toggle / Edit".into() },
                HintItem { key: "Esc / B".into(), action: "Close".into() },
                HintItem { key: "F10".into(), action: "Hide".into() },
            ]
        };

        MenuModel {
            tabs,
            active_tab: tab,
            hovered_tab,
            page_subtitle,
            cursor_one_based: if total_items == 0 { 0 } else { cursor + 1 },
            total_items,
            scroll_top: top,
            rows,
            selected_about,
            selected_effect,
            effect_tone,
            status_note: self.status_note.clone(),
            status_tone: self.status_tone,
            limiter_text: self.limiter_text.clone(),
            limiter_tone: self.limiter_tone,
            hints,
            telemetry: self.telemetry.clone(),
        }
    }
}

/// Pure-Rust PNG encoder (`zlib_rs` + CRC32) for test visual previews.
#[cfg(test)]
pub(crate) fn encode_png_rgb(width: u32, height: u32, rgb: &[[u8; 3]]) -> Vec<u8> {
    assert_eq!(rgb.len(), (width * height) as usize);
    let mut raw = Vec::with_capacity((height as usize) * (1 + width as usize * 3));
    for y in 0..height as usize {
        raw.push(0u8); // Filter type 0 (None)
        for &[r, g, b] in &rgb[y * width as usize..(y + 1) * width as usize] {
            raw.extend_from_slice(&[r, g, b]);
        }
    }
    let mut compressed = vec![0u8; raw.len() + raw.len() / 16 + 128];
    let config = zlib_rs::DeflateConfig::new(6);
    let (out_slice, rc) = zlib_rs::compress_slice(&mut compressed, &raw, config);
    assert_eq!(rc, zlib_rs::ReturnCode::Ok, "zlib compress failed: {rc:?}");
    let idat = out_slice.to_vec();

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }
    fn push_chunk(dst: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
        dst.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = dst.len();
        dst.extend_from_slice(&kind);
        dst.extend_from_slice(data);
        let crc = crc32(&dst[start..]);
        dst.extend_from_slice(&crc.to_be_bytes());
    }

    let mut png = Vec::with_capacity(idat.len() + 128);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 2; // color type: Truecolor RGB
    push_chunk(&mut png, *b"IHDR", &ihdr);
    push_chunk(&mut png, *b"IDAT", &idat);
    push_chunk(&mut png, *b"IEND", &[]);
    png
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::theme::OverlayPalette;
    use crate::overlay::{Row, Span};

    fn sample_panel_picture_page() -> Panel {
        let span = |column: u16, text: &str, tone: Tone| Span {
            column,
            text: text.to_owned(),
            tone,
        };
        let row = |band: Band, spans: Vec<Span>| Row { band, spans };
        Panel {
            columns: 76,
            tabs: Vec::new(),
            active_tab: 0,
            rows: vec![
                row(
                    Band::Title,
                    vec![
                        span(1, "Settings", Tone::Heading),
                        span(34, "[Picture]", Tone::Value),
                        span(44, " HDR & FX ", Tone::Dim),
                        span(55, " Untested ", Tone::Dim),
                        span(66, " Controls ", Tone::Dim),
                    ],
                ),
                row(
                    Band::Plain,
                    vec![
                        span(1, "Limiter:", Tone::Dim),
                        span(
                            10,
                            "GPU (96% busy) - enable Frame Gen or lower DLSS mode",
                            Tone::Value,
                        ),
                    ],
                ),
                row(
                    Band::Plain,
                    vec![
                        span(1, "Display, performance, upscaling, and world density.", Tone::Dim),
                        span(66, "3/19", Tone::Dim),
                    ],
                ),
                row(Band::Rule, vec![]),
                row(
                    Band::Plain,
                    vec![
                        span(2, "Display mode", Tone::Text),
                        span(34, "borderless", Tone::Value),
                        span(60, "now", Tone::Now),
                    ],
                ),
                row(
                    Band::Plain,
                    vec![
                        span(2, "Frame-rate cap", Tone::Text),
                        span(34, "60 fps", Tone::Value),
                        span(60, "now", Tone::Now),
                    ],
                ),
                row(
                    Band::Selected,
                    vec![
                        span(2, "Upscaler mode", Tone::Heading),
                        span(34, "< quality >", Tone::Value),
                        span(60, "now, resets", Tone::Now),
                    ],
                ),
                row(
                    Band::Plain,
                    vec![
                        span(2, "Upscaler", Tone::Text),
                        span(34, "DLSS", Tone::Value),
                        span(60, "now, resets", Tone::Now),
                    ],
                ),
                row(
                    Band::Plain,
                    vec![
                        span(2, "Ray Reconstruction", Tone::Text),
                        span(34, "on", Tone::Value),
                        span(60, "now", Tone::Now),
                    ],
                ),
                row(
                    Band::Plain,
                    vec![
                        span(2, "Neural Rendering", Tone::Text),
                        span(34, "default (off)", Tone::Value),
                        span(60, "now", Tone::Now),
                    ],
                ),
                row(
                    Band::Plain,
                    vec![
                        span(2, "Frame generation", Tone::Text),
                        span(34, "2x", Tone::Value),
                        span(60, "now", Tone::Now),
                    ],
                ),
                row(
                    Band::Plain,
                    vec![
                        span(2, "NVIDIA Reflex", Tone::Text),
                        span(34, "on + boost", Tone::Value),
                        span(60, "now", Tone::Now),
                    ],
                ),
                row(
                    Band::Plain,
                    vec![
                        span(2, "Reflex 2 Frame Warp", Tone::Text),
                        span(34, "off", Tone::Value),
                        span(60, "now", Tone::Now),
                    ],
                ),
                row(
                    Band::Slider {
                        selected: false,
                        start: 34,
                        end: 57,
                        mark: 41_000,
                    },
                    vec![
                        span(2, "First-person FOV", Tone::Text),
                        span(21, "96 deg", Tone::Value),
                        span(60, "[Reset]", Tone::Text),
                        span(70, "now", Tone::Now),
                    ],
                ),
                row(
                    Band::Plain,
                    vec![
                        span(2, "Texture detail", Tone::Text),
                        span(34, "high", Tone::Value),
                        span(60, "now", Tone::Now),
                    ],
                ),
                row(
                    Band::Plain,
                    vec![
                        span(2, "Sharpening", Tone::Text),
                        span(34, "0.25", Tone::Value),
                        span(60, "now", Tone::Now),
                    ],
                ),
                row(
                    Band::Plain,
                    vec![
                        span(2, "Reflection quality", Tone::Text),
                        span(34, "ultra", Tone::Fixed),
                        span(60, "environment", Tone::Fixed),
                    ],
                ),
                row(
                    Band::Plain,
                    vec![
                        span(2, "Crowd density", Tone::Text),
                        span(34, "100%", Tone::Value),
                        span(60, "next start", Tone::Later),
                    ],
                ),
                row(Band::Rule, vec![]),
                row(
                    Band::Plain,
                    vec![span(
                        1,
                        "Render scale fed into DLSS, FSR, or XeSS before upscaling to output size.",
                        Tone::Text,
                    )],
                ),
                row(
                    Band::Plain,
                    vec![span(
                        1,
                        "Quality delivers crisp 4K detail while freeing significant GPU headroom.",
                        Tone::Text,
                    )],
                ),
                row(
                    Band::Plain,
                    vec![span(
                        1,
                        "Takes effect at once via the layer's live frame reset on confirmation.",
                        Tone::Now,
                    )],
                ),
                row(Band::Plain, vec![span(1, "", Tone::Now)]),
                row(
                    Band::Plain,
                    vec![span(
                        1,
                        "Active: DLSS 4.0 Super Resolution (Preset K) + Ray Reconstruction.",
                        Tone::Later,
                    )],
                ),
                row(Band::Rule, vec![]),
                row(
                    Band::Plain,
                    vec![span(
                        1,
                        "Up/Down move   Left/Right page   A/Enter change   B/Esc close   F10 hide",
                        Tone::Dim,
                    )],
                ),
            ],
        }
    }

    fn sample_telemetry() -> TelemetrySnapshot {
        TelemetrySnapshot {
            fps: Some(39.2),
            frame_ms: Some(25.5),
            gpu_busy: Some(96.0),
            vram_used_gb: Some(12.8),
            vram_budget_gb: Some(16.0),
            output_label: Some("Native 4K".to_owned()),
            upscaler_badge: Some("DLSS · Preset K".to_owned()),
            fg_badge: Some("FG 2x".to_owned()),
            rt_badge: Some("RT ON".to_owned()),
            hdr_badge: Some("HDR10".to_owned()),
        }
    }

    fn sample_interactive_state() -> TequilaMenuState {
        let pages = vec![
            MenuPage {
                name: "Performance".to_owned(),
                subtitle: "Frame pacing, latency, and world density.".to_owned(),
                items: vec![
                    MenuItem {
                        label: "Frame-rate cap".to_owned(),
                        about: "Limits presented frames per second for consistent frame times.".to_owned(),
                        effect: "Takes effect immediately and saves to settings.ini.".to_owned(),
                        when_text: "now".to_owned(),
                        when_tone: Tone::Now,
                        control: SettingControl::Segmented {
                            choices: vec!["30 fps".into(), "40 fps".into(), "60 fps".into(), "uncapped".into()],
                            index: 2,
                            default: 2,
                        },
                    },
                    MenuItem {
                        label: "Ray Reconstruction".to_owned(),
                        about: "AI denoiser replacing hand-tuned ray-tracing filters.".to_owned(),
                        effect: "Takes effect immediately.".to_owned(),
                        when_text: "now".to_owned(),
                        when_tone: Tone::Now,
                        control: SettingControl::Toggle { value: true, default: false },
                    },
                    MenuItem {
                        label: "First-person FOV".to_owned(),
                        about: "Horizontal field of view in degrees at 16:9.".to_owned(),
                        effect: "Previews live and saves on confirm.".to_owned(),
                        when_text: "now".to_owned(),
                        when_tone: Tone::Now,
                        control: SettingControl::Slider {
                            value: 95.0,
                            min: 65.0,
                            max: 120.0,
                            step: 1.0,
                            default: 80.0,
                            unit: "deg".to_owned(),
                        },
                    },
                ],
            },
            MenuPage {
                name: "Upscaling & FG".to_owned(),
                subtitle: "DLSS, FSR, XeSS, and multi-frame generation.".to_owned(),
                items: vec![MenuItem {
                    label: "Frame generation".to_owned(),
                    about: "Multiplies presented frame rate via Streamline or FSR FG.".to_owned(),
                    effect: "Takes effect immediately.".to_owned(),
                    when_text: "now".to_owned(),
                    when_tone: Tone::Now,
                    control: SettingControl::Segmented {
                        choices: vec!["off".into(), "2x".into(), "3x".into(), "4x".into()],
                        index: 1,
                        default: 0,
                    },
                }],
            },
            MenuPage {
                name: "Display & HDR".to_owned(),
                subtitle: "HDR10 mastering, paper white, and screen effects.".to_owned(),
                items: vec![MenuItem {
                    label: "HDR10 Output".to_owned(),
                    about: "Enables BT.2020 PQ output on HDR displays.".to_owned(),
                    effect: "Takes effect at next start.".to_owned(),
                    when_text: "next start".to_owned(),
                    when_tone: Tone::Later,
                    control: SettingControl::Toggle { value: true, default: false },
                }],
            },
        ];
        let mut st = TequilaMenuState::new(pages);
        st.telemetry = sample_telemetry();
        st.limiter_text = "GPU (96% busy) - enable Frame Gen or lower DLSS mode".to_owned();
        st.limiter_tone = Tone::Value;
        st
    }

    #[test]
    fn the_advisors_chip_names_a_problem_only_when_there_is_one() {
        use crate::overlay::advisor::{Diagnosis, GpuFix, Usage, VramFix};
        let usage = Usage { used: 16 << 30, budget: 15 << 30 };
        for (d, tag) in [
            (Diagnosis::Measuring, "LIVE"),
            (Diagnosis::Fine { busy: 78.0 }, "OK"),
            (Diagnosis::GpuBound { busy: 97.0, fix: GpuFix::Resolution }, "GPU BOUND"),
            (Diagnosis::CpuBound { busy: 40.0, frame_generation: true }, "CPU BOUND"),
            (Diagnosis::IdleSaver { cap: 5 }, "IDLE SAVER"),
            (Diagnosis::FrameCap { cap: 30 }, "FPS CAP"),
            (Diagnosis::FrameCap { cap: 60 }, "FPS CAP"),
            (Diagnosis::VramFull { usage, fix: VramFix::RayReconstruction }, "VRAM FULL"),
            (Diagnosis::LowMemory { left: 1 << 30, shared: false }, "LOW MEMORY"),
            (Diagnosis::LowMemory { left: 1 << 30, shared: true }, "SHARED FULL"),
            (Diagnosis::CompilingShaders { left: 42 }, "SHADERS"),
        ] {
            assert_eq!(advisor_tag(&d.summary()), tag, "{d:?}");
        }
    }

    #[test]
    fn canvas_primitives_clip_blend_and_stay_bounds_safe() {
        let theme = GlassTheme::from_palette(OverlayPalette::SUNSET);
        let mut canvas = Canvas::new(240, 140);

        // SDF rounded rect interior/boundary/exterior sign check.
        let box_r = Rect::new(20.0, 20.0, 100.0, 60.0);
        assert!(crate::overlay::canvas::sdf_rounded_rect(70.0, 50.0, box_r, 12.0) < -10.0);
        assert!(crate::overlay::canvas::sdf_rounded_rect(5.0, 5.0, box_r, 12.0) > 10.0);
        // Corner outside rounded radius must have positive distance even inside AABB.
        assert!(crate::overlay::canvas::sdf_rounded_rect(20.5, 20.5, box_r, 12.0) > 0.0);

        // Clip rect strictly prevents drawing outside the clip window.
        canvas.push_clip(Rect::new(40.0, 30.0, 60.0, 40.0));
        canvas.fill_rounded_rect(Rect::new(0.0, 0.0, 240.0, 140.0), 8.0, [255, 116, 190, 255]);
        canvas.pop_clip();
        assert_eq!(canvas.pixels[0], [0, 0, 0, 0], "pixel outside clip must remain transparent");
        assert_eq!(
            canvas.pixels[(45 * 240 + 60) as usize],
            [255, 116, 190, 255],
            "pixel inside clip must be painted"
        );

        // Gradients, glass borders, pill switch, slider, emblem, and out-of-bounds coords.
        canvas.fill_rounded_rect_grad_v(Rect::new(10.0, 10.0, 220.0, 120.0), 14.0, [10, 20, 48, 220], [5, 12, 28, 235]);
        canvas.stroke_glass_rect(Rect::new(10.0, 10.0, 220.0, 120.0), 14.0, 1.0, theme.border_card, theme.top_sheen);
        canvas.draw_pill_switch(Rect::new(150.0, 24.0, 44.0, 22.0), true, true, &theme);
        canvas.draw_pill_switch(Rect::new(150.0, 54.0, 44.0, 22.0), false, false, &theme);
        canvas.draw_slider(Rect::new(30.0, 96.0, 140.0, 6.0), 0.65, true, &theme);
        canvas.draw_tequila_emblem(Rect::new(24.0, 24.0, 32.0, 32.0), &theme);

        // Degenerate / negative / NaN / huge bounds must never panic.
        canvas.fill_rounded_rect(Rect::new(-500.0, -500.0, 10.0, 10.0), 4.0, [255, 0, 0, 255]);
        canvas.fill_rounded_rect(Rect::new(f32::NAN, 0.0, 50.0, 50.0), 4.0, [255, 0, 0, 255]);
        canvas.fill_rounded_rect(Rect::new(0.0, 0.0, 0.0, 0.0), 4.0, [255, 0, 0, 255]);
        canvas.drop_shadow_rounded_rect(Rect::new(10.0, 10.0, 50.0, 50.0), 8.0, 0.0, 0.0, [0, 0, 0], 0.5);

        // Straight-alpha roundtrip and opaque RGB compositing preserve bounds.
        let straight = canvas.to_straight_rgba();
        assert_eq!(straight.len(), 240 * 140);
        let solid = canvas.composite_over_rgb([7, 20, 43]);
        assert_eq!(solid.len(), 240 * 140);
    }

    #[test]
    fn the_frame_generation_pill_never_claims_xess_while_it_does_not_generate() {
        // XeSS is in play: its own word, whatever the layer's generator says.
        assert_eq!(fg_badge(Some("XeSS FG 2x".into()), 0, "DLSS"), Some("XeSS FG 2x".into()));
        assert_eq!(fg_badge(Some("XeSS FG waiting".into()), 0, "FG"), Some("XeSS FG waiting".into()));
        assert_eq!(fg_badge(Some("XeSS FG failed".into()), 0, "FG"), Some("XeSS FG failed".into()));
        // Not in play (or FSR stands in for it): the layer's generator at its rate, none at 1x.
        assert_eq!(fg_badge(None, 1, "FSR"), Some("FSR FG 2x".into()));
        assert_eq!(fg_badge(None, 3, "DLSS"), Some("DLSS FG 4x".into()));
        assert_eq!(fg_badge(None, 0, "DLSS"), None);
        // In a test run XeSS never presents: its pill is none.
        assert_eq!(crate::xefg::badge(), None);
    }

    #[test]
    fn live_menu_tracks_telemetry_resize_and_restart_changes() {
        let mut panel = sample_panel_picture_page();
        let theme = GlassTheme::from_palette(OverlayPalette::SUNSET);
        let check = |panel: &Panel, w, h, telemetry: TelemetrySnapshot| {
            let model = MenuModel::from_panel(panel, telemetry.clone()).unwrap();
            let (expected, _) = render_menu(&model, w, h, &theme).unwrap();
            let (actual, layout) = render_live_menu(panel, w, h, &theme, telemetry).unwrap();
            assert!(actual.pixels == expected.pixels);
            assert!(!layout.row_rects.spilled());
        };
        check(&panel, 1280, 720, TelemetrySnapshot::default());
        check(&panel, 1280, 720, sample_telemetry());
        check(&panel, 1600, 900, sample_telemetry());
        let rule = panel.rows.iter().rposition(|r| r.band == Band::Rule).unwrap();
        panel.rows[rule - 1].spans[0].text = "Restart required: XeSS FG 2x".into();
        check(&panel, 1600, 900, sample_telemetry());
    }

    #[test]
    fn a_restart_required_status_is_a_banner() {
        assert_eq!(status_heading(""), ("SESSION SNAPSHOT", false));
        assert_eq!(status_heading("   "), ("SESSION SNAPSHOT", false));
        assert_eq!(status_heading("DLSS Preset K, 2x."), ("ENGINE & STATUS", false));
        assert_eq!(status_heading("XeSS FG 3.0.2 generates 2x"), ("ENGINE & STATUS", false));
        for note in [
            "Restart required: XeSS FG 2x starts with the game.",
            "  restart required: XeSS FG could not start this session (initialization (-3)).",
            "RESTART REQUIRED",
        ] {
            assert_eq!(status_heading(note), ("RESTART REQUIRED", true), "{note}");
        }
        // Multi-byte text shorter than the prefix never panics.
        assert_eq!(status_heading("Ré"), ("ENGINE & STATUS", false));
        assert_eq!(status_heading("Restart"), ("ENGINE & STATUS", false));

        // The F10 report: XeSS picked, the status line says why it is not running; the card renders it.
        let mut panel = sample_panel_picture_page();
        let note = "Restart required: XeSS FG could not start this session (initialization (-3)). FSR frame generation stands in until then.";
        let rule = panel.rows.iter().rposition(|r| r.band == Band::Rule).unwrap();
        panel.rows[rule - 1] = Row { band: Band::Plain, spans: vec![Span { column: 1, text: note.into(), tone: Tone::Later }] };
        let model = MenuModel::from_panel(&panel, sample_telemetry()).unwrap();
        assert_eq!(model.status_note, note);
        assert_eq!(status_heading(&model.status_note), ("RESTART REQUIRED", true));
        let theme = GlassTheme::from_palette(OverlayPalette::SUNSET);
        assert!(render_menu(&model, 1920, 1080, &theme).is_some());
    }

    #[test]
    fn the_hints_say_the_key_that_hides_the_menu() {
        let last = |raw: &str| parse_hints(raw).pop().unwrap().key;
        assert_eq!(last("A/Enter change   B/Esc close   F10 hide"), "F10");
        assert_eq!(last("A/Enter change   B/Esc close   Page Up hide"), "Page Up");
        assert_eq!(last("A/Enter filter/refresh  Esc close  Home hide"), "Home");
        assert_eq!(last("A/Enter filter/refresh   B/Esc close"), "F10");
    }

    #[test]
    fn panel_parser_extracts_tabs_controls_slider_inspector_and_hints() {
        let panel = sample_panel_picture_page();
        assert!(is_settings_menu(&panel));
        let model = MenuModel::from_panel(&panel, sample_telemetry()).expect("valid menu model");
        assert_eq!(model.tabs, vec!["Picture", "HDR & FX", "Untested", "Controls"]);
        assert_eq!(model.active_tab, 0);
        assert_eq!(model.cursor_one_based, 3);
        assert_eq!(model.total_items, 19);
        assert_eq!(model.rows.len(), 14);
        assert!(matches!(model.rows[2].control, RowControl::SegmentedEdit { ref value } if value == "quality"));
        assert!(matches!(model.rows[4].control, RowControl::Toggle { on: true, is_default: false }));
        assert!(matches!(model.rows[5].control, RowControl::Toggle { on: false, is_default: true }));
        assert!(matches!(model.rows[9].control, RowControl::Slider { reset_enabled: true, .. }));
        assert!(matches!(model.rows[12].control, RowControl::EnvLocked { ref value } if value == "ultra"));
        assert!(model.selected_about.contains("DLSS"));
        assert!(model.selected_effect.contains("frame reset"));
        assert!(model.status_note.contains("Preset K"));
        assert!(model.limiter_text.contains("GPU (96% busy)"));
        assert!(!model.hints.is_empty());

        // Minimal non-menu panels must NOT be hijacked by the Tequila menu parser.
        let minimal = Panel {
            columns: 76,
            rows: vec![
                Row { band: Band::Title, spans: vec![] },
                Row { band: Band::Rule, spans: vec![] },
            ],
            tabs: Vec::new(),
            active_tab: 0,
        };
        assert!(!is_settings_menu(&minimal));
    }

    #[test]
    fn live_visual_choices_keep_the_glass_controls_and_preview_hints() {
        for value in [
            "+0.25 EV",
            "D",
            "E",
            "F",
            "1000 nits",
            "RenoDX",
            "Follow upscaler",
        ] {
            let edit = format!("< {value} >");
            assert_eq!(
                classify_row_control(&edit, Tone::Value, "now"),
                RowControl::SegmentedEdit {
                    value: value.to_owned()
                }
            );
            assert_eq!(
                classify_row_control(value, Tone::Value, "now"),
                RowControl::Choice {
                    value: value.to_owned()
                }
            );
        }
        let hints = parse_hints("Left/Right preview   A/Enter keep   B/Esc cancel");
        assert_eq!(
            hints.iter().map(|h| h.action.as_str()).collect::<Vec<_>>(),
            ["Preview", "Keep", "Cancel"]
        );
    }

    #[test]
    fn the_screenshot_card_is_top_centered_premultiplied_and_has_no_controls() {
        let toast = Panel::screenshot("PHOTO SAVED", "Sunset Over Vice.png", "HDR", true);
        assert!(is_settings_menu(&toast));
        assert!(MenuModel::from_panel(&toast, TelemetrySnapshot::default()).is_none());
        assert!(!is_screenshot_toast(&sample_panel_picture_page()));
        for (w, h) in [
            (640, 360),
            (647, 2160),
            (1920, 1080),
            (3440, 1440),
            (3840, 2160),
        ] {
            let (pw, ph, pixels, layout) = paint_settings_panel_premul(&toast, w, h).unwrap();
            assert_eq!(pixels.len(), (pw * ph) as usize);
            assert!(layout.sliders.is_empty() && layout.tab_rects.is_empty());
            assert_eq!(layout.origin_x as u32, (w - pw) / 2);
            assert!(layout.origin_y > 0.0 && layout.origin_y < h as f32 * 0.1);
            assert!(pixels.iter().all(|&[r, g, b, a]| r.max(g).max(b) <= a));
            assert!(pixels.iter().any(|pixel| pixel[3] > 220));
            assert!(
                pixels[(pw * ph / 2) as usize..]
                    .iter()
                    .all(|&p| p == [0; 4])
            );
            let (sw, sh, rgb, _) = paint_settings_panel_solid(&toast, w, h).unwrap();
            assert!(sw <= w && sh < h / 2);
            assert_eq!(rgb.len(), (sw * sh) as usize);
        }
        assert!(paint_settings_panel_premul(&toast, 320, 180).is_none());
    }

    #[test]
    fn a_toast_that_ends_cannot_hide_f10_or_claim_an_open_menu() {
        use crate::overlay;
        let show = || Panel::try_show_screenshot("PHOTO SAVED", "Daredevil Circuit.png", "PNG", false);
        let active = show().expect("vacant middle slot");
        assert!(overlay::menu_shown());
        let panel = Panel::screenshot("PHOTO SAVED", "Daredevil Circuit.png", "PNG", false);
        let first = paint_settings_panel_premul(&panel, 1920, 1080).unwrap();
        let repaint = paint_settings_panel_premul(&panel, 1920, 1080).unwrap();
        assert_eq!(first.2, repaint.2);
        overlay::show(sample_panel_picture_page());
        drop(active);
        assert!(overlay::menu_shown());
        assert!(show().is_none());
        overlay::hide();
        drop(show().expect("menu closed"));
        assert!(!overlay::menu_shown());
        assert!(TOAST_CARD.lock().unwrap().is_none());

        let shot = Panel::try_show_screenshot(
            "PHOTO SAVED",
            r"Pictures\Grand Theft Auto VI\2026-12-22_08-48-50-011.png",
            "PNG",
            false,
        )
        .expect("vacant middle slot for screenshot toast");
        assert!(overlay::menu_shown());
        drop(shot);
        assert!(!overlay::menu_shown());
        assert!(TOAST_CARD.lock().unwrap().is_none());
    }

    #[test]
    fn screenshot_toast_renders_cleanly() {
        let toast = Panel::screenshot(
            "PHOTO SAVED",
            r"Pictures\Grand Theft Auto VI\2026-12-22_08-48-50-011.png",
            "HDR",
            true,
        );
        assert!(is_screenshot_toast(&toast));
        assert!(is_settings_menu(&toast));
        assert!(MenuModel::from_panel(&toast, TelemetrySnapshot::default()).is_none());
        let (pw, ph, pixels, layout) = paint_settings_panel_premul(&toast, 1920, 1080).unwrap();
        assert_eq!(pixels.len(), (pw * ph) as usize);
        assert_eq!(layout.origin_x as u32, (1920 - pw) / 2);
        assert!(pixels.iter().all(|&[r, g, b, a]| r.max(g).max(b) <= a));
        assert!(pixels.iter().any(|pixel| pixel[3] > 220));
    }

    #[test]
    fn renders_cleanly_across_resolutions_and_all_theme_presets() {
        let panel = sample_panel_picture_page();
        let model = MenuModel::from_panel(&panel, sample_telemetry()).unwrap();

        for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3440, 1440), (3840, 2160)] {
            let theme = GlassTheme::from_palette(OverlayPalette::SUNSET);
            let (canvas, layout) = render_menu(&model, w, h, &theme)
                .unwrap_or_else(|| panic!("menu must fit {w}x{h}"));
            assert!(canvas.width <= w && canvas.height <= h, "{w}x{h}");
            assert!(layout.tab_rail.right() < layout.left_card.x);
            assert!(layout.left_card.right() < layout.right_inspector.x);
            assert!(layout.header.bottom() < layout.ribbon.y);
            assert!(layout.ribbon.bottom() < layout.left_card.y);
            assert!(layout.left_card.bottom() < layout.footer.y);
            assert!(layout.right_status.bottom() <= layout.footer.y);
            assert_eq!(layout.tab_rects.len(), 4);
            assert_eq!(layout.row_rects.len(), 14);
            assert_eq!(layout.sliders.len(), 1);
            // Every category item is non-overlapping and fits inside the left rail.
            for rect in &layout.tab_rects {
                assert!(rect.y >= layout.tab_rail.y && rect.bottom() <= layout.tab_rail.bottom());
                assert!(rect.x >= layout.tab_rail.x && rect.right() <= layout.tab_rail.right());
            }
            for pair in layout.tab_rects.windows(2) {
                assert!(pair[0].bottom() <= pair[1].y);
            }
            // Non-empty painted pixels with translucent drop-shadow corners.
            assert_eq!(canvas.pixels[0][3], 0, "outer corner stays transparent for smooth shadow");
            let center = canvas.pixels[((canvas.height / 2) * canvas.width + canvas.width / 2) as usize];
            assert!(center[3] > 180, "menu body must have rich readable opacity");
        }

        // Tiny resolutions refuse cleanly instead of panicking or overflowing.
        let sunset = GlassTheme::from_palette(OverlayPalette::SUNSET);
        assert!(render_menu(&model, 320, 200, &sunset).is_none());

        // Every LARP_OVERLAY_THEME preset renders cleanly.
        for preset in ["sunset", "ember", "obsidian", "paper", "zinc", "chalk", "ink"] {
            let p = OverlayPalette::parse(preset);
            let theme = GlassTheme::from_palette(p);
            let (canvas, _) = render_menu(&model, 1280, 720, &theme)
                .unwrap_or_else(|| panic!("preset {preset} failed"));
            assert!(canvas.width > 0 && canvas.height > 0);
        }
    }

    #[test]
    fn menu_state_navigation_pointer_hit_testing_and_zero_work_when_closed() {
        let theme = GlassTheme::from_palette(OverlayPalette::SUNSET);
        let mut state = sample_interactive_state();

        // Closed state performs zero work and ignores actions/pointer.
        assert!(!state.is_open());
        assert!(state.paint_if_open(1920, 1080, &theme).is_none());
        assert!(!state.handle_action(MenuAction::Down));
        assert!(state.handle_pointer_move(1920, 1080, [0.5, 0.5]).is_none());
        assert!(state.handle_pointer_down(1920, 1080, [0.5, 0.5]).is_none());
        assert_eq!(state.generation(), 0);

        // Open and navigate with keyboard / controller.
        state.open();
        assert!(state.is_open());
        assert_eq!(state.active_tab, 0);
        assert_eq!(state.current_cursor(), 0);

        // Edit segmented option ("Frame-rate cap").
        assert!(state.handle_action(MenuAction::Confirm));
        assert!(state.editing);
        assert!(state.handle_action(MenuAction::Right));
        assert!(state.handle_action(MenuAction::Confirm));
        assert!(!state.editing);
        assert!(matches!(
            state.pages[0].items[0].control,
            SettingControl::Segmented { index: 3, .. }
        ));

        // Move down to toggle ("Ray Reconstruction") and toggle it directly.
        assert!(state.handle_action(MenuAction::Down));
        assert_eq!(state.current_cursor(), 1);
        assert!(state.handle_action(MenuAction::Confirm));
        assert!(matches!(
            state.pages[0].items[1].control,
            SettingControl::Toggle { value: false, .. }
        ));

        // Move down to slider ("First-person FOV"), adjust, then reset to default.
        assert!(state.handle_action(MenuAction::Down));
        assert_eq!(state.current_cursor(), 2);
        assert!(state.handle_action(MenuAction::Confirm));
        assert!(state.handle_action(MenuAction::Right));
        assert!(matches!(
            state.pages[0].items[2].control,
            SettingControl::Slider { value, .. } if (value - 96.0).abs() < 0.01
        ));
        assert!(state.handle_action(MenuAction::ResetDefault));
        assert!(matches!(
            state.pages[0].items[2].control,
            SettingControl::Slider { value, .. } if (value - 80.0).abs() < 0.01
        ));
        assert!(state.handle_action(MenuAction::Confirm));

        // Compute layout and test exact pointer hover, tab click, toggle click, slider drag, and reset click.
        let model = state.to_model();
        let layout = MenuLayout::compute(&model, 1920, 1080).unwrap();
        let to_uv = |rx: f32, ry: f32| -> [f32; 2] {
            [(layout.origin_x + rx) / 1920.0, (layout.origin_y + ry) / 1080.0]
        };

        // Hover & click tab 1 ("Upscaling & FG").
        let t1 = layout.tab_rects[1];
        let uv_t1 = to_uv(t1.x + t1.w * 0.5, t1.center_y());
        assert_eq!(state.handle_pointer_move(1920, 1080, uv_t1), Some(HitTarget::Tab(1)));
        assert_eq!(state.handle_pointer_down(1920, 1080, uv_t1), Some(HitTarget::Tab(1)));
        assert_eq!(state.active_tab, 1);

        // Switch back to tab 0 via PrevTab.
        assert!(state.handle_action(MenuAction::PrevTab));
        assert_eq!(state.active_tab, 0);

        // Click toggle pill on row 1 ("Ray Reconstruction": false -> true).
        let tog = layout.toggle_rects[1].unwrap();
        let uv_tog = to_uv(tog.x + tog.w * 0.5, tog.center_y());
        assert_eq!(state.handle_pointer_down(1920, 1080, uv_tog), Some(HitTarget::Toggle(1)));
        assert!(matches!(
            state.pages[0].items[1].control,
            SettingControl::Toggle { value: true, .. }
        ));

        // Drag slider to far right (max = 120 deg), release, then click Reset pill (back to 80 deg).
        let sl = layout.sliders[0];
        let uv_max = to_uv(sl.track_rect.right(), sl.track_rect.center_y());
        assert_eq!(state.handle_pointer_down(1920, 1080, uv_max), Some(HitTarget::SliderTrack(2)));
        assert!(matches!(
            state.pages[0].items[2].control,
            SettingControl::Slider { value, .. } if (value - 120.0).abs() < 0.01
        ));
        state.handle_pointer_up();
        let uv_reset = to_uv(sl.reset_rect.x + sl.reset_rect.w * 0.5, sl.reset_rect.center_y());
        assert_eq!(state.handle_pointer_down(1920, 1080, uv_reset), Some(HitTarget::SliderReset(2)));
        assert!(matches!(
            state.pages[0].items[2].control,
            SettingControl::Slider { value, .. } if (value - 80.0).abs() < 0.01
        ));

        // Closing via Back stops all rendering again.
        assert!(state.handle_action(MenuAction::Back));
        assert!(!state.is_open());
        assert!(state.paint_if_open(1920, 1080, &theme).is_none());
    }

    #[test]
    fn painted_fov_slider_hit_testing_maps_exact_grid_columns() {
        let panel = sample_panel_picture_page();
        let model = MenuModel::from_panel(&panel, sample_telemetry()).unwrap();
        for (w, h) in [(1280u32, 720u32), (1920, 1080), (2560, 1440), (3840, 2160)] {
            let layout = MenuLayout::compute(&model, w, h).unwrap();
            let sl = layout.sliders[0];
            let to_uv = |lx: f32, ly: f32| -> [f32; 2] {
                [(layout.origin_x + lx) / w as f32, (layout.origin_y + ly) / h as f32]
            };
            // Left end -> start_col (34.0), right end -> end_col (57.0), reset pill -> 62.0 (in 60..67).
            let left_col = layout
                .slider_column(w, h, to_uv(sl.track_rect.x, sl.track_rect.center_y()), false)
                .unwrap();
            let right_col = layout
                .slider_column(w, h, to_uv(sl.track_rect.right(), sl.track_rect.center_y()), false)
                .unwrap();
            let reset_col = layout
                .slider_column(
                    w,
                    h,
                    to_uv(sl.reset_rect.x + sl.reset_rect.w * 0.5, sl.reset_rect.center_y()),
                    false,
                )
                .unwrap();
            assert!((left_col - 34.0).abs() < 0.05, "{w}x{h}: {left_col}");
            assert!((right_col - 57.0).abs() < 0.05, "{w}x{h}: {right_col}");
            assert!((60.0..67.0).contains(&reset_col), "{w}x{h}: {reset_col}");
            // Outside row returns None when not dragging, Some when dragging.
            assert!(layout.slider_column(w, h, [0.5, 0.02], false).is_none());
            assert!(layout.slider_column(w, h, [0.5, 0.02], true).is_some());
        }
    }

    #[test]
    fn tequila_logo_decodes_and_blits_cleanly() {
        let px = tequila_logo_pixels();
        assert_eq!(px.len(), (TEQUILA_LOGO_W as usize) * (TEQUILA_LOGO_H as usize));
        let mut opaque = 0usize;
        for &[r, g, b, a] in px {
            assert!(r <= a && g <= a && b <= a, "premultiplied invariant violated: {:?}", [r, g, b, a]);
            if a > 200 {
                opaque += 1;
            }
        }
        assert!(opaque > 5000, "logo sprite unexpectedly empty ({opaque} opaque pixels)");
        // Corner pixel should remain transparent (no white rectangle halo).
        assert_eq!(px[0][3], 0, "top-left corner must be transparent");

        let mut canvas = Canvas::new(160, 80);
        canvas.draw_premul_rgba_bilinear(
            Rect::new(10.0, 10.0, 110.0, 52.0),
            TEQUILA_LOGO_W,
            TEQUILA_LOGO_H,
            px,
        );
        assert!(
            canvas.pixels.iter().any(|p| p[3] > 200 && p[0] > 140),
            "blitted chrome Tequila logo should paint visible bright pixels"
        );
    }

    /// Generates 1920x1080 PNG previews of BOTH `MenuStyle::Tequila` and
    /// `MenuStyle::Game` with a realistic 11-category `MenuModel` composited
    /// over a twilight Vice-City-inspired backdrop whenever
    /// `TEQUILA_MENU_PREVIEW_DIR` (or `TEQUILA_MENU_PREVIEW_OUT`) is set.
    #[test]
    fn render_1080p_preview_png_when_requested() {
        let dir = std::env::var_os("TEQUILA_MENU_PREVIEW_DIR").map(std::path::PathBuf::from);
        let single = std::env::var_os("TEQUILA_MENU_PREVIEW_OUT").map(std::path::PathBuf::from);
        if dir.is_none() && single.is_none() {
            return;
        }
        let (w, h) = (1920u32, 1080u32);
        let make_scene = || {
            let mut scene = Canvas::new(w, h);
            scene.fill_rounded_rect_grad_v(
                Rect::new(0.0, 0.0, w as f32, h as f32),
                0.0,
                [12, 18, 44, 255],
                [28, 16, 48, 255],
            );
            scene.fill_radial_glow(
                w as f32 * 0.22,
                h as f32 * 0.62,
                780.0,
                340.0,
                [255, 110, 172, 118],
                Rect::new(0.0, 0.0, w as f32, h as f32),
                0.0,
            );
            scene.fill_radial_glow(
                w as f32 * 0.78,
                h as f32 * 0.56,
                720.0,
                320.0,
                [255, 168, 76, 92],
                Rect::new(0.0, 0.0, w as f32, h as f32),
                0.0,
            );
            scene.fill_radial_glow(
                w as f32 * 0.52,
                h as f32 * 0.16,
                840.0,
                300.0,
                [56, 132, 246, 84],
                Rect::new(0.0, 0.0, w as f32, h as f32),
                0.0,
            );
            let horizon_y = 690.0f32;
            scene.fill_rounded_rect_grad_v(
                Rect::new(0.0, horizon_y, w as f32, h as f32 - horizon_y),
                0.0,
                [11, 18, 38, 255],
                [5, 9, 20, 255],
            );
            let buildings = [
                (40.0, 180.0, 90.0),
                (145.0, 250.0, 110.0),
                (270.0, 160.0, 82.0),
                (1540.0, 240.0, 108.0),
                (1660.0, 310.0, 120.0),
                (1795.0, 210.0, 96.0),
            ];
            for (bx, bh, bw) in buildings {
                scene.fill_rounded_rect(
                    Rect::new(bx, horizon_y - bh, bw, bh),
                    2.0,
                    [9, 15, 34, 245],
                );
                scene.fill_hline(bx + 4.0, horizon_y - bh + 2.0, bw - 8.0, 2.0, [255, 116, 190, 140]);
            }
            scene
        };

        let mut panel = sample_panel_picture_page();
        panel.tabs = [
            "Display",
            "Upscaling",
            "Ray Tracing",
            "HDR & FX",
            "Camera & World",
            "Quality",
            "Textures & LOD",
            "Audio",
            "Interface",
            "Controls",
            "Mods",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        panel.active_tab = 1; // Upscaling
        let model = MenuModel::from_panel(&panel, sample_telemetry()).unwrap();
        let theme = GlassTheme::from_palette(OverlayPalette::SUNSET);

        let write_preview = |style: MenuStyle, path: std::path::PathBuf| {
            let mut scene = make_scene();
            let (menu_canvas, layout) = render_menu_styled(&model, w, h, &theme, style).unwrap();
            menu_canvas.composite_onto(&mut scene, layout.origin_x as i32, layout.origin_y as i32);
            let rgb = scene.composite_over_rgb([0, 0, 0]);
            let png = encode_png_rgb(w, h, &rgb);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("create preview dir");
            }
            std::fs::write(&path, png).expect("write preview PNG");
            assert!(path.is_file());
        };

        if let Some(dir) = dir {
            write_preview(MenuStyle::Tequila, dir.join("f10-tequila-style.png"));
            write_preview(MenuStyle::Game, dir.join("f10-game-style.png"));
        }
        if let Some(path) = single {
            write_preview(MenuStyle::Tequila, path);
        }
    }

    #[test]
    fn eleven_categories_fit_both_styles_and_switch_live() {
        let mut panel = sample_panel_picture_page();
        panel.tabs = [
            "Display",
            "Upscaling",
            "Ray Tracing",
            "HDR & FX",
            "Camera & World",
            "Quality",
            "Textures & LOD",
            "Audio",
            "Interface",
            "Controls",
            "Mods",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        panel.active_tab = 6; // Textures & LOD
        let model = MenuModel::from_panel(&panel, sample_telemetry()).unwrap();
        assert_eq!(model.tabs.len(), 11);
        assert_eq!(model.active_tab, 6);
        assert_eq!(model.tabs[6], "Textures & LOD");

        let theme = GlassTheme::from_palette(OverlayPalette::SUNSET);
        for style in [MenuStyle::Tequila, MenuStyle::Game] {
            for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160)] {
                let (canvas, layout) = render_menu_styled(&model, w, h, &theme, style).unwrap();
                assert!(canvas.width <= w && canvas.height <= h);
                assert_eq!(layout.tab_rects.len(), 11);
                for rect in &layout.tab_rects {
                    assert!(rect.y >= layout.tab_rail.y && rect.bottom() <= layout.tab_rail.bottom());
                }
                for pair in layout.tab_rects.windows(2) {
                    assert!(pair[0].bottom() <= pair[1].y);
                }
            }
        }
        // Live style switching updates render output and invalidates cached layout.
        crate::overlay::show(panel.clone());
        crate::overlay::ask_menu_style(MenuStyle::Tequila);
        let a = paint_settings_panel_premul(&panel, 1920, 1080).unwrap();
        crate::overlay::ask_menu_style(MenuStyle::Game);
        let b = paint_settings_panel_premul(&panel, 1920, 1080).unwrap();
        assert_ne!(a.2, b.2, "Game style must render distinctly from Tequila style");
        crate::overlay::ask_menu_style(MenuStyle::Tequila);
        crate::overlay::hide();
    }
}
