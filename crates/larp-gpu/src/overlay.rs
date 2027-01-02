//! Panels of text the layer draws over the frame it presents: the settings
//! menu (`larp_hle::settings`) in the middle, the performance panel
//! ([`perf`]) in the top left corner, the pipelines' progress
//! (`crate::pipeline`) in the middle of the top, and the performance
//! advisor's alert or limiter bar ([`advisor`]) under it, each shown and
//! hidden on its own.
//! Drawn on the host side, at the output size, after the title's frame is
//! copied into the swap chain's buffer.
//!
//! A panel is opaque. It is drawn into pixels on the processor once per
//! change of its content, into an upload buffer of its own, and each
//! present while it shows copies that buffer into the back buffer
//! (`CopyTextureRegion`), on either path a picture reaches the swap chain
//! by (`Host::present`, and frame generation's own presents). With none
//! shown, the present reads one flag and nothing else is done; nothing runs
//! on the recording threads. The performance panel is rasterized and
//! uploaded by its own worker, so a present only records the copy. So is
//! the settings menu ([`menu_paint_off_present`]).

pub mod advisor;
mod canvas;
mod font;
mod minibar;
mod pagefile;
pub mod perf;
mod tequila_perf;
mod tequila_ui;
mod theme;
pub mod trophy;

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use theme::palette;
#[cfg(test)]
use theme::OverlayPalette;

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
}

const PLACES: [Place; 4] = [Place::Middle, Place::Corner, Place::Top, Place::Alert];

/// A place's panel: whether it shows, and the panel with its number (one
/// more at each show, over all places).
struct Slot {
    shown: AtomicBool,
    panel: Mutex<Option<(u64, Panel)>>,
}

static TRANSLATOR: OnceLock<fn(&str) -> Option<&'static str>> = OnceLock::new();
static PHOTO_MODE_QUERY: OnceLock<fn() -> bool> = OnceLock::new();

/// Registers an optional runtime localization callback for shared overlay panels.
#[allow(dead_code)]
pub fn set_translator(f: fn(&str) -> Option<&'static str>) {
    let _ = TRANSLATOR.set(f);
}

/// Registers the title's Photo Mode query so passive overlays stay hidden while framing photos.
pub fn set_photo_mode_query(f: fn() -> bool) {
    let _ = PHOTO_MODE_QUERY.set(f);
}

fn hide_overlay_in_photo_mode() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_PHOTO_MODE_HIDE_OVERLAY").is_ok_and(|v| v.trim() == "0"))
}

fn photo_mode_hides_overlay(menu_open: bool, photo_mode: bool, hide_enabled: bool) -> bool {
    hide_enabled && photo_mode && !menu_open
}

/// Looks up a UI translation key, falling back to `fallback` when unset or missing.
#[inline]
pub(crate) fn tr<'a>(key: &str, fallback: &'a str) -> &'a str {
    TRANSLATOR.get().and_then(|f| f(key)).unwrap_or(fallback)
}

/// Drops cached performance HUD and pipeline-progress backdrops (e.g. after a language change).
#[allow(dead_code)]
pub fn clear_perf_caches() {
    tequila_perf::clear_backdrop_cache();
    tequila_perf::clear_pipeline_backdrop_cache();
}

static SLOTS: [Slot; 4] = [const { Slot { shown: AtomicBool::new(false), panel: Mutex::new(None) } }; 4];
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
    any_shown();
}

/// (With [`CHANGING`] held.)
fn any_shown() {
    let any = SLOTS.iter().any(|s| s.shown.load(Ordering::Acquire)) || TROPHY.load(Ordering::Acquire);
    SHOWN.store(any, Ordering::Release);
}

/// Whether a trophy's notice is over the picture ([`show_trophy`]).
static TROPHY: AtomicBool = AtomicBool::new(false);

fn trophy_shown(on: bool) {
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    TROPHY.store(on, Ordering::Release);
    any_shown();
}

/// Plays the notice of an unlocked trophy over the picture, for
/// [`trophy::LASTS`] seconds. It moves, so it is painted again and again, on a
/// thread of its own; a present only draws the last picture of it. `false`:
/// not now, for the settings menu is open.
pub fn show_trophy(notice: trophy::Notice) -> bool {
    static PLAYER: OnceLock<Option<std::sync::mpsc::Sender<trophy::Notice>>> = OnceLock::new();
    if menu_shown() {
        return false;
    }
    let player = PLAYER.get_or_init(|| {
        let (say, heard) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("tequila-trophy".to_owned())
            .spawn(move || heard.into_iter().for_each(|notice| play_trophy(&notice)))
            .map_err(|error| tracing::warn!(%error, "trophy notice: none is shown"))
            .ok()
            .map(|_| say)
    });
    if let Some(player) = player {
        player.send(notice).ok();
    }
    true
}

fn play_trophy(notice: &trophy::Notice) {
    use std::time::{Duration, Instant};
    let height = crate::dlss::output_size()
        .map(|(_, h)| h)
        .or_else(|| crate::host::shown_dpi().map(|(_, h)| h))
        .filter(|h| (360..=16384).contains(h))
        .unwrap_or(1080);
    let show = trophy::Show::new(notice, height);
    let (mut t, mut last, mut stands) = (0.0f32, Instant::now(), false);
    while t < trophy::LASTS {
        let still = trophy::Show::still(t);
        if !(stands && still.is_some()) {
            let ([width, height], pixels) = show.paint(t);
            copy::lay_trophy(width, height, &pixels, still.is_some());
            trophy_shown(true);
            stands = still.is_some();
        }
        let wait = still.map_or(0.008, |until| (until - t).clamp(0.001, 0.05));
        std::thread::sleep(Duration::from_secs_f32(wait));
        let now = Instant::now();
        // (Behind the settings menu nobody sees it: it waits.)
        if !menu_shown() {
            t += (now - last).as_secs_f32();
        }
        last = now;
    }
    trophy_shown(false);
    copy::take_trophy_away();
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

/// Whether the settings menu is painted on a thread of its own, its last
/// picture showing meanwhile (`LARP_MENU_PAINT_OFF_PRESENT`, default on). At
/// 3840x2160 the present painted for about 40 ms at every key press, and for
/// 220 ms as the menu opened.
fn menu_paint_off_present() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::optimization("LARP_MENU_PAINT_OFF_PRESENT"))
}

/// Cached Tequila F10 layout for exact pointer / FOV slider hit-testing.
static LAST_MENU_LAYOUT: Mutex<Option<((u32, u32), MenuStyle, tequila_ui::MenuLayout)>> = Mutex::new(None);

/// Opt-out switch (`LARP_OVERLAY_LEGACY=1`) to fall back to the classic grid F10 menu.
fn legacy_menu_forced() -> bool {
    static LEGACY: OnceLock<bool> = OnceLock::new();
    *LEGACY.get_or_init(|| std::env::var("LARP_OVERLAY_LEGACY").is_ok_and(|v| v.trim() == "1"))
}

/// Shows `panel` in the top left corner from the next present on, in place
/// of the one shown there.
pub(crate) fn show_in_corner(panel: Panel) {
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
pub(crate) fn show_at_top(panel: Panel) {
    put(Place::Top, panel);
}

/// Shows no panel at the top from the next present on.
pub(crate) fn hide_top() {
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

/// Whether the settings menu shows (its panel in the middle).
pub(crate) fn menu_shown() -> bool {
    SLOTS[Place::Middle as usize].shown.load(Ordering::Acquire)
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

pub(crate) fn accent_rgb() -> [u8; 3] {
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
    /// The FOV slider's track or reset button (its own drag code handles it).
    Slider,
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
        tequila_ui::HitTarget::SliderTrack(_) | tequila_ui::HitTarget::SliderReset(_) => MenuHit::Slider,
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

/// How a back buffer's texel is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Texel {
    Rgba8,
    Bgra8,
    Rgb10a2,
    /// Four half floats; the colours are made linear.
    Rgba16f,
}

impl Texel {
    pub(crate) fn bytes(self) -> usize {
        if self == Texel::Rgba16f { 8 } else { 4 }
    }
}

/// An f32 in [0, 1] as an IEEE half (normal values and zero only).
fn half(v: f32) -> u16 {
    if v <= 0.0 {
        return 0;
    }
    let bits = v.to_bits();
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    if exp <= 0 {
        return 0;
    }
    ((exp as u16) << 10) | ((bits >> 13) & 0x3FF) as u16
}

/// Writes `picture` into `to`, rows `pitch` bytes apart, as `texel`s.
/// The colours are display values: stored as they are in the eight- and
/// ten-bit formats (which the title's frame fills with display values),
/// made linear for the float one. HDR10 uploads use the paper white bits
/// captured with the output, including when a worker draws the panel later.
///
/// # Safety
/// `to` must be writable for `pitch * picture.height` bytes, and `pitch`
/// at least `picture.width * texel.bytes()`.
pub(crate) unsafe fn encode_with_white(picture: &Picture, texel: Texel, to: *mut u8, pitch: usize, pq_white: Option<u32>) {
    let pq = pq_white.map(f32::from_bits);
    let mut pq_cache: std::collections::HashMap<[u8; 3], u32> = std::collections::HashMap::new();
    let linear = |v: u8| {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    for y in 0..picture.height as usize {
        let row = &picture.pixels[y * picture.width as usize..(y + 1) * picture.width as usize];
        // SAFETY: inside the caller's rows.
        let out = unsafe { to.add(y * pitch) };
        for (x, &[r, g, b]) in row.iter().enumerate() {
            // SAFETY: as above; `x` is below the width.
            unsafe {
                match texel {
                    Texel::Rgba8 => out
                        .add(4 * x)
                        .cast::<[u8; 4]>()
                        .write_unaligned([r, g, b, 255]),
                    Texel::Bgra8 => out
                        .add(4 * x)
                        .cast::<[u8; 4]>()
                        .write_unaligned([b, g, r, 255]),
                    Texel::Rgb10a2 => {
                        let ten = |v: u8| u32::from(v) * 1023 / 255;
                        let v = match pq {
                            Some(white) => *pq_cache
                                .entry([r, g, b])
                                .or_insert_with(|| crate::hdr::pq_word([r, g, b], white)),
                            None => ten(r) | ten(g) << 10 | ten(b) << 20 | 3 << 30,
                        };
                        out.add(4 * x).cast::<u32>().write_unaligned(v);
                    }
                    Texel::Rgba16f => {
                        let v = [half(linear(r)), half(linear(g)), half(linear(b)), half(1.0)];
                        out.add(8 * x).cast::<[u16; 4]>().write_unaligned(v);
                    }
                }
            }
        }
    }
}

/// Snapshot the new panel under the same lock as its generation. Fitting,
/// rasterizing and uploading all happen after releasing the lock.
fn changed_panel(place: Place, drawn: u64) -> Option<(u64, Panel)> {
    let panel = SLOTS[place as usize].panel.lock().unwrap_or_else(|e| e.into_inner());
    let (number, panel) = panel.as_ref()?;
    (*number != drawn).then(|| (*number, panel.clone()))
}

pub(crate) use copy::{record, record_cover, unsubmitted};
use copy::{Output as CornerOutput, Prepared, prepare_corner, prepare_corner_tequila};

/// Hardware alpha-blending pass for translucent Tequila glassmorphism panels:
/// draws a single scissor-clipped fullscreen triangle reading tightly-packed
/// straight-alpha RGBA pixels from an upload buffer, supporting SDR UNORM,
/// linear/scRGB RGBA16F, and HDR10 BT.2020 PQ R10G10B10A2 back buffers.
mod blend {
    use std::sync::{Mutex, OnceLock};

    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::core::s;

    use crate::host::{Host, transition};

    const SOURCE: &str = r#"
#define RS "RootConstants(num32BitConstants=8, b0), SRV(t0)"
cbuffer Set : register(b0) {
    uint left;
    uint top;
    uint pitch;
    uint linear_light;
    uint wide;
    uint high;
    uint pq;
    float paper_white;
};
ByteAddressBuffer picture : register(t0);
static const float PQ_M1 = 0.1593017578125;
static const float PQ_M2 = 78.84375;
static const float PQ_C1 = 0.8359375;
static const float PQ_C2 = 18.8515625;
static const float PQ_C3 = 18.6875;
static const float3x3 BT709_TO_BT2020 = {
    0.6274039, 0.3292830, 0.0433131,
    0.0690973, 0.9195404, 0.0113623,
    0.0163914, 0.0880133, 0.8955953,
};
[RootSignature(RS)]
float4 corner(uint i : SV_VertexID) : SV_Position {
    return float4(float(i & 1) * 4.0 - 1.0, float(i >> 1) * 4.0 - 1.0, 0.0, 1.0);
}
[RootSignature(RS)]
float4 shade(float4 at : SV_Position) : SV_Target {
    uint2 p = uint2(clamp(int2(at.xy) - int2(left, top), int2(0, 0), int2(wide, high) - 1));
    uint word = picture.Load(p.y * pitch + p.x * 4);
    float4 c = float4(word & 255, (word >> 8) & 255, (word >> 16) & 255, word >> 24) / 255.0;
    if (pq == 2) {
        return float4(1.0, 1.0, 1.0, c.a);
    }
    if (c.a > 0.0) {
        c.rgb = saturate(c.rgb / c.a);
    }
    if (linear_light != 0) {
        float3 lo = c.rgb / 12.92;
        float3 hi = pow((c.rgb + 0.055) / 1.055, 2.4);
        c.rgb = lerp(hi, lo, step(c.rgb, 0.04045));
        if (linear_light == 2) {
            c.rgb *= paper_white / 80.0;
        }
    }
    if (pq != 0) {
        c.rgb = mul(BT709_TO_BT2020, pow(c.rgb, 2.2)) * (paper_white / 10000.0);
        float3 q = pow(saturate(c.rgb), PQ_M1);
        c.rgb = pow((PQ_C1 + PQ_C2 * q) / (1.0 + PQ_C3 * q), PQ_M2);
    }
    return c;
}
"#;

    struct Pass {
        root: ID3D12RootSignature,
        vs: Vec<u8>,
        ps: Vec<u8>,
        made: Mutex<Vec<(i32, Option<ID3D12PipelineState>)>>,
    }
    unsafe impl Send for Pass {}
    unsafe impl Sync for Pass {}

    fn pass(host: &Host) -> Option<&'static Pass> {
        static PASS: OnceLock<Option<Pass>> = OnceLock::new();
        PASS.get_or_init(|| {
            let made = || -> windows::core::Result<Pass> {
                let vs = crate::host::compile(SOURCE, s!("corner"), s!("vs_5_1"))?;
                let ps = crate::host::compile(SOURCE, s!("shade"), s!("ps_5_1"))?;
                let root: ID3D12RootSignature = unsafe { host.device.CreateRootSignature(0, &ps[..])? };
                Ok(Pass {
                    root,
                    vs,
                    ps,
                    made: Mutex::default(),
                })
            };
            made()
                .inspect_err(|e| tracing::warn!(error = %e, "overlay: no blend pass, drawing Tequila menu solid"))
                .ok()
        })
        .as_ref()
    }

    fn pipeline(host: &Host, pass: &Pass, format: DXGI_FORMAT) -> Option<ID3D12PipelineState> {
        let mut made = pass.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, p)) = made.iter().find(|m| m.0 == format.0) {
            return p.clone();
        }
        let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE {
            pShaderBytecode: bytes.as_ptr().cast(),
            BytecodeLength: bytes.len(),
        };
        let mut blend = D3D12_BLEND_DESC::default();
        blend.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D12_BLEND_SRC_ALPHA,
            DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D12_BLEND_OP_ADD,
            SrcBlendAlpha: D3D12_BLEND_ZERO,
            DestBlendAlpha: D3D12_BLEND_ONE,
            BlendOpAlpha: D3D12_BLEND_OP_ADD,
            RenderTargetWriteMask: 0x7,
            ..Default::default()
        };
        let mut formats = [DXGI_FORMAT(0); 8];
        formats[0] = format;
        let p = unsafe {
            let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&pass.root),
                VS: code(&pass.vs[..]),
                PS: code(&pass.ps[..]),
                BlendState: blend,
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: D3D12_CULL_MODE_NONE,
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                RTVFormats: formats,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            host.device.CreateGraphicsPipelineState::<ID3D12PipelineState>(&desc)
        }
        .inspect_err(|e| tracing::warn!(error = %e, format = format.0, "overlay: no blend pipeline for format"))
        .ok();
        made.push((format.0, p.clone()));
        p
    }

    /// `linear_light` and `pq` of the shader. Into a target of one channel
    /// (pq 2) goes how much the panel hides of what is under it, no colour.
    pub(super) fn hdr_blend_modes(format: DXGI_FORMAT, hdr_active: bool) -> (u32, u32) {
        if format == DXGI_FORMAT_R8_UNORM {
            return (0, 2);
        }
        let linear = if format == DXGI_FORMAT_R16G16B16A16_FLOAT {
            if hdr_active { 2 } else { 1 }
        } else {
            0
        };
        let pq = u32::from(format == DXGI_FORMAT_R10G10B10A2_UNORM && hdr_active);
        (linear, pq)
    }

    fn takes(format: DXGI_FORMAT) -> bool {
        [
            DXGI_FORMAT_R8G8B8A8_UNORM,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            DXGI_FORMAT_R10G10B10A2_UNORM,
            DXGI_FORMAT_R16G16B16A16_FLOAT,
            DXGI_FORMAT_R8_UNORM,
        ]
        .contains(&format)
    }

    pub(super) fn ready(host: &Host, format: DXGI_FORMAT) -> bool {
        takes(format) && pass(host).is_some_and(|p| pipeline(host, p, format).is_some())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        host: &Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        (width, height): (u32, u32),
        picture: &ID3D12Resource,
        pitch: u32,
        at: (u32, u32),
        size: (u32, u32),
    ) -> bool {
        if !takes(format) || at.0 >= width || at.1 >= height {
            return false;
        }
        let Some(pass) = pass(host) else { return false };
        let Some(pipeline) = pipeline(host, pass, format) else { return false };
        let rtv = host.rtv(0, Some(back), None);
        let (linear, pq) = hdr_blend_modes(format, crate::hdr::hdr_active());
        let words = [
            at.0,
            at.1,
            pitch,
            linear,
            size.0.max(1),
            size.1.max(1),
            pq,
            crate::hdr::paper_white().to_bits(),
        ];
        let rect = RECT {
            left: at.0 as i32,
            top: at.1 as i32,
            right: (at.0 + size.0).min(width) as i32,
            bottom: (at.1 + size.1).min(height) as i32,
        };
        unsafe {
            list.ResourceBarrier(&[transition(
                back,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
            )]);
            list.SetGraphicsRootSignature(&pass.root);
            list.SetPipelineState(&pipeline);
            list.SetGraphicsRoot32BitConstants(0, words.len() as u32, words.as_ptr().cast(), 0);
            list.SetGraphicsRootShaderResourceView(1, picture.GetGPUVirtualAddress());
            list.OMSetRenderTargets(1, Some(&rtv), false, None);
            list.RSSetViewports(&[D3D12_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: width as f32,
                Height: height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }]);
            list.RSSetScissorRects(&[rect]);
            list.IASetPrimitiveTopology(
                windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY(4),
            );
            list.DrawInstanced(3, 1, 0, 0);
            list.ResourceBarrier(&[transition(
                back,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                D3D12_RESOURCE_STATE_COPY_DEST,
            )]);
        }
        true
    }
}

/// The copy of the drawn panel into the back buffer (D3D12).
mod copy {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Arc, Mutex, OnceLock};

    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    use super::{
        LAST_MENU_LAYOUT, Look, PLACES, Panel, Picture, Place, SLOTS, Texel, advisor, blend,
        changed_panel, encode_with_white, legacy_menu_forced, perf, raster, scale, size,
        tequila_perf, tequila_ui,
    };
    use crate::host::transition;

    /// A place's drawn panel: an upload buffer laid out as a texture of the
    /// back buffer's format, for one output, and the number of the panel in
    /// it. A changed panel is drawn into a new buffer; the one before lives
    /// on with the lists that copy from it.
    struct Drawn<P = Prepared> {
        output: Output,
        panel: Option<P>,
        number: u64,
        /// The settings menu painted off the present
        /// ([`super::menu_paint_off_present`]): [`super::HIDES`] as it
        /// opened. `None` for every other panel.
        menu: Option<u64>,
        /// The number `menu` opened with.
        since: u64,
        /// The number of the panel last painted for `menu` (0: none yet):
        /// behind `number` while the changed one is painted.
        painted: u64,
        /// The panel of `number`, kept to fit it again when the room
        /// around it changes (the advisor's, [`Place::Alert`]).
        source: Panel,
        /// The room `look` was fitted to; [`Room::default`] but for the
        /// advisor's.
        room: Room,
        /// The look `panel` is drawn at; `None` when `source` fits nowhere.
        /// Kept, so a panel that fits nowhere costs nothing at each present
        /// until it, the output or its room changes.
        look: Option<Look>,
        /// Last telemetry epoch painted onto the Tequila F10 menu header.
        telemetry_epoch: u64,
    }

    /// What the advisor's panel keeps clear of, in the output's pixels,
    /// from the panels recorded before it in the same present: the F9
    /// panel's right and bottom edges, and the bottom of the top's panel
    /// (0 for a panel not drawn).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct Room {
        reserve_alert: bool,
        corner_right: u32,
        corner_bottom: u32,
        top_bottom: u32,
    }

    /// Both drawing paths key their uploads by the same snapshot. A size or
    /// HDR paper white change also prevents publishing a stale F9 upload.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) struct Output {
        width: u32,
        height: u32,
        format: DXGI_FORMAT,
        panel_percent: Option<u32>,
        pq_white: Option<u32>,
    }

    impl Output {
        /// An existing HDR upload can stay visible while F9 redraws at a new
        /// brightness. A resize, scale change or SDR transition must discard it.
        pub(super) fn only_white_changed(self, next: Self) -> bool {
            self.pq_white.is_some() && next.pq_white.is_some()
                && self != next && Self { pq_white: next.pq_white, ..self } == next
        }

        fn new(place: Place, width: u32, height: u32, format: DXGI_FORMAT, hdr_white: Option<f32>) -> Self {
            let panel_percent = (place == Place::Corner).then(super::panel_scale);
            let pq_white = if format == DXGI_FORMAT_R10G10B10A2_UNORM { hdr_white.map(f32::to_bits) } else { None };
            Self { width, height, format, panel_percent, pq_white }
        }
    }

    impl<P> Drawn<P> {
        /// Whether a picture is to be painted off the present now: the live
        /// figures in the one shown are old, or `menu` has changed.
        fn due(&self, tick: u64) -> bool {
            if self.menu.is_some() {
                self.look.is_some() && (self.painted != self.number || self.telemetry_epoch != tick)
            } else {
                self.panel.is_some() && self.telemetry_epoch != tick
            }
        }

        /// Takes a picture painted off the present if it is of what shows
        /// now, and returns its layout. For `menu` one of an earlier panel
        /// since it opened does too, so that it keeps up while changes come
        /// faster than they are painted. A paint that failed is tried again
        /// at the next refresh.
        fn take(&mut self, ready: PendingTequila<P>, output: Output) -> Option<tequila_ui::MenuLayout> {
            let oldest = if self.menu.is_some() { self.since } else { self.number };
            // (The blend pass applies the paper white as it draws.)
            let fits = ready.output == output || ready.output.only_white_changed(output);
            if !fits || ready.number < oldest {
                return None;
            }
            self.painted = ready.number;
            self.telemetry_epoch = ready.telemetry_tick;
            let (panel, layout) = ready.picture?;
            self.panel = Some(panel);
            Some(layout)
        }
    }

    /// A picture of the Tequila F10 menu painted off the present: neither its
    /// periodic FPS/VRAM refreshes nor its changes block the present thread.
    struct PendingTequila<P = Prepared> {
        number: u64,
        output: Output,
        telemetry_tick: u64,
        /// `None` if it could not be painted or uploaded.
        picture: Option<(P, tequila_ui::MenuLayout)>,
    }

    /// The one paint under way: [`TEQUILA_PAINTING`] is let go of however it
    /// ends.
    struct Painting;

    impl Drop for Painting {
        fn drop(&mut self) {
            TEQUILA_PAINTING.store(false, Ordering::Release);
        }
    }

    static PENDING_TEQUILA: Mutex<Option<PendingTequila>> = Mutex::new(None);
    static TEQUILA_PAINTING: AtomicBool = AtomicBool::new(false);

    /// What the settings menu's painter is asked for.
    struct Asked {
        source: Panel,
        number: u64,
        output: Output,
        telemetry_tick: u64,
        painting: Painting,
    }

    /// The settings menu's painter, started when first asked for; `None`
    /// without a thread. The same one for every picture: fonts and drawn
    /// texts are kept per thread, and a new thread would draw them all again
    /// at each key press.
    fn painter() -> Option<&'static Sender<Asked>> {
        static PAINTER: OnceLock<Option<Sender<Asked>>> = OnceLock::new();
        PAINTER
            .get_or_init(|| {
                let (painter, asked) = channel();
                match std::thread::Builder::new()
                    .name("tequila-menu-paint".to_owned())
                    .spawn(move || asked.into_iter().for_each(paint_menu))
                {
                    Ok(_) => Some(painter),
                    Err(error) => {
                        tracing::warn!(%error, "settings menu: falling back to drawing on present");
                        None
                    }
                }
            })
            .as_ref()
    }

    fn paint_menu(asked: Asked) {
        let Asked { source, number, output, telemetry_tick, painting: _painting } = asked;
        let _zone = larp_tracy::zone!("settings menu: paint");
        let picture = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let (pw, ph, rgba, layout) =
                tequila_ui::paint_settings_panel_premul(&source, output.width, output.height)?;
            Some((prepare_blended_rgba(crate::host::host()?, pw, ph, &rgba, 0)?, layout))
        }))
        .unwrap_or_else(|_| {
            tracing::warn!("settings menu: drawing panicked");
            None
        });
        *PENDING_TEQUILA.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(PendingTequila { number, output, telemetry_tick, picture });
    }

    /// VRAM copies recorded into the last list, undone if the list is never submitted.
    static RECORDED_UPLOADS: Mutex<Vec<Arc<AtomicBool>>> = Mutex::new(Vec::new());

    /// A panel as the last present drew it: the pixels it was blended from
    /// with their row pitch (none: a solid one), and where it went: x, y,
    /// width and height.
    #[derive(Clone)]
    struct Laid {
        pixels: Option<(ID3D12Resource, u32)>,
        at: [u32; 4],
    }

    /// The panels of the last present that drew any.
    static LAID: Mutex<Vec<Laid>> = Mutex::new(Vec::new());

    pub(crate) fn unsubmitted() {
        for flag in RECORDED_UPLOADS.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
            flag.store(false, Ordering::Release);
        }
        // (Their pixels may never have reached the card's memory.)
        LAID.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Records into `list` how much the panels hide of each pixel under
    /// them, over what `cover` holds: a texture of one channel and of the
    /// picture's size, in the copy-destination state. They are taken as the
    /// last present drew them, since frame generation is told of the
    /// interface before this one draws them. Returns the buffers read, which
    /// the caller keeps until the list has run.
    pub(crate) fn record_cover(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        cover: &ID3D12Resource,
        [width, height]: [u32; 2],
    ) -> Vec<ID3D12Resource> {
        let mut read = Vec::new();
        if !super::shown() {
            return read;
        }
        let laid = LAID.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for Laid { pixels, at: [x, y, w, h] } in laid {
            if let Some((pixels, pitch)) = pixels {
                if blend::draw(host, list, cover, DXGI_FORMAT_R8_UNORM, (width, height), &pixels, pitch, (x, y), (w, h)) {
                    read.push(pixels);
                }
            } else if let Some(whole) = rect_within([x, y, w, h], [width, height]) {
                let view = host.rtv(0, Some(cover), None);
                // SAFETY: the caller's open list and texture, and a view of that one.
                unsafe {
                    list.ResourceBarrier(&[transition(
                        cover,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                        D3D12_RESOURCE_STATE_RENDER_TARGET,
                    )]);
                    list.ClearRenderTargetView(view, &[1.0; 4], Some(&[whole]));
                    list.ResourceBarrier(&[transition(
                        cover,
                        D3D12_RESOURCE_STATE_RENDER_TARGET,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                    )]);
                }
            }
        }
        read
    }

    /// The part of a picture of `size` that x, y, width and height lie in.
    fn rect_within([x, y, w, h]: [u32; 4], size: [u32; 2]) -> Option<RECT> {
        let (right, bottom) = (x.saturating_add(w).min(size[0]), y.saturating_add(h).min(size[1]));
        (x < right && y < bottom)
            .then_some(RECT { left: x as i32, top: y as i32, right: right as i32, bottom: bottom as i32 })
    }

    #[derive(Clone)]
    pub(super) struct Prepared {
        buffer: ID3D12Resource,
        /// GPU-local VRAM copy for hardware alpha-blended panels so per-frame
        /// draws read GDDR6X VRAM instead of PCIe system RAM (`UPLOAD` heap).
        vram: Option<(ID3D12Resource, u64, Arc<AtomicBool>)>,
        footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
        inset: u32,
        blend: bool,
    }

    /// Between the corner's panel and the output's edges, before scaling.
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

    static DRAWN: [Mutex<Option<Drawn>>; 4] = [const { Mutex::new(None) }; 4];

    fn texel(format: DXGI_FORMAT) -> Option<Texel> {
        Some(match format {
            DXGI_FORMAT_R8G8B8A8_UNORM => Texel::Rgba8,
            DXGI_FORMAT_B8G8R8A8_UNORM => Texel::Bgra8,
            DXGI_FORMAT_R10G10B10A2_UNORM => Texel::Rgb10a2,
            DXGI_FORMAT_R16G16B16A16_FLOAT => Texel::Rgba16f,
            _ => return None,
        })
    }

    fn corner_look(panel: &Panel, output: Output) -> Option<Look> {
        let (dpi, client_height) = crate::host::shown_dpi().unwrap_or((96, output.height));
        fit_corner(panel, output, dpi, client_height)
    }

    fn fit_corner(panel: &Panel, output: Output, dpi: u32, client_height: u32) -> Option<Look> {
        let Output { width, height, panel_percent, .. } = output;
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
        let alert_w = small.px(2 * small.margin + u32::from(super::advisor::ALERT_COLUMNS) * super::CELL_W);
        if inset + w + alert_w + 2 * pad <= width {
            return inset;
        }
        let alert_h = small.px(2 * small.margin + 3 * small.row);
        inset.min(height.saturating_sub(h + alert_h + pad))
    }

    /// The advisor's look: the top's own size (100% of the desktop's text
    /// scale), else smaller down to the glyph floor, at the first of
    /// [`SPOTS`] it fits at some size. `None` if it fits nowhere.
    fn fit_alert(panel: &Panel, output: Output, room: Room, dpi: u32, client_height: u32) -> Option<Look> {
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

    fn prepare(
        host: &crate::host::Host,
        picture: &Picture,
        output: Output,
        texel: Texel,
        inset: u32,
    ) -> Option<Prepared> {
        let pitch = (u64::from(picture.width) * texel.bytes() as u64)
            .next_multiple_of(u64::from(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT));
        let (buffer, data) = host.upload_buffer(crate::hostmem::Pool::Upload, pitch * u64::from(picture.height))?;
        let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
            Offset: 0,
            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                Format: output.format,
                Width: picture.width,
                Height: picture.height,
                Depth: 1,
                RowPitch: pitch as u32,
            },
        };
        // SAFETY: the new mapped buffer holds pitch bytes for each row.
        unsafe { encode_with_white(picture, texel, data, pitch as usize, output.pq_white) };
        Some(Prepared { buffer, vram: None, footprint, inset, blend: false })
    }

    fn alloc_vram_buffer(device: &ID3D12Device, size: u64) -> Option<ID3D12Resource> {
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Alignment: 0,
            Width: size,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_UNKNOWN,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_NONE,
        };
        let mut res: Option<ID3D12Resource> = None;
        // SAFETY: standard committed DEFAULT-heap buffer in COMMON state.
        unsafe {
            device
                .CreateCommittedResource(
                    &heap,
                    D3D12_HEAP_FLAG_NONE,
                    &desc,
                    D3D12_RESOURCE_STATE_COMMON,
                    None,
                    &mut res,
                )
                .ok()?;
        }
        res.inspect(|buffer| crate::hostmem::committed(crate::hostmem::Pool::Diagnostics, &heap, buffer))
    }

    /// The trophy's notice as it was painted last.
    static TROPHY: Mutex<Option<Prepared>> = Mutex::new(None);

    /// `stays`: for more than a picture or two.
    pub(super) fn lay_trophy(width: u32, height: u32, rgba: &[[u8; 4]], stays: bool) {
        let ready = crate::host::host().and_then(|host| prepare_blended(host, width, height, rgba, 0, stays));
        *TROPHY.lock().unwrap_or_else(|e| e.into_inner()) = ready;
    }

    pub(super) fn take_trophy_away() {
        *TROPHY.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn prepare_blended_rgba(
        host: &crate::host::Host,
        width: u32,
        height: u32,
        rgba: &[[u8; 4]],
        inset: u32,
    ) -> Option<Prepared> {
        prepare_blended(host, width, height, rgba, inset, true)
    }

    /// `stays`: it is read often enough to be worth a copy in the card's memory.
    fn prepare_blended(
        host: &crate::host::Host,
        width: u32,
        height: u32,
        rgba: &[[u8; 4]],
        inset: u32,
        stays: bool,
    ) -> Option<Prepared> {
        let pitch = u64::from(width) * 4;
        let bytes = pitch * u64::from(height);
        let (buffer, data) = host.upload_buffer(crate::hostmem::Pool::Upload, bytes)?;
        // SAFETY: the new mapped buffer holds `rgba.len() * 4` bytes; nothing reads it yet.
        unsafe {
            std::ptr::copy_nonoverlapping(rgba.as_ptr().cast::<u8>(), data, rgba.len() * 4);
        }
        let vram = stays
            .then(|| alloc_vram_buffer(&host.device, bytes))
            .flatten()
            .map(|r| (r, bytes, Arc::new(AtomicBool::new(false))));
        let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
            Offset: 0,
            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                Width: width,
                Height: height,
                Depth: 1,
                RowPitch: pitch as u32,
            },
        };
        Some(Prepared {
            buffer,
            vram,
            footprint,
            inset,
            blend: true,
        })
    }

    pub(super) fn prepare_corner(panel: &Panel, output: Output) -> Option<Prepared> {
        let host = crate::host::host()?;
        let format = output.format;
        let look = corner_look(panel, output)?;
        let picture = raster(panel, look);
        prepare(host, &picture, output, texel(format)?, look.px(CORNER_INSET))
    }

    pub(super) fn prepare_corner_tequila(
        snapshot: &super::tequila_perf::PerfSnapshot,
        output: Output,
    ) -> Option<Prepared> {
        let host = crate::host::host()?;
        let format = output.format;
        let (dpi, client_height) = crate::host::shown_dpi().unwrap_or((96, output.height));
        let percent = output.panel_percent.unwrap_or(100);
        let theme = super::theme::glass_theme();
        let (canvas, inset) = super::tequila_perf::render_perf_hud_for_output(
            snapshot,
            output.width,
            output.height,
            dpi,
            client_height,
            percent,
            theme,
        )?;
        if blend::ready(host, format) {
            prepare_blended_rgba(host, canvas.width, canvas.height, &canvas.pixels, inset)
        } else {
            let picture = Picture {
                width: canvas.width,
                height: canvas.height,
                pixels: canvas.composite_over_rgb(theme.palette.bg),
            };
            prepare(host, &picture, output, texel(format)?, inset)
        }
    }

    /// Records into `list` the copies of the panels shown into `back` (in
    /// the copy-destination state, `width` x `height` of `format`), drawing
    /// a panel first if it changed. Returns the buffers copied from, which
    /// the caller keeps until the list has run; `None` if nothing was
    /// recorded.
    pub(crate) fn record(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        width: u32,
        height: u32,
    ) -> Option<Vec<ID3D12Resource>> {
        let texel = texel(format)?;
        RECORDED_UPLOADS.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let shown = |place: Place| SLOTS[place as usize].shown.load(std::sync::atomic::Ordering::Acquire);
        // The settings menu has the advisor's `Limiter:` row itself: no
        // alert or bar over the game while it shows.
        let menu = shown(Place::Middle);
        let mut room = Room { reserve_alert: !menu && shown(Place::Alert), ..Room::default() };
        let mut buffers = Vec::new();
        LAID.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let in_photo_mode = super::PHOTO_MODE_QUERY.get().is_some_and(|f| f());
        if super::photo_mode_hides_overlay(menu, in_photo_mode, super::hide_overlay_in_photo_mode()) {
            return None;
        }
        // All visible panels share one snapshot, even during a live adjustment.
        let hdr_white = crate::hdr::hdr_active().then(crate::hdr::paper_white);
        // In `PLACES`' order: the advisor's panel after those it avoids.
        for place in PLACES {
            let visible = match place {
                Place::Middle => menu,
                Place::Alert => room.reserve_alert,
                _ => shown(place),
            };
            if !visible {
                continue;
            }
            let output = Output::new(place, width, height, format, hdr_white);
            let Some((kept, [x, y, w, h])) = record_one(host, list, back, output, texel, place, room) else {
                continue;
            };
            match place {
                // (In another corner it is in no alert's way.)
                Place::Corner if super::minibar::corner() != [false; 2] => {}
                Place::Corner => (room.corner_right, room.corner_bottom) = (x + w, y + h),
                Place::Top => room.top_bottom = y + h,
                Place::Alert | Place::Middle => {}
            }
            buffers.extend(kept);
        }
        // The trophy's notice, next to what is at its place already.
        if !menu
            && super::TROPHY.load(Ordering::Acquire)
            && blend::ready(host, format)
            && let Some(notice) = TROPHY.lock().unwrap_or_else(|e| e.into_inner()).clone()
        {
            let f = notice.footprint.Footprint;
            let others: Vec<_> = LAID.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|laid| laid.at).collect();
            if let Some(at) = super::trophy::Look::chosen().at([width, height], [f.Width, f.Height], &others)
                && let Some((kept, _)) = record_blended(host, list, back, format, [width, height], at, &notice)
            {
                buffers.extend(kept);
            }
        }
        (!buffers.is_empty()).then_some(buffers)
    }

    /// [`record`] for the panel at `place`.
    fn record_one(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        output: Output,
        texel: Texel,
        place: Place,
        room: Room,
    ) -> Option<(Vec<ID3D12Resource>, [u32; 4])> {
        let Output { width, height, .. } = output;
        if place == Place::Corner && perf::off_present() {
            let ready = perf::drawn(output)?;
            return record_prepared(host, list, back, output.format, width, height, place, room, &ready);
        }
        let mut drawn = DRAWN[place as usize].lock().unwrap_or_else(|e| e.into_inner());
        let menu = (place == Place::Middle
            && super::menu_paint_off_present()
            && !legacy_menu_forced()
            && blend::ready(host, output.format)
            && painter().is_some())
        .then(|| super::HIDES.load(Ordering::Acquire));
        let d = fit_panel(&mut drawn, place, output, room, menu, |number| changed_panel(place, number))?;
        let use_tequila = place == Place::Middle && !legacy_menu_forced() && tequila_ui::is_settings_menu(&d.source);
        let use_tequila_top =
            place == Place::Top && !legacy_menu_forced() && tequila_perf::is_pipeline_progress_panel(&d.source);
        let use_tequila_alert = place == Place::Alert && !legacy_menu_forced();
        if use_tequila {
            // Apply any finished off-present background repaint without blocking present.
            if let Some(ready) = PENDING_TEQUILA.lock().unwrap_or_else(|e| e.into_inner()).take()
                && blend::ready(host, output.format)
                && let Some(layout) = d.take(ready, output)
            {
                *LAST_MENU_LAYOUT.lock().unwrap_or_else(|e| e.into_inner()) = Some(((width, height), super::menu_style(), layout));
            }
            // Refresh live telemetry pills at 1 Hz, and paint a changed menu,
            // on a background thread so present never stalls.
            let tick = advisor::telemetry_epoch() / 2;
            if d.due(tick)
                && blend::ready(host, output.format)
                && let Some(painter) = painter()
                && TEQUILA_PAINTING
                    .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
                    .is_ok()
            {
                let asked = Asked {
                    source: d.source.clone(),
                    number: d.number,
                    output,
                    telemetry_tick: tick,
                    painting: Painting,
                };
                painter.send(asked).ok();
            }
        }
        if d.panel.is_none() {
            // A panel that fits nowhere returns here until it, the output
            // or its room changes. A failed upload is tried again at the
            // next present.
            let look = d.look?;
            if d.menu.is_some() {
                // The menu's first picture is still being painted.
                return None;
            }
            if use_tequila {
                d.panel = Some(if blend::ready(host, output.format) {
                    let (pw, ph, rgba, layout) = tequila_ui::paint_settings_panel_premul(&d.source, width, height)?;
                    *LAST_MENU_LAYOUT.lock().unwrap_or_else(|e| e.into_inner()) = Some(((width, height), super::menu_style(), layout));
                    prepare_blended_rgba(host, pw, ph, &rgba, 0)?
                } else {
                    let (pw, ph, rgb, layout) = tequila_ui::paint_settings_panel_solid(&d.source, width, height)?;
                    *LAST_MENU_LAYOUT.lock().unwrap_or_else(|e| e.into_inner()) = Some(((width, height), super::menu_style(), layout));
                    let picture = Picture { width: pw, height: ph, pixels: rgb };
                    prepare(host, &picture, output, texel, 0)?
                });
                d.telemetry_epoch = advisor::telemetry_epoch() / 2;
            } else if use_tequila_top {
                let (dpi, client_height) = crate::host::shown_dpi().unwrap_or((96, height));
                let theme = super::theme::glass_theme();
                let (canvas, inset) = tequila_perf::render_pipeline_progress_for_output(
                    &d.source,
                    width,
                    height,
                    dpi,
                    client_height,
                    theme,
                )?;
                d.panel = Some(if blend::ready(host, output.format) {
                    prepare_blended_rgba(host, canvas.width, canvas.height, &canvas.pixels, inset)?
                } else {
                    let picture = Picture {
                        width: canvas.width,
                        height: canvas.height,
                        pixels: canvas.composite_over_rgb(theme.palette.bg),
                    };
                    prepare(host, &picture, output, texel, inset)?
                });
            } else if use_tequila_alert
                && let Some(prep) = {
                    let (dpi, client_height) = crate::host::shown_dpi().unwrap_or((96, height));
                    let theme = super::theme::glass_theme();
                    tequila_perf::render_alert_for_output(&d.source, width, height, dpi, client_height, theme).and_then(
                        |(canvas, inset)| {
                            if blend::ready(host, output.format) {
                                prepare_blended_rgba(host, canvas.width, canvas.height, &canvas.pixels, inset)
                            } else {
                                let picture = Picture {
                                    width: canvas.width,
                                    height: canvas.height,
                                    pixels: canvas.composite_over_rgb(theme.palette.bg),
                                };
                                prepare(host, &picture, output, texel, inset)
                            }
                        },
                    )
                }
            {
                d.panel = Some(prep);
            } else {
                let picture = raster(&d.source, look);
                let inset = if place == Place::Middle { 0 } else { look.px(CORNER_INSET) };
                d.panel = Some(prepare(host, &picture, output, texel, inset)?);
            }
        }
        record_prepared(host, list, back, output.format, width, height, place, room, d.panel.as_ref()?)
    }

    /// Cache the generation even when it cannot fit. Changing output or
    /// available space refits the retained source without cloning it again.
    /// `menu`: [`super::HIDES`], where a settings menu is painted off the
    /// present. An open one shows its last picture until the next is ready.
    fn fit_panel<P>(
        drawn: &mut Option<Drawn<P>>,
        place: Place,
        output: Output,
        room: Room,
        menu: Option<u64>,
        changed: impl FnOnce(u64) -> Option<(u64, Panel)>,
    ) -> Option<&mut Drawn<P>> {
        let room = if place == Place::Alert { room } else { Room::default() };
        let number = drawn.as_ref().map_or(0, |d| d.number);
        if let Some((number, source)) = changed(number) {
            let menu = menu.filter(|_| tequila_ui::is_f10(&source));
            *drawn = Some(match drawn.take() {
                Some(open) if menu.is_some() && open.menu == menu => Drawn { number, source, ..open },
                // Even an unrenderable replacement invalidates the old upload.
                _ => Drawn {
                    output,
                    panel: None,
                    number,
                    menu,
                    since: number,
                    painted: 0,
                    source,
                    room,
                    look: None,
                    telemetry_epoch: advisor::telemetry_epoch() / 2,
                },
            });
        } else if drawn.as_ref().is_some_and(|d| d.output == output && d.room == room) {
            return drawn.as_mut();
        }
        let d = drawn.as_mut()?;
        let look = match place {
            Place::Middle => {
                if !legacy_menu_forced() && tequila_ui::is_settings_menu(&d.source) {
                    (output.width >= 640 && output.height >= 360).then(|| Look::menu(1))
                } else {
                    let s = scale(&d.source, output.width, output.height);
                    (s > 0).then(|| Look::menu(s))
                }
            }
            Place::Corner => corner_look(&d.source, output),
            Place::Top => {
                if !legacy_menu_forced() && tequila_perf::is_pipeline_progress_panel(&d.source) {
                    (output.width >= 480 && output.height >= 240).then(|| Look::menu(1))
                } else {
                    corner_look(&d.source, output)
                }
            }
            Place::Alert => {
                let (dpi, client_height) = crate::host::shown_dpi().unwrap_or((96, output.height));
                fit_alert(&d.source, output, room, dpi, client_height)
            }
        };
        if menu.is_none() {
            d.menu = None;
        }
        // Moving an unchanged picture does not require another upload, nor
        // does another paper white for the menu's: the blend pass applies it.
        let same = d.output == output || d.menu.is_some() && d.output.only_white_changed(output);
        if !same || d.look != look {
            d.panel = None;
            d.painted = 0;
        }
        d.output = output;
        d.room = room;
        d.look = look;
        Some(d)
    }

    /// Records the copy (or alpha-blend) of `panel` at `place`; the buffer
    /// read from, and where it went: x, y, width and height.
    #[allow(clippy::too_many_arguments)]
    fn record_prepared(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        width: u32,
        height: u32,
        place: Place,
        room: Room,
        panel: &Prepared,
    ) -> Option<(Vec<ID3D12Resource>, [u32; 4])> {
        let Prepared { buffer, footprint, inset, blend: is_blend, .. } = panel;
        let inset = *inset;
        let f = footprint.Footprint;
        if f.Width + inset > width || f.Height + inset > height {
            return None;
        }
        let (x, y) = match place {
            Place::Middle => ((width - f.Width) / 2, (height - f.Height) / 2),
            Place::Corner => {
                let top = corner_y(width, height, f.Width, f.Height, inset, room.reserve_alert);
                super::minibar::place(super::minibar::corner(), [width, height], [f.Width, f.Height], inset, top)
            }
            Place::Top => ((width - f.Width) / 2, inset),
            Place::Alert => alert_at(width, height, room, f.Width, f.Height, inset).map(|(_, x, y)| (x, y))?,
        };
        if *is_blend {
            return record_blended(host, list, back, format, [width, height], [x, y], panel);
        }
        let from = D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: a borrowed pointer the location never releases.
            pResource: unsafe { std::mem::transmute_copy(buffer) },
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: *footprint },
        };
        let to = D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: as above.
            pResource: unsafe { std::mem::transmute_copy(back) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        // SAFETY: an open list; the back buffer is a copy destination and
        // holds the footprint at (x, y); the caller keeps the buffer until
        // the list has run.
        unsafe { list.CopyTextureRegion(&to, x, y, 0, &from, None) };
        let at = [x, y, f.Width, f.Height];
        LAID.lock().unwrap_or_else(|e| e.into_inner()).push(Laid { pixels: None, at });
        Some((vec![buffer.clone()], at))
    }

    /// [`record_prepared`] for a panel the picture shows through, at `x`, `y`.
    fn record_blended(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        [width, height]: [u32; 2],
        [x, y]: [u32; 2],
        panel: &Prepared,
    ) -> Option<(Vec<ID3D12Resource>, [u32; 4])> {
        let Prepared { buffer, vram, footprint, .. } = panel;
        let f = footprint.Footprint;
        let mut kept = Vec::with_capacity(2);
        let src = if let Some((vram_res, bytes, uploaded)) = vram {
            if !uploaded.swap(true, Ordering::AcqRel) {
                RECORDED_UPLOADS.lock().unwrap_or_else(|e| e.into_inner()).push(uploaded.clone());
                // One-time GPU DMA copy from staging upload buffer into fast GDDR6X VRAM.
                // COMMON auto-promotes to COPY_DEST on first copy; transition to PSR afterward.
                unsafe {
                    list.CopyBufferRegion(vram_res, 0, buffer, 0, *bytes);
                    list.ResourceBarrier(&[transition(
                        vram_res,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                        D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                    )]);
                }
                kept.push(buffer.clone());
            }
            kept.push(vram_res.clone());
            vram_res
        } else {
            kept.push(buffer.clone());
            buffer
        };
        let at = [x, y, f.Width, f.Height];
        let drawn = blend::draw(host, list, back, format, (width, height), src, f.RowPitch, (x, y), (f.Width, f.Height));
        if drawn {
            let pixels = Some((src.clone(), f.RowPitch));
            LAID.lock().unwrap_or_else(|e| e.into_inner()).push(Laid { pixels, at });
        }
        drawn.then_some((kept, at))
    }

    #[test]
    fn overlay_buffers_and_visible_heaps_use_distinct_memory_accounts() {
        use crate::hostmem::{accounting_tags, descriptor_heap, query_heap};
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter, IDXGIFactory4};

        // SAFETY: standalone software device, no game or physical adapter.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
            let Ok(adapter) = factory.EnumWarpAdapter::<IDXGIAdapter>() else { return };
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_11_0, &mut device).unwrap();
            let device = device.unwrap();
            let buffer = alloc_vram_buffer(&device, 65537).unwrap();
            assert_eq!(accounting_tags(&buffer), [true, false]);
            for visible in [false, true] {
                let heap: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 16,
                    Flags: if visible { D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE } else { D3D12_DESCRIPTOR_HEAP_FLAG_NONE },
                    NodeMask: 0,
                }).unwrap();
                descriptor_heap(&device, &heap);
                assert_eq!(accounting_tags(&heap), [false, visible]);
            }
            let mut query = None;
            device.CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 },
                &mut query,
            ).unwrap();
            let query = query.unwrap();
            query_heap(&query, 2);
            assert_eq!(accounting_tags(&query), [false, true]);
        }
    }

    #[test]
    fn a_solid_panel_covers_no_more_than_the_picture() {
        let rect = |at, size| rect_within(at, size).map(|r| [r.left, r.top, r.right, r.bottom]);
        assert_eq!(rect([20, 20, 300, 200], [1920, 1080]), Some([20, 20, 320, 220]));
        assert_eq!(rect([1800, 1000, 300, 200], [1920, 1080]), Some([1800, 1000, 1920, 1080]), "made smaller since");
        assert_eq!(rect([1920, 0, 10, 10], [1920, 1080]), None, "outside");
        assert_eq!(rect([5, 5, 0, 10], [1920, 1080]), None, "empty");
        assert_eq!(rect([u32::MAX, 0, 2, 2], [u32::MAX, 1]), None, "no overflow");
    }

    #[cfg(test)]
    mod panel_scale_tests {
        use super::super::{Band, Row, Span, Tone, ask_panel_scale, panel_scale};
        use super::*;

        #[test]
        fn panel_scale_preserves_default_rounding_and_accounts_for_desktop_scale() {
            for (percent, expected) in [(75, 0.5625), (100, 0.75), (125, 0.9375), (150, 1.125), (200, 1.5)] {
                assert_eq!(scale_for(96, 1080, 1080, percent), expected);
            }
            assert_eq!(scale_for(120, 1080, 1080, 100), 1.0);
            assert_eq!(scale_for(144, 2160, 2160, 200), 2.25);
            assert_eq!(scale_for(144, 2160, 1080, 200), 1.125);
            assert_eq!(scale_for(96, 2160, 720, 75), 0.5);
            assert_eq!(scale_for(96, 0, 720, 100), 0.75);
        }

        #[test]
        fn only_f9_uploads_are_invalidated_by_a_panel_scale_change() {
            let output = |place| Output::new(place, 1920, 1080, DXGI_FORMAT_R8G8B8A8_UNORM, None);
            let original = PLACES.map(output);
            assert_eq!(panel_scale(), 100);
            for (asked, kept) in [(50, 75), (75, 75), (125, 125), (200, 200), (900, 200), (100, 100)] {
                ask_panel_scale(asked);
                let [menu, corner, banner, alert] = PLACES.map(output);
                assert_eq!(corner.panel_percent, Some(kept));
                assert_eq!(corner == original[1], kept == 100);
                assert_eq!(menu, original[0]);
                assert_eq!(banner, original[2]);
                assert_eq!(alert, original[3]);
            }
        }

        #[test]
        fn sdr_ten_bit_overlay_uses_display_values_without_a_pq_snapshot() {
            let picture = Picture { width: 1, height: 1, pixels: vec![[255, 128, 0]] };
            let mut word = 0u32;
            // SAFETY: one writable R10G10B10A2 texel.
            unsafe { encode_with_white(&picture, Texel::Rgb10a2, std::ptr::from_mut(&mut word).cast(), 4, None) };
            assert_eq!(word, 1023 | (513 << 10) | (3 << 30));
        }

        #[test]
        fn paper_white_rekeys_all_hdr10_panels_only() {
            for place in PLACES {
                let output = |format, white| Output::new(place, 1920, 1080, format, white);
                let hdr = |white| output(DXGI_FORMAT_R10G10B10A2_UNORM, white);
                let old = hdr(Some(150.0));
                let new = hdr(Some(203.0));
                assert_ne!(old, new);
                assert_eq!(old.pq_white, Some(150.0f32.to_bits()));
                assert_eq!(new.pq_white, Some(203.0f32.to_bits()));
                assert_eq!(hdr(None).pq_white, None);
                for format in [DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT] {
                    assert_eq!(output(format, Some(203.0)).pq_white, None);
                }
            }
        }

        #[test]
        fn delayed_corner_upload_uses_the_captured_white() {
            let picture = Picture { width: 1, height: 1, pixels: vec![[255; 3]] };
            let snapshot = |white| Output::new(Place::Corner, 1920, 1080, DXGI_FORMAT_R10G10B10A2_UNORM, white);
            let old = snapshot(Some(150.0));
            // The panel-scale test can change the global scale concurrently.
            let new = Output { panel_percent: old.panel_percent, ..snapshot(Some(203.0)) };
            assert!(old.only_white_changed(new));
            assert!(!old.only_white_changed(snapshot(None)));
            assert!(!old.only_white_changed(Output { width: 1280, ..new }));
            assert!(!old.only_white_changed(Output { panel_percent: None, ..new }));
            let pixel = |output: Output| {
                let mut word = 0u32;
                // SAFETY: the single pixel occupies the entire four-byte destination.
                unsafe { encode_with_white(&picture, Texel::Rgb10a2, std::ptr::from_mut(&mut word).cast(), 4, output.pq_white) };
                word
            };
            assert_eq!(pixel(new), crate::hdr::pq_word([255; 3], 203.0));
            assert_eq!(pixel(old), crate::hdr::pq_word([255; 3], 150.0));
            assert_eq!(pixel(snapshot(None)), u32::MAX);
        }

        #[test]
        fn large_panels_fit_both_axes_down_to_the_glyph_floor() {
            let row = Row { spans: vec![Span { column: 0, text: "x".repeat(30), tone: Tone::Text }], band: Band::Plain };
            let panel = Panel { columns: 30, rows: vec![row; 40], tabs: Vec::new(), active_tab: 0 };
            let fit = |width, height, dpi, panel_percent| {
                let output = Output { width, height, format: DXGI_FORMAT_R8G8B8A8_UNORM, panel_percent, pq_white: None };
                fit_corner(&panel, output, dpi, height)
            };
            for scale in [0.5, 0.5625, 0.75, 0.9375, 1.125, 1.5] {
                let look = Look::corner(scale);
                let (w, h) = size(&panel, &look);
                let width = look.px(w + 2 * CORNER_INSET);
                let height = look.px(h + 2 * CORNER_INSET);
                assert_eq!(fit(width, 2160, 96, Some(200)), Some(look));
                assert_eq!(fit(3840, height, 96, Some(200)), Some(look));
            }
            // Even 75% at 200% desktop DPI would exceed a 720p output.
            for percent in [75, 100, 200] {
                let look = fit(1280, 720, 192, Some(percent)).unwrap();
                let picture = raster(&panel, look);
                assert_eq!(look.scale, 0.75);
                assert!(picture.width + 2 * look.px(CORNER_INSET) <= 1280);
                assert!(picture.height + 2 * look.px(CORNER_INSET) <= 720);
            }
            assert!(fit(1280, 720, 192, None).is_none());
            assert!(fit(640, 360, 96, Some(200)).is_none());
        }

        /// Where the advisor's panel goes beside the F9 panel (at `f9`'s
        /// size, `None` hidden) and the top's (`top`): its look and its
        /// place, and the rectangles of F9 and of the top.
        struct Laid {
            look: Look,
            spot: Spot,
            rect: [u32; 4],
            f9: Option<[u32; 4]>,
            top: Option<[u32; 4]>,
        }

        fn lay_out_alert(
            alert: &Panel,
            (width, height, dpi): (u32, u32, u32),
            f9: Option<(&Panel, u32)>,
            top: Option<&Panel>,
        ) -> Laid {
            let format = DXGI_FORMAT_R8G8B8A8_UNORM;
            let mut room = Room::default();
            let f9 = f9.map(|(panel, percent)| {
                let output = Output { width, height, format, panel_percent: Some(percent), pq_white: None };
                let look = fit_corner(panel, output, dpi, height).expect("F9 fits");
                let (w, h) = size(panel, &look);
                let inset = look.px(CORNER_INSET);
                let y = corner_y(width, height, look.px(w), look.px(h), inset, true);
                let rect = [inset, y, look.px(w), look.px(h)];
                (room.corner_right, room.corner_bottom) = (rect[0] + rect[2], rect[1] + rect[3]);
                rect
            });
            let top = top.map(|panel| {
                let output = Output { width, height, format, panel_percent: None, pq_white: None };
                let look = fit_corner(panel, output, dpi, height).expect("the top fits");
                let (w, h) = size(panel, &look);
                let rect = [(width - look.px(w)) / 2, look.px(CORNER_INSET), look.px(w), look.px(h)];
                room.top_bottom = rect[1] + rect[3];
                rect
            });
            let output = Output { width, height, format, panel_percent: None, pq_white: None };
            let look = fit_alert(alert, output, room, dpi, height)
                .unwrap_or_else(|| panic!("the alert fits {width}x{height} {dpi} DPI {room:?}"));
            let (w, h) = size(alert, &look);
            let (w, h, pad) = (look.px(w), look.px(h), look.px(CORNER_INSET));
            let (spot, x, y) = alert_at(width, height, room, w, h, pad).expect("the fitted look has a place");
            Laid { look, spot, rect: [x, y, w, h], f9, top }
        }

        #[test]
        fn the_advisor_panel_shrinks_to_fit_and_never_covers_f9_or_the_top() {
            use super::super::advisor::{Cause, alert_panel};
            let alert = alert_panel(Cause::Shaders { left: 999_999 });
            let row = Row { spans: vec![Span { column: 0, text: "x".repeat(30), tone: Tone::Text }], band: Band::Plain };
            let simple = Panel { columns: 30, rows: vec![row.clone(); 4], tabs: Vec::new(), active_tab: 0 };
            let medium = Panel { columns: 30, rows: vec![row.clone(); 12], tabs: Vec::new(), active_tab: 0 };
            let full = Panel { columns: 30, rows: vec![row; 40], tabs: Vec::new(), active_tab: 0 };
            let progress = Panel { columns: 40, rows: vec![Row { band: Band::Plain, spans: Vec::new() }; 3], tabs: Vec::new(), active_tab: 0 };
            let apart = |a: [u32; 4], b: [u32; 4]| {
                a[0] + a[2] <= b[0] || b[0] + b[2] <= a[0] || a[1] + a[3] <= b[1] || b[1] + b[3] <= a[1]
            };
            for (width, height) in [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160)] {
                for dpi in [96, 168, 192] {
                    for f9 in [None, Some(&simple), Some(&medium), Some(&full)] {
                        for percent in 100..=200 {
                            for top in [None, Some(&progress)] {
                                let at = (width, height, dpi);
                                let laid = lay_out_alert(&alert, at, f9.map(|p| (p, percent)), top);
                                let Laid { look, spot, rect, .. } = laid;
                                let case = format!("{width}x{height} {dpi} DPI F9 {percent}% {spot:?} {look:?} {rect:?}");
                                assert!(look.scale >= 0.5, "{case}");
                                assert!(rect[0] + rect[2] <= width && rect[1] + rect[3] <= height, "{case}");
                                // The startup progress bar is never covered.
                                assert!(laid.top.is_none_or(|t| apart(rect, t)), "{case} covers the top");
                                assert!(laid.f9.is_none_or(|f| apart(rect, f)), "{case} covers F9");
                            }
                        }
                    }
                }
            }
            // 1080p at 96 DPI alone: the top's own size, in the middle.
            let laid = lay_out_alert(&alert, (1920, 1080, 96), None, None);
            assert_eq!((laid.look.scale, laid.spot), (0.75, Spot::Beside));
            assert_eq!(laid.rect[0], (1920 - laid.rect[2]) / 2);
            // At 720p the middle would cover F9: the same size, moved right.
            let laid = lay_out_alert(&alert, (1280, 720, 96), Some((&full, 100)), None);
            let f9 = laid.f9.unwrap();
            assert_eq!((laid.look.scale, laid.spot), (0.75, Spot::Beside));
            assert!(laid.rect[0] > (1280 - laid.rect[2]) / 2 && laid.rect[0] >= f9[0] + f9[2]);
            // At 200% desktop DPI and a 200% F9 it gets smaller beside it.
            let laid = lay_out_alert(&alert, (1920, 1080, 192), Some((&full, 200)), None);
            assert!(laid.look.scale < scale_for(192, 1080, 1080, 100), "{:?}", laid.look);
            assert_eq!(laid.spot, Spot::Beside);
        }

        #[test]
        fn failed_geometry_keeps_the_generation_until_it_can_fit() {
            use super::super::advisor::{Cause, alert_panel};
            let tiny = Output { width: 320, height: 200, format: DXGI_FORMAT_R8G8B8A8_UNORM, panel_percent: None, pq_white: None };
            let normal = Output { width: 1280, height: 720, ..tiny };
            let mut drawn: Option<Drawn> = None;
            let mut snapshots = 0;
            let mut fit = |generation, output, room| {
                let d = fit_panel(&mut drawn, Place::Alert, output, room, None, |seen| {
                    (seen != generation).then(|| {
                        snapshots += 1;
                        (generation, alert_panel(Cause::Shaders { left: 20 }))
                    })
                });
                d.unwrap().look
            };
            for _ in 0..100 {
                assert_eq!(fit(1, tiny, Room::default()), None);
            }
            assert!(fit(1, normal, Room::default()).is_some());
            let blocked = Room { corner_right: 1200, corner_bottom: 720, ..Room::default() };
            assert_eq!(fit(1, normal, blocked), None);
            assert!(fit(1, normal, Room::default()).is_some());
            assert!(fit(2, normal, Room::default()).is_some());
            assert_eq!(snapshots, 2);
        }

        #[test]
        fn the_advisor_panel_goes_under_f9_only_when_it_fits_nowhere_beside() {
            let alert = Panel { columns: 84, rows: vec![Row { band: Band::Plain, spans: Vec::new() }; 3], tabs: Vec::new(), active_tab: 0 };
            let room = Room { corner_right: 900, corner_bottom: 300, ..Room::default() };
            let output = Output { width: 1280, height: 720, format: DXGI_FORMAT_R8G8B8A8_UNORM, panel_percent: None, pq_white: None };
            let look = fit_alert(&alert, output, room, 96, 720).unwrap();
            // Under F9 it keeps the top's own size.
            assert_eq!(look.scale, 0.75);
            let (w, h) = size(&alert, &look);
            let (w, h, pad) = (look.px(w), look.px(h), look.px(CORNER_INSET));
            assert_eq!(place_alert(1280, 720, room, Spot::Beside, w, h, pad), None);
            let (spot, _, y) = alert_at(1280, 720, room, w, h, pad).unwrap();
            assert_eq!(spot, Spot::Under);
            assert!(y >= room.corner_bottom);
            // When neither direction fits, never paint over another panel.
            let room = Room { corner_bottom: 700, ..room };
            assert_eq!(fit_alert(&alert, output, room, 96, 720), None);
            // The same F9 upload leaves enough space by moving up 17 px.
            assert_eq!(corner_y(1280, 720, 864, 648, 36, false), 36);
            assert_eq!(corner_y(1280, 720, 864, 648, 36, true), 19);
            // Too small an output fits it nowhere.
            let tiny = Output { width: 320, height: 200, ..output };
            assert_eq!(fit_alert(&alert, tiny, Room::default(), 96, 200), None);
        }
    }

    /// The settings menu painted off the present, with a name for a picture.
    #[cfg(test)]
    mod menu_paint_tests {
        use super::super::{Band, Row, Span, Tone};
        use super::*;

        const TV: Output = Output {
            width: 3840,
            height: 2160,
            format: DXGI_FORMAT_R10G10B10A2_UNORM,
            panel_percent: None,
            pq_white: Some(200),
        };

        fn panel(title: &str) -> Panel {
            let span = |text: &str| Span { column: 0, text: text.into(), tone: Tone::Heading };
            let rule = || Row { band: Band::Rule, spans: Vec::new() };
            let title = Row { band: Band::Title, spans: vec![span(title), span("Picture")] };
            Panel { columns: 76, rows: vec![title, rule(), rule()], tabs: Vec::new(), active_tab: 0 }
        }

        type Shown = Option<Drawn<&'static str>>;

        /// The present that finds panel `number` in the middle.
        fn present<'a>(
            shown: &'a mut Shown,
            number: u64,
            title: &str,
            output: Output,
            menu: Option<u64>,
        ) -> &'a mut Drawn<&'static str> {
            let changed = |seen| (seen != number).then(|| (number, panel(title)));
            fit_panel(shown, Place::Middle, output, Room::default(), menu, changed).unwrap()
        }

        fn paint(number: u64, telemetry_tick: u64, picture: Option<&'static str>) -> PendingTequila<&'static str> {
            let picture = picture.map(|p| (p, tequila_ui::MenuLayout::default()));
            PendingTequila { number, output: TV, telemetry_tick, picture }
        }

        #[test]
        fn a_changed_menu_shows_its_last_picture_until_the_next_is_painted() {
            let mut shown = None;
            let d = present(&mut shown, 1, "Settings", TV, Some(0));
            assert!(d.panel.is_none() && d.due(7));
            assert!(d.take(paint(1, 7, Some("one")), TV).is_some());
            assert_eq!((d.panel, d.due(7), d.due(8)), (Some("one"), false, true));
            let d = present(&mut shown, 2, "Settings", TV, Some(0));
            assert_eq!((d.panel, d.due(7)), (Some("one"), true));
            // The next key press before that one is painted: it still shows,
            // and the last is painted after it.
            let d = present(&mut shown, 3, "Settings", TV, Some(0));
            assert!(d.take(paint(2, 7, Some("two")), TV).is_some());
            assert_eq!((d.panel, d.due(7)), (Some("two"), true));
            // One that fails leaves the picture, and waits for the next refresh.
            assert!(d.take(paint(3, 7, None), TV).is_none());
            assert_eq!((d.panel, d.due(7), d.due(8)), (Some("two"), false, true));
        }

        #[test]
        fn a_menu_opened_anew_shows_no_picture_of_the_last() {
            let mut shown = None;
            present(&mut shown, 1, "Settings", TV, Some(0)).take(paint(1, 7, Some("one")), TV);
            present(&mut shown, 2, "Settings", TV, Some(0));
            // Closed and opened while panel 2 is painted.
            let d = present(&mut shown, 3, "Settings", TV, Some(1));
            assert!(d.panel.is_none());
            assert!(d.take(paint(2, 7, Some("two")), TV).is_none());
            assert!(d.panel.is_none() && d.due(7));
            // Another panel in the middle is never kept, nor keeps one.
            assert!(present(&mut shown, 4, "Unlocked", TV, Some(1)).menu.is_none());
            let d = present(&mut shown, 5, "Settings", TV, Some(1));
            assert!(d.take(paint(4, 7, Some("toast")), TV).is_none());
            assert!(d.panel.is_none());
        }

        #[test]
        fn another_size_needs_another_picture_but_another_paper_white_does_not() {
            let mut shown = None;
            present(&mut shown, 1, "Settings", TV, Some(0)).take(paint(1, 7, Some("one")), TV);
            let brighter = Output { pq_white: Some(300), ..TV };
            let d = present(&mut shown, 1, "Settings", brighter, Some(0));
            assert_eq!((d.panel, d.due(7)), (Some("one"), false));
            let small = Output { width: 1920, height: 1080, ..brighter };
            let d = present(&mut shown, 1, "Settings", small, Some(0));
            assert!(d.panel.is_none() && d.due(7));
            assert!(d.take(paint(1, 7, Some("one")), small).is_none());
            // Too small for the menu: nothing to paint.
            let tiny = Output { width: 320, height: 200, ..small };
            assert!(!present(&mut shown, 1, "Settings", tiny, Some(0)).due(7));
        }

        #[test]
        fn one_painter_paints_every_picture() {
            // (Too small for the menu: nothing is uploaded, so no card is needed.)
            let tiny = Output { width: 320, height: 200, ..TV };
            for number in [1, 2] {
                TEQUILA_PAINTING.store(true, Ordering::Release);
                let source = panel("Settings");
                let asked = Asked { source, number, output: tiny, telemetry_tick: 7, painting: Painting };
                painter().unwrap().send(asked).unwrap();
                while TEQUILA_PAINTING.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
                let ready = PENDING_TEQUILA.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap();
                assert_eq!((ready.number, ready.telemetry_tick), (number, 7));
                assert!(ready.output == tiny && ready.picture.is_none());
            }
        }

        #[test]
        fn painted_on_the_present_a_change_drops_the_picture() {
            let mut shown = None;
            let d = present(&mut shown, 1, "Settings", TV, None);
            assert!(!d.due(7));
            d.panel = Some("one");
            d.telemetry_epoch = 7;
            assert_eq!((d.due(7), d.due(8)), (false, true));
            let d = present(&mut shown, 2, "Settings", TV, None);
            assert!(d.panel.is_none());
            assert!(d.take(paint(1, 8, Some("one, refreshed")), TV).is_none());
            assert!(d.take(paint(2, 8, Some("two, refreshed")), TV).is_some());
        }
    }
}

#[cfg(test)]
mod theme_tests {
    use super::*;

    #[test]
    fn small_f9_glyphs_keep_the_last_partial_column() {
        let look = Look::corner(0.5625); // 75% at 96 DPI.
        let mut panel = Panel { columns: 5, rows: vec![Row { band: Band::Plain, spans: vec![] }], tabs: Vec::new(), active_tab: 0 };
        let blank = raster(&panel, look);
        panel.rows[0].spans.push(Span { column: 2, text: "H".into(), tone: Tone::Text });
        let image = raster(&panel, look);
        let x = look.px(look.margin + 2 * CELL_W + 1) + 5;
        assert!((0..image.height).any(|y| {
            let i = (y * image.width + x) as usize;
            image.pixels[i] != blank.pixels[i]
        }));
    }

    #[test]
    fn slider_hit_testing_follows_the_rendered_grid() {
        let panel = Panel {
            columns: 76,
            rows: vec![
                Row { band: Band::Title, spans: vec![] },
                Row { band: Band::Rule, spans: vec![] },
                Row {
                    band: Band::Slider { selected: true, start: 34, end: 57, mark: u16::MAX },
                    spans: vec![],
                },
            ],
            tabs: Vec::new(),
            active_tab: 0,
        };
        for (width, height) in [(1280, 720), (1920, 1080), (3840, 2160), (3440, 1440)] {
            let output = (width, height);
            let s = scale(&panel, width, height);
            let image = raster(&panel, Look::menu(s));
            let x = (MARGIN + 57 * CELL_W) * s;
            let y = (1 + TITLE_H + RULE_H + ROW_H / 2) * s;
            assert_eq!(image.pixels[(y * image.width + x) as usize], palette().fg);
            let u = ((width - image.width) / 2 + x) as f32 / width as f32;
            let v = ((height - image.height) / 2 + y) as f32 / height as f32;
            let column = slider_column(&panel, output, [u, v], false).unwrap();
            assert!((column - 57.0).abs() < 0.001);
            assert_eq!(slider_column(&panel, output, [u, 0.0], false), None);
            assert_eq!(slider_column(&panel, output, [u, 0.0], true), Some(column));
        }
        assert_eq!(slider_column(&panel, (800, 600), [0.5; 2], true), None);
    }

    #[test]
    fn launcher_sunset_string_selects_the_vice_glass() {
        // Exactly what the launcher sets in LARP_OVERLAY_THEME for its default theme.
        let spec = "sunset;bg=#07142b;bg-elevated=#0b1d3d;surface=#112954;surface-hover=#17376e;\
                    border=#1e3e78;border-strong=#3968b8;fg=#f3f7ff;fg-muted=#a9c2e8;fg-subtle=#6d8cc0;\
                    accent=#ff74be;accent-fg=#07142b;ok=#5eead4;warn=#fbbf24;danger=#fb7185";
        let palette = OverlayPalette::parse(spec);
        assert!(palette.is_sunset());
        let glass = theme::GlassTheme::from_palette(palette);
        assert!(glass.shell_vice.is_some() && glass.graph_stops.is_some());
    }

    #[test]
    fn overlay_palette_parses_presets_and_token_overrides() {
        assert_eq!(OverlayPalette::parse("ember"), OverlayPalette::EMBER);
        assert_eq!(OverlayPalette::parse("paper"), OverlayPalette::PAPER);
        assert_eq!(OverlayPalette::parse("ink"), OverlayPalette::INK);
        assert_eq!(OverlayPalette::parse("sunset"), OverlayPalette::SUNSET);
        assert_eq!(OverlayPalette::parse("tequila"), OverlayPalette::SUNSET);
        assert_eq!(OverlayPalette::parse("unknown"), OverlayPalette::SUNSET);

        let custom = OverlayPalette::parse("obsidian;accent=#ff5500;bg=#101010;ok=#00ff88");
        assert_eq!(custom.bg, [0x10, 0x10, 0x10]);
        assert_eq!(custom.accent, [0xff, 0x55, 0x00]);
        assert_eq!(custom.ok, [0x00, 0xff, 0x88]);
        assert_eq!(custom.fg, OverlayPalette::OBSIDIAN.fg);
    }

    #[test]
    fn blend_shader_selects_exact_sdr_scrgb_and_hdr10_pq_modes() {
        use windows::Win32::Graphics::Dxgi::Common::{
            DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R10G10B10A2_UNORM,
            DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R8G8B8A8_UNORM,
        };
        assert_eq!(blend::hdr_blend_modes(DXGI_FORMAT_R8G8B8A8_UNORM, false), (0, 0));
        assert_eq!(blend::hdr_blend_modes(DXGI_FORMAT_B8G8R8A8_UNORM, false), (0, 0));
        assert_eq!(blend::hdr_blend_modes(DXGI_FORMAT_R10G10B10A2_UNORM, false), (0, 0));
        assert_eq!(blend::hdr_blend_modes(DXGI_FORMAT_R10G10B10A2_UNORM, true), (0, 1));
        assert_eq!(blend::hdr_blend_modes(DXGI_FORMAT_R16G16B16A16_FLOAT, false), (1, 0));
        assert_eq!(blend::hdr_blend_modes(DXGI_FORMAT_R16G16B16A16_FLOAT, true), (2, 0));
        for hdr in [false, true] {
            assert_eq!(blend::hdr_blend_modes(DXGI_FORMAT_R8_UNORM, hdr), (0, 2), "a cover is no colour");
        }
    }
}
