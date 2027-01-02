//! The panels there are, where they stand in the picture, and what they are painted from.
//!
//! The data (panels of rows on a grid), the plain way to draw them and where each goes are those of `crates/larp-gpu/src/overlay.rs`; only what hands a
//! picture to the card is not here, and what is painted comes out as pixels ([`lay`]).

#[path = "../../../../crates/larp-gpu/src/overlay/advisor.rs"]
pub mod advisor;
#[path = "../../../../crates/larp-gpu/src/overlay/canvas.rs"]
mod canvas;
#[path = "../../../../crates/larp-gpu/src/overlay/font.rs"]
mod font;
#[path = "../../../../crates/larp-gpu/src/overlay/minibar.rs"]
mod minibar;
#[path = "../../../../crates/larp-gpu/src/overlay/pagefile.rs"]
mod pagefile;
#[path = "../../../../crates/larp-gpu/src/overlay/perf.rs"]
pub mod perf;
#[path = "../../../../crates/larp-gpu/src/overlay/tequila_perf.rs"]
mod tequila_perf;
#[path = "../../../../crates/larp-gpu/src/overlay/tequila_ui.rs"]
mod tequila_ui;
#[path = "../../../../crates/larp-gpu/src/overlay/theme.rs"]
mod theme;
#[path = "../../../../crates/larp-gpu/src/overlay/trophy.rs"]
pub mod trophy;

use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use theme::palette;

/// The colour of a span of text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Heading,
    Text,
    Dim,
    /// A value as it stands.
    Value,
    /// A value fixed elsewhere (by the environment).
    Fixed,
    /// "Takes effect at once".
    Now,
    /// "Takes effect at the next start".
    Later,
    /// A colour of its own (the performance panel's memory pools).
    Rgb([u8; 3]),
}

/// What a row is, which sets its height and its background.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Band {
    Plain,
    /// The panel's title row.
    Title,
    /// The row the cursor is on.
    Selected,
    /// A menu row with an inline track between two grid columns. The mark
    /// is in 65,535ths of the track.
    Slider { selected: bool, start: u16, end: u16, mark: u16 },
    /// A thin row with a line across.
    Rule,
    /// A bar graph across the row, oldest bar first, the newest against
    /// the right margin: each bar's height (255 the row's) and colour.
    /// Its spans are not drawn.
    Bars(Vec<(u8, Tone)>),
    /// A row of two lines' height whose first span is drawn at twice the
    /// size (each of its characters takes two columns); the other spans
    /// stand on its baseline.
    Head,
    /// A thin bar across the row, `thick` pixels high before scaling, a
    /// pixel below the row's top: a dim track, the parts laid on it from
    /// the left (each's length in 65,535ths of the track, and its colour),
    /// and a light mark across the row's height at `mark` (the same
    /// scale). The row is three pixels higher than the bar. Its spans are
    /// not drawn.
    Meter { parts: Vec<(u16, [u8; 3])>, mark: Option<u16>, thick: u8 },
}

/// Text at a column of the panel's grid.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub column: u16,
    pub text: String,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub band: Band,
    pub spans: Vec<Span>,
}

/// A panel: rows of spans on a grid `columns` characters wide (what is
/// past the edge is cut).
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub columns: u16,
    pub rows: Vec<Row>,
    /// Optional structured category tab names for the F10 settings menu.
    /// Empty for legacy panels (which fall back to parsing row 0).
    pub tabs: Vec<String>,
    /// Index of the active tab in [`Self::tabs`].
    pub active_tab: usize,
}

/// A place a panel is drawn at, each with a panel of its own: the middle
/// of the output (the menu's, [`show`]), its top left corner
/// ([`show_in_corner`]), the middle of its top ([`show_at_top`]) and,
/// under that, the advisor's ([`show_alert`]): never over the F9 panel,
/// made smaller to fit, and not drawn while the settings menu shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Middle = 0,
    Corner = 1,
    Top = 2,
    /// In the middle of the top too, below the panel at [`Place::Top`]
    /// while that one shows (the startup progress bar is never covered).
    Alert = 3,
    /// Compact bar pinned to the bottom edge (the quick card).
    Bottom = 4,
}

const PLACES: [Place; 5] = [Place::Middle, Place::Corner, Place::Top, Place::Alert, Place::Bottom];

/// A place's panel: whether it shows, and the panel with its number (one
/// more at each show, over all places).
struct Slot {
    shown: AtomicBool,
    panel: Mutex<Option<(u64, Panel)>>,
}

static TRANSLATOR: OnceLock<fn(&str) -> Option<&'static str>> = OnceLock::new();

/// Registers the runtime localization callback (e.g. `larp_core::i18n::lookup`).
pub fn set_translator(f: fn(&str) -> Option<&'static str>) {
    let _ = TRANSLATOR.set(f);
}

/// Looks up a UI translation key, falling back to `fallback` when unset or missing.
#[inline]
pub(crate) fn tr<'a>(key: &str, fallback: &'a str) -> &'a str {
    TRANSLATOR.get().and_then(|f| f(key)).unwrap_or(fallback)
}

/// Drops cached performance HUD and pipeline-progress backdrops (e.g. after a language change).
pub fn clear_perf_caches() {
    tequila_perf::clear_backdrop_cache();
    tequila_perf::clear_pipeline_backdrop_cache();
}

static SLOTS: [Slot; 5] = [const { Slot { shown: AtomicBool::new(false), panel: Mutex::new(None) } }; 5];
/// Whether any panel shows: the one thing the present reads while none does.
static SHOWN: AtomicBool = AtomicBool::new(false);
/// Held while a place's flag and [`SHOWN`] change together, so that one
/// place hiding does not clear [`SHOWN`] while the other is being shown.
static CHANGING: Mutex<()> = Mutex::new(());
static NUMBER: AtomicU64 = AtomicU64::new(0);

fn put(place: Place, panel: Panel) {
    let slot = &SLOTS[place as usize];
    let number = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
    *slot.panel.lock().unwrap_or_else(|e| e.into_inner()) = Some((number, panel));
    mark_shown(place);
}

fn mark_shown(place: Place) {
    let slot = &SLOTS[place as usize];
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    slot.shown.store(true, Ordering::Release);
    SHOWN.store(true, Ordering::Release);
}

fn take_away(place: Place) {
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    SLOTS[place as usize].shown.store(false, Ordering::Release);
    SHOWN.store(SLOTS.iter().any(|s| s.shown.load(Ordering::Acquire)), Ordering::Release);
}

/// Shows `panel` in the middle from the next present on, in place of the
/// one shown there.
pub fn show(panel: Panel) {
    put(Place::Middle, panel);
}

/// Shows no panel in the middle from the next present on.
pub fn hide() {
    *LAST_MENU_LAYOUT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    HIDES.fetch_add(1, Ordering::Release);
    take_away(Place::Middle);
}

/// One more at each [`hide`]: a menu opened after it must not show a
/// picture of the one before.
static HIDES: AtomicU64 = AtomicU64::new(0);

/// Cached Tequila F10 layout for exact pointer / FOV slider hit-testing.
static LAST_MENU_LAYOUT: Mutex<Option<((u32, u32), MenuStyle, tequila_ui::MenuLayout)>> = Mutex::new(None);

/// Opt-out switch (`LARP_OVERLAY_LEGACY=1`) to fall back to the classic grid F10 menu.
fn legacy_menu_forced() -> bool {
    static LEGACY: OnceLock<bool> = OnceLock::new();
    *LEGACY.get_or_init(|| std::env::var("LARP_OVERLAY_LEGACY").is_ok_and(|v| v.trim() == "1"))
}

/// Shows `panel` in the top left corner from the next present on, in place
/// of the one shown there.
pub(crate) fn show_in_corner(mut panel: Panel) {
    crate::readings::grid(&mut panel);
    put(Place::Corner, panel);
}

/// Shows no panel in the corner from the next present on.
pub(crate) fn hide_corner() {
    take_away(Place::Corner);
}

/// F9 size relative to the monitor's text scale. At 96 DPI, 50% of the
/// normal 0.75 scale would be below the renderer's 0.5 glyph scale floor.
static PANEL_PERCENT: AtomicU32 = AtomicU32::new(100);

/// Resize the F9 panel on its next drawing, within 75% to 200%.
pub fn ask_panel_scale(percent: u32) {
    PANEL_PERCENT.store(percent.clamp(75, 200), Ordering::Relaxed);
}

/// F9 background opacity in percent of the theme's glass (default 80%).
static PANEL_OPACITY: AtomicU32 = AtomicU32::new(80);

/// Set the F9 background opacity on its next drawing, within 20% to 100%.
pub fn ask_panel_opacity(percent: u32) {
    PANEL_OPACITY.store(percent.clamp(20, 100), Ordering::Relaxed);
}

pub use minibar::corner_named;

/// Move the F9 panels to a corner from the next picture on: 0 top left (the default), 1 top right, 2 bottom left, 3 bottom right.
pub fn ask_panel_corner(corner: u32) {
    minibar::ask_corner(corner);
}

/// Whether the F9 panels are at the right, and at the bottom.
pub fn panel_corner() -> [bool; 2] {
    minibar::corner()
}

/// Visual style / layout theme for the F10 in-game settings menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuStyle {
    /// Default translucent Liquid Glass menu matching the Tequila launcher.
    #[default]
    Tequila,
    /// Opt-in dark monochrome style matching the game's own pause/settings menu.
    Game,
}

impl MenuStyle {
    pub fn from_setting(value: Option<f64>) -> Self {
        if value == Some(1.0) { Self::Game } else { Self::Tequila }
    }

    pub fn from_env_str(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "tequila" => Some(Self::Tequila),
            "game" => Some(Self::Game),
            _ => None,
        }
    }
}

const MENU_STYLE_UNSET: u32 = u32::MAX;
static MENU_STYLE: AtomicU32 = AtomicU32::new(MENU_STYLE_UNSET);

/// Switches the F10 settings menu style live. Triggers an immediate repaint
/// and invalidates cached hit-testing layout if the menu is currently open.
pub fn ask_menu_style(style: MenuStyle) {
    let next = style as u32;
    let prev = MENU_STYLE.swap(next, Ordering::Relaxed);
    if prev != next {
        *LAST_MENU_LAYOUT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let mut slot = SLOTS[Place::Middle as usize].panel.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((number, _)) = slot.as_mut() {
            *number = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
        }
    }
}

/// Active F10 settings menu style (respecting `LARP_F10_STYLE` before any live call).
pub fn menu_style() -> MenuStyle {
    match MENU_STYLE.load(Ordering::Relaxed) {
        0 => MenuStyle::Tequila,
        1 => MenuStyle::Game,
        _ => std::env::var("LARP_F10_STYLE")
            .ok()
            .and_then(|s| MenuStyle::from_env_str(&s))
            .unwrap_or(MenuStyle::Tequila),
    }
}

/// The F9 background opacity as a fraction of the theme's glass.
pub(crate) fn panel_opacity() -> f32 {
    PANEL_OPACITY.load(Ordering::Relaxed) as f32 / 100.0
}

/// The requested F9 size before fitting the panel to the output.
pub fn panel_scale() -> u32 {
    PANEL_PERCENT.load(Ordering::Relaxed)
}

/// Shows `panel` in the middle of the top from the next present on, in
/// place of the one shown there.
pub fn show_at_top(panel: Panel) {
    put(Place::Top, panel);
}

/// Shows no panel at the top from the next present on.
pub fn hide_top() {
    tequila_perf::clear_pipeline_backdrop_cache();
    take_away(Place::Top);
}

/// Shows the advisor's `panel` under the top's from the next present on.
pub(crate) fn show_alert(panel: Panel) {
    put(Place::Alert, panel);
}

/// Shows no advisor panel from the next present on.
pub(crate) fn hide_alert() {
    take_away(Place::Alert);
}

/// Shows the compact DLSS 5 bar at the bottom edge of the screen.
pub fn show_at_bottom(panel: Panel) {
    put(Place::Bottom, panel);
}

/// Hides the compact DLSS 5 bar at the bottom edge.
pub fn hide_bottom() {
    take_away(Place::Bottom);
}

/// Whether the settings menu shows (its panel in the middle).
pub fn menu_shown() -> bool {
    SLOTS[Place::Middle as usize].shown.load(Ordering::Acquire)
}

/// F9 can already be open while its worker is still preparing the first panel.
pub fn any_visible() -> bool {
    shown() || perf::panel_open()
}

/// Whether anybody sees how busy the card is: the F9 panel, the settings menu, or the advisor's bar that is always there. (Its alerts are of memory and
/// of pipelines alone.)
pub fn shows_busy() -> bool {
    perf::panel_open() || menu_shown() || advisor::mode() == advisor::Mode::Always
}

/// Whether a panel is to be drawn.
pub(crate) fn shown() -> bool {
    SHOWN.load(Ordering::Acquire)
}

/// A cell of the grid before scaling: the smoothed glyph (10 x 18) and a
/// pixel of space on either side and below it.
const CELL_W: u32 = 12;
const GLYPH_H: u32 = 18;
/// Rows' heights before scaling, and the panel's margin.
const ROW_H: u32 = 26;
const TITLE_H: u32 = 34;
const RULE_H: u32 = 12;
const MARGIN: u32 = 20;

/// How a panel is drawn: the scale of its pixels, and its spacing before
/// scaling.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    /// Pixels of the picture for one before scaling; need not be whole.
    scale: f32,
    /// Around the rows, and between the panel's sides and its text.
    margin: u32,
    /// A plain row's height.
    row: u32,
    /// A line around the panel.
    border: bool,
}

impl Look {
    /// The settings menu's, at a whole scale.
    fn menu(scale: u32) -> Look {
        Look { scale: scale as f32, margin: MARGIN, row: ROW_H, border: true }
    }

    /// The corner and top banner panels: closer set, with a crisp launcher card border.
    fn corner(scale: f32) -> Look {
        Look { scale, margin: 12, row: 22, border: true }
    }

    /// A length before scaling, in the picture's pixels.
    fn px(&self, v: u32) -> u32 {
        (v as f32 * self.scale).round() as u32
    }
}

pub fn accent_rgb() -> [u8; 3] {
    palette().accent
}

pub(crate) fn ok_rgb() -> [u8; 3] {
    palette().ok
}

pub(crate) fn warn_rgb() -> [u8; 3] {
    palette().warn
}

pub(crate) fn danger_rgb() -> [u8; 3] {
    palette().danger
}

pub(crate) fn free_rgb() -> [u8; 3] {
    palette().border_strong
}

pub(crate) fn other_rgb() -> [u8; 3] {
    palette().fg_subtle
}

pub(crate) fn unnamed_rgb() -> [u8; 3] {
    palette().surface_hover
}

fn tone(t: Tone) -> [u8; 3] {
    let p = palette();
    match t {
        Tone::Heading => p.fg,
        Tone::Text => p.text(),
        Tone::Dim => p.fg_muted,
        Tone::Value => p.accent,
        Tone::Fixed => p.warn,
        Tone::Now => p.ok,
        Tone::Later => p.warn,
        Tone::Rgb(colour) => colour,
    }
}

fn row_height(band: &Band, look: &Look) -> u32 {
    match band {
        Band::Title => TITLE_H,
        Band::Rule => RULE_H,
        Band::Bars(_) | Band::Head => 2 * look.row,
        Band::Meter { thick, .. } => u32::from(*thick) + 3,
        Band::Plain | Band::Selected | Band::Slider { .. } => look.row,
    }
}

/// Where the first row starts before scaling: a title row against the
/// border, any other a margin below it.
fn top(panel: &Panel, look: &Look) -> u32 {
    if panel.rows.first().is_some_and(|r| r.band == Band::Title) { 1 } else { look.margin }
}

/// The panel's size in pixels before scaling.
fn size(panel: &Panel, look: &Look) -> (u32, u32) {
    let width = 2 * look.margin + u32::from(panel.columns) * CELL_W;
    let height = top(panel, look) + look.margin + panel.rows.iter().map(|r| row_height(&r.band, look)).sum::<u32>();
    (width, height)
}

/// The largest whole scale at which the menu's panel fits the output, from
/// one for each 1080 rows of it; 0 if it does not fit at 1.
fn scale(panel: &Panel, width: u32, height: u32) -> u32 {
    let (w, h) = size(panel, &Look::menu(1));
    let mut s = (height / 1080).max(1);
    while s > 0 && (w * s > width || h * s > height) {
        s -= 1;
    }
    s
}

/// The pointer's fractional column on the settings slider row. During a
/// drag keep tracking horizontally even if the pointer leaves the row.
/// The cursor is normalized to the client area, which may stretch the output.
pub fn menu_slider_column(output: (u32, u32), cursor: [f32; 2], dragging: bool) -> Option<f32> {
    let slot = &SLOTS[Place::Middle as usize];
    if !slot.shown.load(Ordering::Acquire) {
        return None;
    }
    let guard = slot.panel.lock().unwrap_or_else(|e| e.into_inner());
    let panel = &guard.as_ref()?.1;
    let style = menu_style();
    if !legacy_menu_forced() && tequila_ui::is_settings_menu(panel) {
        let cached = LAST_MENU_LAYOUT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((size, cached_style, layout)) = cached.as_ref()
            && *size == output
            && *cached_style == style
        {
            return layout.slider_column(output.0, output.1, cursor, dragging);
        }
        drop(cached);
        let model = tequila_ui::MenuModel::from_panel(panel, tequila_ui::TelemetrySnapshot::default())?;
        let layout = tequila_ui::MenuLayout::compute_for_style(&model, output.0, output.1, style)?;
        return layout.slider_column(output.0, output.1, cursor, dragging);
    }
    slider_column(panel, output, cursor, dragging)
}

/// What a click at `cursor` lands on in the Tequila settings menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuHit {
    /// A page tab, by index.
    Tab(usize),
    /// A visible setting row, counted from the first one shown.
    Row(usize),
    /// A visible slider row, counted from the first row shown.
    SliderTrack(usize),
    SliderReset(usize),
}

/// Hit-tests a normalized client cursor against the shown settings menu.
/// `None` when the menu is not shown, is the legacy one, or nothing is hit.
pub fn menu_hit(output: (u32, u32), cursor: [f32; 2]) -> Option<MenuHit> {
    let slot = &SLOTS[Place::Middle as usize];
    if !slot.shown.load(Ordering::Acquire) {
        return None;
    }
    let guard = slot.panel.lock().unwrap_or_else(|e| e.into_inner());
    let panel = &guard.as_ref()?.1;
    if legacy_menu_forced() || !tequila_ui::is_settings_menu(panel) {
        return None;
    }
    let style = menu_style();
    let cached = LAST_MENU_LAYOUT.lock().unwrap_or_else(|e| e.into_inner());
    let hit = match cached.as_ref() {
        Some((size, cached_style, layout)) if *size == output && *cached_style == style => layout.hit_test(output.0, output.1, cursor),
        _ => {
            drop(cached);
            let model = tequila_ui::MenuModel::from_panel(panel, tequila_ui::TelemetrySnapshot::default())?;
            tequila_ui::MenuLayout::compute_for_style(&model, output.0, output.1, style)?.hit_test(output.0, output.1, cursor)
        }
    }?;
    Some(match hit {
        tequila_ui::HitTarget::Tab(i) => MenuHit::Tab(i),
        tequila_ui::HitTarget::Row(i) | tequila_ui::HitTarget::Toggle(i) => MenuHit::Row(i),
        tequila_ui::HitTarget::SliderTrack(i) => MenuHit::SliderTrack(i),
        tequila_ui::HitTarget::SliderReset(i) => MenuHit::SliderReset(i),
    })
}

fn slider_column(panel: &Panel, (width, height): (u32, u32), [x, y]: [f32; 2], dragging: bool) -> Option<f32> {
    let s = scale(panel, width, height);
    if s == 0 {
        return None;
    }
    let look = Look::menu(s);
    let (w, h) = size(panel, &look);
    let local = |v: f32, output, extent| (v * output as f32 - ((output - extent * s) / 2) as f32) / s as f32;
    let y = local(y, height, h);
    let mut at = top(panel, &look);
    for row in &panel.rows {
        let bottom = at + row_height(&row.band, &look);
        if matches!(row.band, Band::Slider { .. }) && (dragging || (at as f32..bottom as f32).contains(&y)) {
            return Some((local(x, width, w) - look.margin as f32) / CELL_W as f32);
        }
        at = bottom;
    }
    None
}

/// A panel drawn: `width` x `height` pixels, RGB, rows top to bottom.
pub(crate) struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<[u8; 3]>,
}

/// Draws `panel` as `look` has it. An edge is its place before scaling
/// times the look's scale, rounded to a pixel. A glyph's pixels are laid
/// over the picture by how much of each of the picture's they cover, so
/// text keeps its shape at a scale that is not whole; at a whole scale
/// every pixel is covered wholly or not at all.
fn raster(panel: &Panel, look: Look) -> Picture {
    let p = palette();
    let (w, h) = size(panel, &look);
    let px = |v: u32| look.px(v);
    let (width, height) = (px(w).max(1), px(h).max(1));
    let one = px(1).max(1);
    let mut pixels = vec![p.bg; (width * height) as usize];
    let mut fill = |x0: u32, y0: u32, x1: u32, y1: u32, colour: [u8; 3]| {
        let (x0, x1) = (x0.min(width), x1.min(width));
        for y in y0..y1.min(height) {
            let row = (y * width) as usize;
            if x0 < x1 {
                pixels[row + x0 as usize..row + x1 as usize].fill(colour);
            }
        }
    };
    if look.border {
        fill(0, 0, width, one, p.border_strong);
        fill(0, height - one, width, height, p.border_strong);
        fill(0, 0, one, height, p.border_strong);
        fill(width - one, 0, width, height, p.border_strong);
    }
    let mut y = top(panel, &look);
    // Text, drawn once the bands are down: column, top before scaling, the
    // glyphs' size (1, or 2 for a head row's first span), text, colour.
    let mut texts: Vec<(u32, u32, u32, &str, [u8; 3])> = Vec::new();
    for row in &panel.rows {
        let rh = row_height(&row.band, &look);
        let (y0, y1) = (px(y), px(y + rh));
        match &row.band {
            Band::Title => {
                fill(one, y0, width - one, y1, p.bg_elevated);
                fill(one, y1.saturating_sub(one), width - one, y1, p.border);
            }
            Band::Selected | Band::Slider { selected: true, .. } => {
                let left = px(look.margin / 2);
                let right = width.saturating_sub(left);
                fill(left, y0, right, y1, p.selected_band());
                fill(left, y0, left + px(3).max(1), y1, p.accent);
            }
            Band::Rule => {
                let line = px(y + rh / 2);
                fill(px(look.margin), line, width - px(look.margin), line + one, p.border);
            }
            Band::Bars(bars) => {
                // A baseline, and the bars standing on it in slots of three
                // (two of bar, one of gap) before scaling.
                let (left, right) = (look.margin, w - look.margin);
                let base = y + rh - 1;
                fill(px(left), px(base), px(right), y1, p.border);
                let shown = bars.len().min(((right - left) / 3) as usize);
                let mut x = right - shown as u32 * 3;
                for &(tall, tone_of) in &bars[bars.len() - shown..] {
                    let bar = (u32::from(tall) * (rh - 2) / 255).max(u32::from(tall > 0));
                    fill(px(x), px(base - bar), px(x + 2), px(base), tone(tone_of));
                    x += 3;
                }
                y += rh;
                continue;
            }
            Band::Meter { parts, mark, thick } => {
                let (left, right) = (px(look.margin), px(w - look.margin));
                let (top, bottom) = (px(y + 1), px(y + 1 + u32::from(*thick)));
                let bottom = bottom.max(top + 1);
                fill(left, top, right, bottom, p.surface);
                let along = |at: u64| left + (at * u64::from(right - left) / u64::from(u16::MAX)) as u32;
                let mut at = 0u64;
                for &(len, colour) in parts {
                    let next = (at + u64::from(len)).min(u64::from(u16::MAX));
                    fill(along(at), top, along(next), bottom, colour);
                    at = next;
                }
                if let Some(mark) = mark {
                    let x = along(u64::from(*mark)).min(right - one);
                    fill(x, y0, x + one, y1, p.fg);
                }
                y += rh;
                continue;
            }
            Band::Plain | Band::Head | Band::Slider { selected: false, .. } => {}
        }
        if let Band::Slider { start, end, mark, .. } = row.band {
            let edge = |col| px(look.margin + u32::from(col) * CELL_W);
            let (left, right) = (edge(start), edge(end));
            let mid = y + rh / 2;
            fill(left, px(mid - 2), right, px(mid + 2), p.border_strong);
            let x = left + (u64::from(right.saturating_sub(left)) * u64::from(mark) / u64::from(u16::MAX)) as u32;
            fill(left, px(mid - 2), x, px(mid + 2), p.accent);
            fill(x.saturating_sub(px(3)), px(mid - 8), x + px(3), px(mid + 8), p.fg);
        }
        // Glyphs sit in the middle of their row. In a head row the first
        // span's are twice the size and the others stand on its baseline (a
        // glyph's is 14 of its 18 rows down).
        let head = row.band == Band::Head;
        let first = y + rh.saturating_sub(GLYPH_H * if head { 2 } else { 1 }) / 2;
        for (n, span) in row.spans.iter().enumerate() {
            let (big, at) = match (head, n) {
                (true, 0) => (2, first),
                (true, _) => (1, first + 14),
                (false, _) => (1, first),
            };
            texts.push((u32::from(span.column), at, big, span.text.as_str(), tone(span.tone)));
        }
        y += rh;
    }
    if look.border {
        let stripe = px(2).max(1);
        fill(one, one, width.saturating_sub(one), (one + stripe).min(height), p.accent);
    }
    for (column, top, big, text, colour) in texts {
        for (i, c) in text.chars().enumerate() {
            let column = column + i as u32 * big;
            if column + big > u32::from(panel.columns) {
                break;
            }
            if c == ' ' {
                continue;
            }
            let glyph = font::glyph(c);
            let left = look.margin + column * CELL_W + big;
            // The picture's pixels for one of the glyph's.
            let k = look.scale * big as f32;
            let (x0, y0) = (px(left), px(top));
            // Sampling below uses the rounded origin. Rounding the far
            // edge separately can lose the final partial column or row.
            let x1 = (x0 + (glyph[0].len() as f32 * k).ceil() as u32).min(width);
            let y1 = (y0 + (GLYPH_H as f32 * k).ceil() as u32).min(height);
            for y in y0..y1 {
                let (v0, v1) = ((y - y0) as f32 / k, (y + 1 - y0) as f32 / k);
                for x in x0..x1 {
                    let (u0, u1) = ((x - x0) as f32 / k, (x + 1 - x0) as f32 / k);
                    let mut cover = 0.0f32;
                    for gy in (v0 as usize)..glyph.len().min(v1.ceil() as usize) {
                        let tall = v1.min(gy as f32 + 1.0) - v0.max(gy as f32);
                        for gx in (u0 as usize)..glyph[gy].len().min(u1.ceil() as usize) {
                            if glyph[gy][gx] {
                                cover += tall * (u1.min(gx as f32 + 1.0) - u0.max(gx as f32));
                            }
                        }
                    }
                    let cover = (cover / ((u1 - u0) * (v1 - v0))).clamp(0.0, 1.0);
                    if cover > 0.0 {
                        let at = (y * width + x) as usize;
                        let under = pixels[at];
                        pixels[at] = std::array::from_fn(|n| {
                            (f32::from(under[n]) + (f32::from(colour[n]) - f32::from(under[n])) * cover).round() as u8
                        });
                    }
                }
            }
        }
    }
    Picture {
        width,
        height,
        pixels,
    }
}

// ---- Pixels -------------------------------------------------------------------------------------------------------------------------------

/// A panel as it lies over the picture.
#[derive(Clone)]
pub struct Laid {
    pub at: [u32; 2],
    pub image: Arc<Image>,
}

/// Its pixels, row by row: blue in the lowest byte, green, red, and how much it covers; the colours are multiplied by that.
pub struct Image {
    pub size: [u32; 2],
    pub texels: Vec<u32>,
    inset: u32,
}

impl Image {
    fn of(width: u32, height: u32, rgba: &[[u8; 4]], inset: u32) -> Prepared {
        let texels = rgba.iter().map(|&[r, g, b, a]| u32::from_le_bytes([b, g, r, a])).collect();
        Arc::new(Image { size: [width, height], texels, inset })
    }

    fn plain(picture: &Picture, inset: u32) -> Prepared {
        let texels = picture.pixels.iter().map(|&[r, g, b]| u32::from_le_bytes([b, g, r, 255])).collect();
        Arc::new(Image { size: [picture.width, picture.height], texels, inset })
    }
}

type Prepared = Arc<Image>;

/// What the F9 panel is painted for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CornerOutput {
    width: u32,
    height: u32,
    panel_percent: Option<u32>,
}

impl CornerOutput {
    /// (How bright white is comes in later here: never.)
    fn only_white_changed(self, _: Self) -> bool {
        false
    }
}

const CORNER_INSET: u32 = 16;

/// Account for monitor DPI and stretching the back buffer into the
/// window. Keep the original eighths at 100%. Sixteenths give exact
/// 75% and 125% steps at 96 DPI.
fn scale_for(dpi: u32, client_height: u32, back_height: u32, percent: u32) -> f32 {
    const AT_96_DPI: f32 = 0.75;
    let stretch = if client_height > 0 { back_height as f32 / client_height as f32 } else { 1.0 };
    let asked = percent as f32 / 100.0;
    let steps = if percent == 100 { 8.0 } else { 16.0 };
    ((dpi as f32 / 96.0 * AT_96_DPI * stretch * asked * steps).round() / steps).clamp(0.5, 4.0)
}

fn corner_look(panel: &Panel, output: CornerOutput) -> Option<Look> {
    let (dpi, client_height) = crate::host::shown_dpi().unwrap_or((96, output.height));
    fit_corner(panel, output, dpi, client_height)
}

fn fit_corner(panel: &Panel, output: CornerOutput, dpi: u32, client_height: u32) -> Option<Look> {
    let CornerOutput { width, height, panel_percent, .. } = output;
    let at = |percent| scale_for(dpi, client_height, height, percent);
    let mut look = Look::corner(at(panel_percent.unwrap_or(100)));
    let (w, h) = size(panel, &look);
    let fits = |look: Look| {
        look.px(w + 2 * CORNER_INSET) <= width && look.px(h + 2 * CORNER_INSET) <= height
    };
    if fits(look) {
        return Some(look);
    }

    // Only F9 can shrink. Try smaller presets first, then take smaller
    // steps for tall panels on small outputs at high desktop DPI.
    let requested = panel_percent?;
    for percent in [150, 125, 100, 75] {
        if percent < requested {
            look = Look::corner(at(percent));
            if fits(look) {
                return Some(look);
            }
        }
    }
    while look.scale > 0.5 {
        look.scale -= 1.0 / 16.0;
        if fits(look) {
            return Some(look);
        }
    }
    None
}

/// Where the advisor's panel goes, in the order tried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    /// In the middle under the top's panel, moved right of the F9 panel
    /// it would cover.
    Beside,
    /// Below the F9 panel.
    Under,
}

const SPOTS: [Spot; 2] = [Spot::Beside, Spot::Under];

/// If even the smallest three-line alert cannot fit beside F9, borrow
/// just enough of F9's top inset to fit it underneath. Keep F9's text
/// size and upload unchanged, including on the off-present worker path.
fn corner_y(width: u32, height: u32, w: u32, h: u32, inset: u32, reserve_alert: bool) -> u32 {
    if !reserve_alert {
        return inset;
    }
    let small = Look::corner(0.5);
    let pad = small.px(CORNER_INSET);
    let alert_w = small.px(2 * small.margin + u32::from(advisor::ALERT_COLUMNS) * CELL_W);
    if inset + w + alert_w + 2 * pad <= width {
        return inset;
    }
    let alert_h = small.px(2 * small.margin + 3 * small.row);
    inset.min(height.saturating_sub(h + alert_h + pad))
}

/// The advisor's look: the top's own size (100% of the desktop's text
/// scale), else smaller down to the glyph floor, at the first of
/// [`SPOTS`] it fits at some size. `None` if it fits nowhere.
fn fit_alert(panel: &Panel, output: CornerOutput, room: Room, dpi: u32, client_height: u32) -> Option<Look> {
    let start = Look::corner(scale_for(dpi, client_height, output.height, 100));
    let (w, h) = size(panel, &start);
    for spot in SPOTS {
        let mut look = start;
        loop {
            let (pw, ph, pad) = (look.px(w), look.px(h), look.px(CORNER_INSET));
            if place_alert(output.width, output.height, room, spot, pw, ph, pad).is_some() {
                return Some(look);
            }
            if look.scale <= 0.5 {
                break;
            }
            look.scale = (look.scale - 1.0 / 16.0).max(0.5);
        }
    }
    None
}

/// Where the advisor's panel of `w` x `h` pixels goes in a `width` x
/// `height` output at `spot`, `pad` from its edges; `None` if it does
/// not fit there.
fn place_alert(width: u32, height: u32, room: Room, spot: Spot, w: u32, h: u32, pad: u32) -> Option<(u32, u32)> {
    let mut y = if room.top_bottom > 0 { room.top_bottom + pad / 2 } else { pad };
    let mut left = pad;
    let right = width.checked_sub(pad)?;
    if room.corner_bottom > y {
        match spot {
            Spot::Beside => left = room.corner_right + pad,
            Spot::Under => y = room.corner_bottom + pad / 2,
        }
    }
    if left + w > right || y + h + pad / 2 > height {
        return None;
    }
    Some((((width - w) / 2).clamp(left, right - w), y))
}

/// The first of [`SPOTS`] where the advisor's panel fits, and its place.
fn alert_at(width: u32, height: u32, room: Room, w: u32, h: u32, pad: u32) -> Option<(Spot, u32, u32)> {
    SPOTS.into_iter().find_map(|spot| place_alert(width, height, room, spot, w, h, pad).map(|(x, y)| (spot, x, y)))
}

/// What an alert keeps clear of: the F9 panel's right and lower edges, and the lower edge of the panel at the top (0: not there).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Room {
    reserve_alert: bool,
    corner_right: u32,
    corner_bottom: u32,
    top_bottom: u32,
}

/// Snapshot the new panel under the same lock as its generation. Fitting,
/// rasterizing and uploading all happen after releasing the lock.
fn changed_panel(place: Place, drawn: u64) -> Option<(u64, Panel)> {
    let panel = SLOTS[place as usize].panel.lock().unwrap_or_else(|e| e.into_inner());
    let (number, panel) = panel.as_ref()?;
    (*number != drawn).then(|| (*number, panel.clone()))
}

fn dots(height: u32) -> (u32, u32) {
    crate::host::shown_dpi().unwrap_or((96, height))
}

fn prepare_corner(panel: &Panel, output: CornerOutput) -> Option<Prepared> {
    let mut panel = panel.clone();
    crate::readings::grid(&mut panel);
    let look = corner_look(&panel, output)?;
    Some(Image::plain(&raster(&panel, look), look.px(CORNER_INSET)))
}

/// The bar and its legend: by what the memory is for, and one part for what nobody here counts (the driver's, the upscaler's, the pipelines'). If
/// nothing of that is known, one bar.
fn pools(vram: &mut tequila_perf::VramInfo, colour: [u8; 3]) {
    const REST: [u8; 3] = [0x64, 0x7b, 0xa2];
    let known = vram.pools.iter().filter(|pool| pool.name != "Heap Free").map(|pool| pool.bytes).sum::<u64>();
    let free = vram.pools.iter().filter(|pool| pool.name == "Heap Free").map(|pool| pool.bytes).sum::<u64>();
    let Some((part, bytes)) = crate::readings::rest([known, free], vram.used_bytes, vram.budget_bytes, vram.bar_segments.iter().map(|segment| segment.0).sum()) else {
        vram.pools.clear();
        vram.bar_segments.clear();
        vram.bar_segments.push((crate::readings::usage(vram.used_bytes, vram.budget_bytes), colour));
        return;
    };
    if part > 0.0 {
        vram.bar_segments.push((part, REST));
    }
    if bytes >= 64 << 20 {
        match vram.pools.iter_mut().find(|pool| pool.name == "Other") {
            Some(other) => other.bytes += bytes,
            None => vram.pools.push(tequila_perf::VramPoolEntry { name: "Other", bytes, color: REST, is_no_pool: false }),
        }
    }
}

fn prepare_corner_tequila(snapshot: &tequila_perf::PerfSnapshot, output: CornerOutput) -> Option<Prepared> {
    let (dpi, inside) = dots(output.height);
    let theme = theme::glass_theme();
    let CornerOutput { width, height, panel_percent } = output;
    let mut snapshot = snapshot.clone();
    if crate::of(|now| now.anti_lag2) {
        snapshot.reflex_label = Some("AL2".to_owned());
    }
    if let Some(vram) = &mut snapshot.vram {
        pools(vram, theme.metric);
    }
    if let Some(warp) = snapshot.framewarp.as_mut().filter(|w| w.active) {
        warp.detail = crate::readings::detail(crate::framewarp::overlay_stats());
    }
    let (canvas, inset) = tequila_perf::render_perf_hud_for_output(&snapshot, width, height, dpi, inside, panel_percent.unwrap_or(100), theme)?;
    Some(Image::of(canvas.width, canvas.height, &canvas.pixels, inset))
}

/// What was painted last at a place, and of what. An alert is painted for the room there is.
struct Painted {
    number: u64,
    size: [u32; 2],
    tick: u64,
    room: Room,
    image: Option<Prepared>,
}

static PAINTED: [Mutex<Option<Painted>>; 5] = [const { Mutex::new(None) }; 5];

fn paint(place: Place, panel: &Panel, [width, height]: [u32; 2], room: Room) -> Option<Prepared> {
    let (dpi, inside) = dots(height);
    let theme = theme::glass_theme();
    let plain = |look: Look, inset| Image::plain(&raster(panel, look), inset);
    match place {
        Place::Middle if !legacy_menu_forced() && tequila_ui::is_settings_menu(panel) => {
            let (w, h, rgba, layout) = tequila_ui::paint_settings_panel_premul(panel, width, height)?;
            *LAST_MENU_LAYOUT.lock().unwrap_or_else(|e| e.into_inner()) = Some(((width, height), menu_style(), layout));
            Some(Image::of(w, h, &rgba, 0))
        }
        Place::Middle => Some(scale(panel, width, height)).filter(|&s| s > 0).map(|s| plain(Look::menu(s), 0)),
        Place::Top if !legacy_menu_forced() && tequila_perf::is_pipeline_progress_panel(panel) => {
            let (canvas, inset) = tequila_perf::render_pipeline_progress_for_output(panel, width, height, dpi, inside, theme)?;
            Some(Image::of(canvas.width, canvas.height, &canvas.pixels, inset))
        }
        Place::Alert => {
            let glass = (!legacy_menu_forced()).then(|| tequila_perf::render_alert_for_output(panel, width, height, dpi, inside, theme)).flatten();
            let glass = glass.map(|(canvas, inset)| Image::of(canvas.width, canvas.height, &canvas.pixels, inset));
            // (Where it does not fit so, the plain one may: that is made smaller for the room there is.)
            glass.filter(|i| alert_at(width, height, room, i.size[0], i.size[1], i.inset).is_some()).or_else(|| {
                let output = CornerOutput { width, height, panel_percent: None };
                fit_alert(panel, output, room, dpi, inside).map(|look| plain(look, look.px(CORNER_INSET)))
            })
        }
        Place::Corner | Place::Top => prepare_corner(panel, CornerOutput { width, height, panel_percent: None }),
        Place::Bottom => paint_dlss5_card(panel, width, height),
    }
}

/// Paints the modern Sunset glass square DLSS 5 card anchored to the bottom-right corner.
fn paint_dlss5_card(panel: &Panel, out_w: u32, out_h: u32) -> Option<Prepared> {
    use canvas::{Canvas, FontStyle, Rect, TextAlign};
    if out_w < 640 || out_h < 360 {
        return None;
    }
    let s = (out_h as f32 / 1440.0).clamp(0.60, 1.40);
    let w = (364.0 * s).round() as u32;
    let row_h = 24.0 * s;
    let header_h = 39.0 * s;
    let has_tabs = panel.tabs.len() == 2;
    let tab_bar_h = if has_tabs { 34.0 * s } else { 0.0 };
    let footer_h = 25.0 * s;
    let pad_x = 15.0 * s;
    let pad_top = 7.0 * s;
    let n_rows = panel.rows.len().max(1);
    let has_split = n_rows >= 18;
    let split_gap = if has_split { 9.0 * s } else { 0.0 };
    let splits = if has_split { 2.0 } else { 0.0 };
    let h = (header_h + tab_bar_h + pad_top + n_rows as f32 * row_h + splits * split_gap + 7.0 * s + footer_h).round() as u32;
    let mut c = Canvas::new(w, h);
    let card = Rect::new(0.0, 0.0, w as f32, h as f32);
    let rad = 14.0 * s;

    // Translucent dark Sunset plum glass card + subtle accent border
    c.fill_rounded_rect_grad_v(card, rad, [28, 19, 46, 232], [15, 12, 26, 238]);
    c.stroke_rounded_rect(
        Rect::new(0.5, 0.5, w as f32 - 1.0, h as f32 - 1.0),
        rad,
        1.2 * s.max(0.8),
        [255, 108, 172, 95],
    );

    // Top Sunset gradient bar (pink -> violet -> amber)
    let bar = Rect::new(pad_x, 0.0, w as f32 - 2.0 * pad_x, 3.0 * s);
    c.fill_rounded_rect_stops_h(
        bar,
        1.5 * s,
        &[
            (0.0, [255, 92, 168, 255]),
            (0.55, [168, 106, 255, 255]),
            (1.0, [255, 186, 107, 255]),
        ],
    );

    // Header: DLSS 5 + live status pill
    let nr_row = panel
        .rows
        .iter()
        .find(|r| r.spans.first().is_some_and(|sp| sp.text == "Neural Rendering"))
        .or_else(|| panel.rows.first());
    let nr_on = nr_row
        .and_then(|r| r.spans.get(1))
        .is_some_and(|sp| sp.text != "off");
    let title = if panel.active_tab == 1 { "PRO / RT" } else { "DLSS 5 PRO" };
    c.draw_text(
        pad_x,
        11.5 * s,
        FontStyle::Display,
        16.0 * s,
        [248, 244, 255, 255],
        TextAlign::Left,
        title,
    );
    let pill_w = 52.0 * s;
    let pill_h = 19.0 * s;
    let pill = Rect::new(w as f32 - pad_x - pill_w, 12.0 * s, pill_w, pill_h);
    let (pill_bg, pill_fg, pill_txt) = if nr_on {
        ([255, 92, 168, 220], [255, 255, 255, 255], "ON")
    } else {
        ([58, 48, 78, 220], [186, 176, 206, 255], "OFF")
    };
    c.fill_rounded_rect(pill, pill_h * 0.5, pill_bg);
    c.draw_text(
        pill.x + pill.w * 0.5,
        pill.y + 3.0 * s,
        FontStyle::UiBold,
        10.5 * s,
        pill_fg,
        TextAlign::Center,
        pill_txt,
    );

    // Dedicated pill tab bar right below header
    if has_tabs {
        let gap = 8.0 * s;
        let tab_w = (w as f32 - 2.0 * pad_x - gap) * 0.5;
        let tab_h = 24.0 * s;
        let ty = header_h + 2.0 * s;
        let labels = ["DLSS 5", "PRO / RT"];
        for (i, label) in labels.iter().enumerate() {
            let active = panel.active_tab == i;
            let tr = Rect::new(pad_x + i as f32 * (tab_w + gap), ty, tab_w, tab_h);
            if active {
                c.fill_rounded_rect_stops_h(
                    tr,
                    7.5 * s,
                    &[
                        (0.0, [255, 92, 168, 195]),
                        (1.0, [142, 96, 245, 195]),
                    ],
                );
                c.stroke_rounded_rect(tr, 7.5 * s, 1.0, [255, 164, 210, 170]);
            } else {
                c.fill_rounded_rect(tr, 7.5 * s, [44, 34, 64, 175]);
                c.stroke_rounded_rect(tr, 7.5 * s, 0.8, [255, 255, 255, 26]);
            }
            c.draw_text(
                tr.x + tr.w * 0.5,
                tr.y + 5.0 * s,
                if active { FontStyle::UiBold } else { FontStyle::UiSemi },
                11.0 * s,
                if active { [255, 255, 255, 255] } else { [184, 174, 208, 225] },
                TextAlign::Center,
                label,
            );
        }
    }

    // Thin divider below header / tab bar
    let div_y = header_h + tab_bar_h - 1.0;
    c.fill_rounded_rect(
        Rect::new(pad_x, div_y, w as f32 - 2.0 * pad_x, 1.0),
        0.5,
        [255, 255, 255, 28],
    );

    // Setting rows with subtle dividers between Automation / DLSS 5 / Color & Optics
    let mut y = header_h + tab_bar_h + pad_top;
    for (idx, row) in panel.rows.iter().enumerate() {
        if has_split && (idx == 6 || idx == 16) {
            c.fill_rounded_rect(
                Rect::new(pad_x, y + 3.0 * s, w as f32 - 2.0 * pad_x, 1.0),
                0.5,
                [255, 255, 255, 26],
            );
            y += split_gap;
        }
        let selected = row.band == Band::Selected;
        let label = row.spans.first().map_or("", |sp| sp.text.as_str());
        let val = row.spans.get(1).map_or("", |sp| sp.text.as_str());
        let row_rect = Rect::new(pad_x - 6.0 * s, y, w as f32 - 2.0 * (pad_x - 6.0 * s), row_h - 2.5 * s);
        if selected {
            c.fill_rounded_rect_stops_h(
                row_rect,
                6.5 * s,
                &[
                    (0.0, [255, 92, 168, 56]),
                    (1.0, [142, 96, 245, 40]),
                ],
            );
            c.stroke_rounded_rect(row_rect, 6.5 * s, 1.0, [255, 112, 178, 125]);
        }
        let text_y = y + 4.5 * s;
        c.draw_text(
            pad_x + 2.0 * s,
            text_y,
            if selected { FontStyle::UiSemi } else { FontStyle::Ui },
            12.2 * s,
            if selected { [255, 246, 252, 255] } else { [202, 196, 222, 240] },
            TextAlign::Left,
            label,
        );
        let val_text = if selected { format!("<  {val}  >") } else { val.to_owned() };
        c.draw_text(
            w as f32 - pad_x - 2.0 * s,
            text_y,
            if selected { FontStyle::UiBold } else { FontStyle::NumericBody },
            12.2 * s,
            if selected { [255, 194, 122, 255] } else { [170, 226, 220, 245] },
            TextAlign::Right,
            &val_text,
        );
        y += row_h;
    }

    // Footer hint
    let fy = h as f32 - footer_h + 2.0 * s;
    c.fill_rounded_rect(
        Rect::new(pad_x, fy - 4.0 * s, w as f32 - 2.0 * pad_x, 1.0),
        0.5,
        [255, 255, 255, 22],
    );
    c.draw_text(
        w as f32 * 0.5,
        fy + 3.0 * s,
        FontStyle::Mono,
        10.0 * s,
        [168, 160, 192, 210],
        TextAlign::Center,
        "PgUp/PgDn Tab  •  Arrows  •  Home A/B  •  End Save",
    );

    Some(Image::of(c.width, c.height, &c.pixels, 0))
}

/// Something of [`PAINTED`] may be there.
static KEEPS: AtomicBool = AtomicBool::new(false);

/// `LARP_OVERLAY_HIDDEN_SKIP=0`: every place is looked at although no panel shows.
fn hidden_skip() -> bool {
    static SKIP: OnceLock<bool> = OnceLock::new();
    *SKIP.get_or_init(|| crate::optimization("LARP_OVERLAY_HIDDEN_SKIP"))
}

/// The panels that show now, painted for a picture of this size. What has not changed is not painted again. (Not for the thread that shows pictures:
/// the menu takes tens of milliseconds at 3840x2160.)
pub fn lay(size: [u32; 2]) -> Vec<Laid> {
    if hidden_skip() && !shown() {
        // (What was painted last goes, once.)
        if KEEPS.swap(false, Ordering::AcqRel) {
            PAINTED.iter().for_each(|painted| *painted.lock().unwrap_or_else(|e| e.into_inner()) = None);
        }
        return Vec::new();
    }
    KEEPS.store(true, Ordering::Release);
    let [width, height] = size;
    let shown = |place: Place| SLOTS[place as usize].shown.load(Ordering::Acquire);
    // (The menu says what limits the frames itself: no alert over the game while it is open.)
    let menu = shown(Place::Middle);
    let mut room = Room { reserve_alert: !menu && shown(Place::Alert), ..Room::default() };
    let mut all = Vec::new();
    for place in PLACES {
        let visible = match place {
            Place::Alert => room.reserve_alert,
            _ => shown(place),
        };
        if !visible || width == 0 || height == 0 {
            *PAINTED[place as usize].lock().unwrap_or_else(|e| e.into_inner()) = None;
            continue;
        }
        let image = if place == Place::Corner && perf::off_present() {
            perf::drawn(CornerOutput { width, height, panel_percent: Some(panel_scale()) })
        } else {
            let mut kept = PAINTED[place as usize].lock().unwrap_or_else(|e| e.into_inner());
            // (The menu's figures once a second, as in the other way.)
            let tick = if place == Place::Middle { advisor::telemetry_epoch() / 2 } else { 0 };
            let around = if place == Place::Alert { room } else { Room::default() };
            let stands = kept.as_ref().filter(|p| p.size == size && p.tick == tick && p.room == around).map_or(0, |p| p.number);
            if let Some((number, panel)) = changed_panel(place, stands) {
                *kept = Some(Painted { number, size, tick, room: around, image: paint(place, &panel, size, around) });
            }
            kept.as_ref().and_then(|p| p.image.clone())
        };
        let Some(image) = image else { continue };
        let ([w, h], inset) = (image.size, image.inset);
        if w + inset > width || h + inset > height {
            continue;
        }
        let at = match place {
            Place::Middle => Some(((width - w) / 2, (height - h) / 2)),
            Place::Corner => {
                let top = corner_y(width, height, w, h, inset, room.reserve_alert);
                Some(minibar::place(minibar::corner(), size, [w, h], inset, top))
            }
            Place::Top => Some(((width - w) / 2, inset)),
            Place::Alert => alert_at(width, height, room, w, h, inset).map(|(_, x, y)| (x, y)),
            Place::Bottom => Some((width.saturating_sub(w + 22), height.saturating_sub(h + 48))),
        };
        let Some((x, y)) = at else { continue };
        match place {
            // (In another corner it is in no alert's way.)
            Place::Corner if minibar::corner() != [false; 2] => {}
            Place::Corner => (room.corner_right, room.corner_bottom) = (x + w, y + h),
            Place::Top => room.top_bottom = y + h,
            Place::Middle | Place::Alert | Place::Bottom => {}
        }
        all.push(Laid { at: [x, y], image });
    }
    all
}
