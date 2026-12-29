//! Tequila's settings menu (F10): the four pages it has in the other way to run the game, and one for what only this way has.
//!
//! The rows, their order and words, what the keys, a pad and the mouse do, and how the panel is put together are those of
//! `crates/larp-hle/src/settings/menu.rs` (adapted there from VODKA v0.8.0 and larp-more-better v0.7.0, GPL-3.0-or-later). What a choice does goes
//! through [`crate::settings`]; the picture of it is made by `tequila-overlay`.
use crate::settings::when_of;
use std::time::{Duration, Instant};

use larp_game::settings::{Ours, SETTINGS, Setting, TEQUILAS, Target, When};
use tequila_input::mnk;
use tequila_overlay::overlay::{self, Band, MenuHit, Panel, Row, Span, Tone, advisor};

use super::controls;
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
pub(super) const WHEN_AT: u16 = 60;
pub(super) const ABOUT_ROWS: usize = 2;
pub(super) const EFFECT_ROWS: usize = 2;

pub(super) const PICTURE_PAGE: usize = 0;
pub(super) const HDR_FX_PAGE: usize = 1;
const UNTESTED_PAGE: usize = 2;
pub(super) const CONTROLS_PAGE: usize = 3;
/// What Tequila's other way to run the game does not have.
pub(super) const NATIVE_PAGE: usize = 4;
pub(super) const PAGE_COUNT: usize = 5;
const PAGE_NAMES: [&str; PAGE_COUNT] = ["Picture", "HDR & FX", "Untested", "Controls", "Native"];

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
    held: u32,
    repeat: Option<(u32, Instant)>,
    swallow: Option<(u32, Instant)>,
    /// A line for the next panel.
    pub(super) note: Option<String>,
    limiter_seen: u64,
    raw_seen: &'static str,
    rr_paused: bool,
    exit_pending: bool,
}

/// Where Tequila has an option in its menu; new ones stand on the first page.
fn page_of(def: &Setting) -> usize {
    use larp_game::settings::Page;
    if matches!(def.target, Target::Reno4(_)) {
        return HDR_FX_PAGE;
    }
    match def.key {
        "pad_first_person" | "camera_notice" | "overlay_mode" | "overlay_key" | "first_person_key" => return HDR_FX_PAGE,
        "rr_preset" | "path_tracing" | "standalone_rtao" => return PICTURE_PAGE,
        "exposure" | "hdr_brightness_multiplier" | "hdr_peak_nits" => return HDR_FX_PAGE,
        _ => {}
    }
    if !SETTINGS[..TEQUILAS].iter().any(|s| s.key == def.key) {
        return NATIVE_PAGE;
    }
    match (def.page, def.key) {
        (Page::Untested, _) => UNTESTED_PAGE,
        (
            _,
            "hdr" | "hdr_peak_brightness" | "hdr_black_level" | "hdr_brightness" | "hdr_paper_white" | "hdr_ui_nits" | "gamma" | "first_person" | "first_person_fov"
            | "depth_of_field" | "vignette" | "aim_vignette" | "dark_edges" | "heat_haze" | "yellow_filter" | "motion_blur" | "motion_blur_limit" | "motion_blur_scale"
            | "scaling_mode" | "taa" | "sync_interval" | "rain_fix" | "panel_scale" | "perf_alerts",
        ) => HDR_FX_PAGE,
        _ => PICTURE_PAGE,
    }
}

/// The options on a page. (Those that Tequila has in its menu only, for as long as the game runs, stand beside their kin here too.)
struct PageRows {
    options: Vec<Shown>,
    reset: Option<usize>,
}

impl PageRows {
    fn len(&self) -> usize {
        self.options.len() + usize::from(self.reset.is_some())
    }

    fn get(&self, n: usize) -> Option<&Shown> {
        match self.reset {
            Some(i) if i == n => None,
            Some(i) if i < n => self.options.get(n - 1),
            _ => self.options.get(n),
        }
    }
}

fn on_page(page: usize) -> PageRows {
    let mut all: Vec<_> = settings::shown().into_iter().filter(|o| !o.def.at_launch() && page_of(o.def) == page).collect();
    if page == HDR_FX_PAGE && render::hdr::is_renodx() {
        all.retain(|o| !matches!(o.def.key, "hdr_brightness_multiplier" | "hdr_peak_nits"));
    }
    for (key, after) in [
        ("overlay_mode", "taa"),
        ("overlay_key", "panel_scale"),
        ("pad_first_person", "first_person"),
        ("first_person_key", "pad_first_person"),
        ("camera_notice", "first_person_key"),
        ("rr_preset", "beer_rr"),
        ("path_tracing", "rr_preset"),
        ("standalone_rtao", "path_tracing"),
        ("exposure", "hdr_ui_nits"),
        ("hdr_brightness_multiplier", "exposure"),
        ("hdr_peak_nits", "hdr_brightness_multiplier"),
    ] {
        let at = |key: &str| all.iter().position(|o| o.def.key == key);
        if let (Some(from), Some(_)) = (at(key), at(after)) {
            let one = all.remove(from);
            let to = all.iter().position(|o| o.def.key == after).map_or(all.len(), |n| n + 1);
            all.insert(to, one);
        }
    }
    let reset = all.iter().position(|o| o.def.key == "hdr_vignette").map(|i| i + 1);
    PageRows { options: all, reset }
}

fn index(pick: Pick) -> usize {
    pick.map_or(0, |i| i + 1)
}

fn pick(index: usize) -> Pick {
    index.checked_sub(1)
}

fn label(def: &Setting) -> &'static str {
    match def.key {
        "rr_preset" => "RR Preset",
        _ => def.label,
    }
}

fn default_is_off(def: &Setting) -> bool {
    def.key == "pad_first_person" || matches!(def.target, Target::SharperTextures | Target::PathTracing | Target::StandaloneRtao)
}

/// The choice a row's list is opened at.
fn begins_at(o: &Shown) -> usize {
    if default_is_off(o.def) { index(o.pick).max(1) } else { index(o.pick) }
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

/// Whether somebody else has the key of this choice, so that the menu passes it over. (After VK v0.9.1's `shortcut_conflict`, GPL-3.0-or-later. The
/// default is always to be had, so that there is a way back.)
fn taken(def: &Setting, to: Pick) -> bool {
    let vk = to.map_or(0, |i| def.choices[i].value as u8);
    match def.target {
        _ if vk == 0 => false,
        Target::OverlayKey => crate::screenshot::is_key(vk.into()) || (vk == 0x76 && crate::panels::first_person_key()) || bound(vk),
        Target::FirstPersonKey => crate::panels::is_overlay_key(vk.into()),
        _ => false,
    }
}

/// The choice `by` places on from the edit index `e`, or the next after it that is to be had.
fn step(def: &Setting, e: usize, by: usize) -> usize {
    let n = def.choices.len() + 1;
    (1..=n).map(|i| (e + i * by) % n).find(|&to| !taken(def, pick(to))).unwrap_or(e)
}

/// Whether the player has a control on a key.
fn bound(vk: u8) -> bool {
    let name = mnk::vk_name(vk);
    mnk::CONTROLS.iter().any(|control| mnk::format_binding(control.key).split(", ").any(|key| key == name))
}

fn text(o: &Shown, pick: Pick) -> String {
    let target = o.def.target;
    if matches!(target, Target::OverlayKey | Target::FirstPersonKey) {
        return pick.map_or_else(|| format!("default ({})", key_name(&o.usual)), |i| key_name(o.def.choices[i].text));
    }
    if target == Target::PathTracing {
        return ["Off", "Lite", "Full"][pick.unwrap_or(0)].into();
    }
    if target == Target::StandaloneRtao {
        return if pick == Some(1) { "On" } else { "Off" }.into();
    }
    if o.def.key == "pad_first_person" {
        return match pick {
            Some(1) => "Square/X + D-Pad Down",
            Some(2) => "L3 + R3",
            Some(3) => "Steam Grip",
            _ => "Off",
        }.into();
    }
    match pick {
        None if o.def.key == "aim_vignette" => "Follow dark edges".into(),
        None if matches!(target, Target::Warmth | Target::Darkening | Target::NrColorTone | Target::NrPasses | Target::SharperTextures | Target::Ours(Ours::AudioVolume | Ours::AudioDevice)) => o.usual.clone(),
        None if target == Target::FirstPersonFov => "Game default".into(),
        Some(i) if target == Target::FirstPersonFov => format!("{} deg", o.def.choices[i].text),
        Some(i) if target == Target::Upscaler && o.def.choices[i].text == "off" => "Game Default (TAAU)".into(),
        Some(i) if target == Target::Reno4(0) => ["Vanilla", "Vanilla+", "PhotopicDRT", "PsychoV-37", "SDR"][i].into(),
        Some(i) if target == Target::Reno4(12) => ["Auto", "DCI-P3", "BT.2020"][i].into(),
        None if target == Target::Reno4(0) => "PhotopicDRT".into(),
        None if matches!(target, Target::Reno4(_) | Target::HdrUiNits) => o.usual.clone(),
        Some(i) if target == Target::Hdr => ["Off", "HDR10", "RenoDX HDR"][i].into(),
        Some(i) => o.def.choices[i].text.into(),
        None if o.usual.is_empty() => "title".into(),
        None if target.in_block() => format!("title ({})", o.usual),
        None => format!("default ({})", o.usual),
    }
}

fn has_track(def: &Setting) -> bool {
    matches!(def.target, Target::Reno4(1..=11 | 14..=33) | Target::HdrUiNits | Target::FirstPersonFov | Target::Warmth | Target::Darkening | Target::NrColorTone | Target::Ours(Ours::AudioVolume))
}

/// Slider positions use edit indices. FOV includes the game default on its track.
/// The percentage tracks reserve reset for the default (custom for darkening).
fn track_range(def: &Setting) -> (usize, usize) {
    let first = match def.target {
        Target::FirstPersonFov => 0,
        Target::Darkening => 2, // default, custom, 0%, ...
        _ => 1,
    };
    (first, def.choices.len())
}

fn track_index(o: &Shown, edit: usize) -> usize {
    if edit == 0 && o.def.target == Target::Reno4(1) {
        return index(o.def.choices.iter().position(|c| c.text == "1000"));
    }
    if edit == 0 && matches!(o.def.target, Target::Reno4(_) | Target::HdrUiNits | Target::Warmth | Target::NrColorTone | Target::NrPasses | Target::Ours(Ours::AudioVolume)) {
        return index(o.def.choices.iter().position(|c| c.text == o.usual));
    }
    edit
}

/// What the player sees at once while he goes through the choices, before one is kept.
fn previews(def: &Setting) -> bool {
    has_track(def) || matches!(def.target, Target::Reno4(_) | Target::Exposure | Target::SharperTextures) || (def.key == "vignette" && def.when == When::Now)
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
        When::Now => "Takes effect at once.".into(),
        When::Reset => "Takes effect at once: the title makes its renderer's resources again.".into(),
        When::Start(why) => format!("Takes effect at the next start ({why})."),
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
        match self {
            Self::Pending => "Change saved for the next launch. The current session is unchanged.",
            Self::Off => "Max Ray Tracing is off.",
            Self::Active => "Max Ray Tracing is active in this session.",
            Self::Ready => "Max Ray Tracing is ready when the scene uses it.",
            Self::Paused => "Max Ray Tracing resumes automatically when Ray Reconstruction has enough VRAM.",
            Self::Inactive => "Your preference is saved. Max Ray Tracing needs DLSS and Ray Reconstruction.",
        }
    }
}

/// How an option stands, where somebody can say.
fn status(o: &Shown) -> String {
    let def = o.def;
    if matches!(def.target, Target::Reno4(_) | Target::HdrUiNits) && !(render::hdr::on() && render::hdr::is_renodx()) {
        return "Requires active RenoDX HDR.".into();
    }
    if matches!(def.key, "hdr_peak_brightness" | "hdr_black_level" | "hdr_brightness" | "hdr_paper_white" | "hdr_brightness_multiplier" | "hdr_peak_nits") && !render::hdr::on() {
        return "No effect while HDR10 is inactive.".into();
    }
    match def.target {
        Target::Hdr => render::hdr::status(),
        Target::Upscaler => upscaler(o),
        Target::UpscalerScale => settings::drawn_status(),
        Target::FrameGeneration | Target::FrameGenerator => render::generate::status(),
        Target::FrameWarp | Target::FrameWarpReach => render::warp::status(),
        Target::NeuralRendering | Target::NeuralRenderingScale | Target::NrLevel(_) | Target::NrPasses | Target::NrColorTone => render::neural::status(),
        Target::PerfAlerts => advisor::status(),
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
    };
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
    let mut title = vec![span(1, "Settings", Tone::Heading)];
    // (Two columns for brackets at each, and one after it.)
    let mut column = COLUMNS - PAGE_NAMES.iter().map(|name| name.len() as u16 + 3).sum::<u16>();
    for (i, name) in PAGE_NAMES.iter().enumerate() {
        let text = if i == page { format!("[{name}]") } else { format!(" {name} ") };
        let width = text.len() as u16 + 1;
        title.push(span(column, text, if i == page { Tone::Value } else { Tone::Dim }));
        column += width;
    }
    row(Band::Title, title)
}

/// What limits the frame rate now, under the title on every page.
pub(super) fn limiter_row() -> Row {
    let (text, tone) = advisor::limiter();
    row(Band::Plain, vec![span(1, "Limiter:", Tone::Dim), span(10, text, tone)])
}

/// So many rows of text, no more and no less.
pub(super) fn wrapped(text: &str, rows: usize, tone: Tone) -> Vec<Row> {
    let width = usize::from(COLUMNS - 2);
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
        let list = on_page(self.page);
        let mut rows: Vec<_> = list.options.iter().map(|o| o.def.key).collect();
        if let Some(i) = list.reset {
            rows.insert(i, "reset_reno4");
        }
        if self.page == NATIVE_PAGE {
            rows.push("exit_game");
        }
        rows
    }

    /// A poll of the input: `held` are the actions, `keys` the keys that are down. Whether the menu has the input, not the game.
    pub(super) fn poll(&mut self, held: u32, keys: &[u8]) -> bool {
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
        if act != 0 {
            self.act(act);
            if self.open {
                self.show();
            }
        } else if self.limiter_seen != advisor::generation()
            || (self.page == PICTURE_PAGE && (self.rr_paused != render::raw::rr_paused() || render::raw::armed() && self.raw_seen != render::raw::status()))
        {
            self.show();
        }
        true
    }

    pub(super) fn close(&mut self, by: u32) {
        self.put_back();
        self.exit_pending = false;
        mnk::set_capturing_rebind(false);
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
        let list = on_page(self.page);
        self.note = None;
        let all = list.len() + usize::from(self.page == NATIVE_PAGE);
        let at = self.cursor[self.page].min(all.saturating_sub(1));
        if self.edit.is_none() && self.moves(act, all) {
            self.exit_pending = false;
            return;
        }
        if self.page == NATIVE_PAGE && at == list.len() {
            return self.exit_action(act, crate::system::end);
        }
        if list.reset == Some(at) && act & CONFIRM != 0 {
            self.note = Some(match settings::reset_reno4() {
                Ok(()) => "RenoDX settings reset to defaults".into(),
                Err(why) => {
                    tracing::warn!("Couldn't reset RenoDX settings: {why}");
                    "Couldn't reset RenoDX settings".into()
                }
            });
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
            match &o.fixed {
                Some((_, by)) => self.note = Some(format!("Fixed by {by} in the environment: not changed here.")),
                None => self.edit = Some(begins_at(o)),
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
            // The default is Off. Show it just once.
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

    fn leave(&mut self) {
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
            self.note = Some("Could not save settings.ini. Check file access and try again.".into());
        }
    }

    // ---- The mouse ------------------------------------------------------------------------------------------------------------------------

    /// A button went down at a place of the window (parts of its width and height): a tab turns to its page, a row gets the cursor, and the row that
    /// has it its next choice (the right button: the one before).
    pub(super) fn click(&mut self, picture: [u32; 2], at: [f32; 2], right: bool) {
        if !self.open || self.rebind.is_some() {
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
                if list.reset == Some(n) {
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
                if self.page == HDR_FX_PAGE && on_page(self.page).reset == Some(to) {
                    if !right {
                        self.leave();
                        self.cursor[self.page] = to;
                        self.act(CONFIRM);
                        self.show();
                    }
                    return;
                }
                if to != self.cursor[self.page] {
                    self.leave();
                    (self.note, self.cursor[self.page]) = (None, to);
                } else if self.page == NATIVE_PAGE && to == on_page(NATIVE_PAGE).len() {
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
        self.rr_paused = self.page == PICTURE_PAGE && render::raw::rr_paused();
        self.raw_seen = if self.page == PICTURE_PAGE { render::raw::status() } else { "" };
        overlay::show(if self.page == CONTROLS_PAGE { self.controls_panel() } else { self.panel(self.raw_seen) });
    }

    pub(super) fn panel(&mut self, raw_status: &str) -> Panel {
        let list = on_page(self.page);
        let all = list.len() + usize::from(self.page == NATIVE_PAGE);
        let at = self.cursor[self.page].min(all.saturating_sub(1));
        let exit = self.page == NATIVE_PAGE && at == list.len();
        let paused = self.rr_paused || raw_status == render::raw::LOW_VRAM;
        let top = self.top[self.page].min(at);
        let about = match self.page {
            PICTURE_PAGE => "Display, performance, upscaling, and world density.",
            HDR_FX_PAGE => "HDR, camera, screen effects, and overlay options.",
            UNTESTED_PAGE => "Read by the title; their effect on this host is not known.",
            _ => "Options only the native way to run the game has.",
        };
        let count = span(WHEN_AT + 6, format!("{}/{}", (at + 1).min(all), all), Tone::Dim);
        let mut rows = vec![title_bar(self.page), limiter_row(), row(Band::Plain, vec![span(1, about, Tone::Dim), count]), rule()];
        for slot in 0..VISIBLE {
            let selected = top + slot == at;
            if list.reset == Some(top + slot) {
                let spans = vec![span(LABEL_AT, "Reset RenoDX Settings", if selected { Tone::Heading } else { Tone::Text }), span(VALUE_AT, "Restore defaults", Tone::Later)];
                rows.push(row(if selected { Band::Selected } else { Band::Plain }, spans));
                continue;
            }
            if self.page == NATIVE_PAGE && top + slot == list.len() {
                let value = if self.exit_pending { "Confirm exit?" } else { "To desktop" };
                let spans = vec![span(LABEL_AT, "Exit Game", if selected { Tone::Heading } else { Tone::Text }), span(VALUE_AT, value, Tone::Later)];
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
        let reset = list.reset == Some(at);
        let about = if reset { "Restore RenoDX defaults and automatic peak brightness. HDR mode and locked settings stay unchanged." } else if exit { "Close the game and return to the desktop. Unsaved progress may be lost." } else { selected.map_or("", |o| o.def.about) };
        rows.extend(wrapped(about, ABOUT_ROWS, Tone::Text));
        let (effect, tone, state) = match selected {
            Some(o) if matches!(o.def.target, Target::PathTracing | Target::StandaloneRtao) => {
                let reason = if o.def.target == Target::PathTracing {
                    render::pt::suspended().map(|(_, why)| why)
                } else {
                    render::pt::rtao_held()
                };
                let detail = if render::pt::switch_pending() { "Waiting for the next frame reset." } else { reason.unwrap_or("Changes apply at the next frame reset.") };
                (detail.into(), if reason.is_some() { Tone::Later } else { Tone::Now }, status(o))
            }
            Some(o) if o.def.target == Target::RayReconstruction && paused => (
                "Super Resolution is in use until enough VRAM is available.".into(), Tone::Later, render::raw::LOW_VRAM.into()
            ),
            Some(o) => match (&o.fixed, when_of(o.def)) {
                (Some((value, by)), _) => {
                    let state = if o.def.target == Target::BeerRr { raw_status } else { "" };
                    (format!("Fixed by {by}={value} in the environment; the file's value is not used."), Tone::Fixed, state.into())
                }
                (None, _) if o.def.target == Target::BeerRr => {
                    let rt = MaxRt::of(o, raw_status);
                    (rt.effect().into(), rt.badge().1, raw_status.into())
                }
                (None, _) if previews(o.def) => ("Preview live. Confirm to save to settings.ini.".into(), Tone::Now, status(o)),
                (None, when @ When::Start(_)) if o.running != o.pick => {
                    (when_said(when), Tone::Later, format!("This run: {}.", text(o, o.running)))
                }
                (None, when) => (when_said(when), when_text(when).1, status(o)),
            },
            None if reset => ("Press A or Enter to reset immediately.".into(), Tone::Later, String::new()),
            None if exit => {
                let effect = if self.exit_pending { "Press A or Enter again to exit. Press B or Esc to cancel." } else { "Press A or Enter to review the exit confirmation." };
                (effect.into(), Tone::Later, String::new())
            }
            None => (String::new(), Tone::Dim, String::new()),
        };
        rows.extend(wrapped(&effect, EFFECT_ROWS, tone));
        let status_tone = if self.note.is_none() && selected.is_some_and(|o| o.def.target == Target::BeerRr) { tone } else { Tone::Later };
        rows.push(row(Band::Plain, vec![span(1, self.note.clone().unwrap_or(state), status_tone)]));
        rows.push(rule());
        let hints = match selected {
            _ if self.exit_pending => "A/Enter choose Exit Game   B/Esc cancel",
            Some(o) if self.edit.is_some() && has_track(o.def) => "Left/Right adjust   Down reset   A/Enter save   B/Esc cancel",
            Some(o) if self.edit.is_some() && previews(o.def) => "Left/Right preview   A/Enter keep   B/Esc cancel",
            _ if self.edit.is_some() => "Left/Right choose   A/Enter set   F10 set and hide   B/Esc cancel",
            _ => "Up/Down move   Left/Right page   A/Enter change   B/Esc close   F10 hide",
        };
        rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
        Panel { columns: COLUMNS, rows }
    }
}

/// Draw the mark at the effective value even when the file says default.
fn track(o: &Shown, selected: bool, edit: Option<usize>) -> Row {
    let value = edit.map_or(o.pick, pick);
    let (first, last) = track_range(o.def);
    let at = track_index(o, index(value)).saturating_sub(first);
    let mark = (at * usize::from(u16::MAX) / (last - first)) as u16;
    let spans = vec![
        span(LABEL_AT, o.def.label, if selected { Tone::Heading } else { Tone::Text }),
        span(if o.def.target == Target::FirstPersonFov { 21 } else { 28 }, text(o, value), Tone::Value),
        span(WHEN_AT, RESET, if value.is_some() { Tone::Text } else { Tone::Dim }),
        span(WHEN_AT + 10, "now", Tone::Now),
    ];
    row(Band::Slider { selected, start: START, end: END, mark }, spans)
}
