//! The menu's page "Mods": what is installed, to be looked at. Nothing on it changes a file; the launcher manages mods.
//!
//! The disk is read when the page is first shown after the menu opens, and on "Refresh list". (The footer's hints are English, as on every page: the
//! renderer reads them.)
use larp_core::i18n;
use tequila_overlay::overlay::{Band, Panel, Tone};

use super::menu::*;
use crate::mods::installed::{self, Mod, Snapshot, Source};

/// The rows before the mods: what is shown, and reading anew.
const FILTER_ROW: usize = 0;
const REFRESH_ROW: usize = 1;
const FIRST_MOD: usize = 2;
/// A name as long as its column.
const NAME_WIDTH: usize = 30;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Enabled,
    Disabled,
    Library,
    Marketplace,
    Manual,
    Warnings,
}

impl Filter {
    const ALL: [Self; 7] = [Self::All, Self::Enabled, Self::Disabled, Self::Library, Self::Marketplace, Self::Manual, Self::Warnings];

    fn shows(self, m: &Mod) -> bool {
        match self {
            Self::All => true,
            Self::Enabled => m.enabled,
            Self::Disabled => !m.enabled,
            Self::Library => m.source == Source::Library,
            Self::Marketplace => m.source == Source::Marketplace,
            Self::Manual => m.source == Source::Manual,
            Self::Warnings => m.missing != 0,
        }
    }

    fn said(self) -> &'static str {
        i18n::text(match self {
            Self::All => "menu.f10.mods.filter_all",
            Self::Enabled => "menu.f10.mods.enabled",
            Self::Disabled => "menu.f10.mods.disabled",
            Self::Library => "menu.f10.mods.source_library",
            Self::Marketplace => "menu.f10.mods.source_marketplace",
            Self::Manual => "menu.f10.mods.source_manual",
            Self::Warnings => "menu.f10.mods.filter_warnings",
        })
    }

    fn next(self, back: bool) -> Self {
        let n = Self::ALL.len();
        Self::ALL[(self as usize + if back { n - 1 } else { 1 }) % n]
    }
}

#[derive(Default)]
pub(super) struct ModsPage {
    /// None until the page is shown.
    pub(super) snapshot: Option<Snapshot>,
    pub(super) filter: Filter,
}

impl ModsPage {
    fn read(&mut self) -> &Snapshot {
        self.snapshot.get_or_insert_with(installed::here)
    }

    fn shown(&mut self) -> Vec<Mod> {
        let filter = self.filter;
        self.read().mods.iter().filter(|m| filter.shows(m)).cloned().collect()
    }

    /// Rows the cursor can be on. (With nothing to show, the line that says so is not one.)
    pub(super) fn len(&mut self) -> usize {
        FIRST_MOD + self.shown().len()
    }
}

/// What is wrong with the whole, the most telling first.
fn warnings(snapshot: &Snapshot) -> Vec<String> {
    let mut all = snapshot.problems.clone();
    if snapshot.library_damaged {
        all.push(i18n::text("menu.f10.mods.warn_library").to_owned());
    }
    if snapshot.marketplace_damaged {
        all.push(i18n::text("menu.f10.mods.warn_marketplace").to_owned());
    }
    if snapshot.vise_missing {
        all.push(i18n::text("menu.f10.mods.warn_vise").to_owned());
    }
    let missing = snapshot.mods.iter().filter(|m| m.missing != 0).count();
    if missing != 0 {
        all.push(i18n::format("menu.f10.mods.warn_incomplete", &[&missing]));
    }
    all
}

fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most { text.to_owned() } else { format!("{}...", text.chars().take(most - 3).collect::<String>()) }
}

fn source(of: Source) -> &'static str {
    match of {
        Source::Library => Filter::Library.said(),
        Source::Marketplace => Filter::Marketplace.said(),
        Source::Manual => Filter::Manual.said(),
    }
}

impl Menu {
    pub(super) fn act_on_mods(&mut self, act: u32) {
        let all = self.mods.len();
        self.note = None;
        if self.moves(act, all) {
            return;
        }
        if act & CONFIRM != 0 {
            match self.cursor[MODS_PAGE] {
                FILTER_ROW => self.filter_mods(false),
                REFRESH_ROW => {
                    self.mods.snapshot = None;
                    self.mods.read();
                    self.note = Some(i18n::text("menu.f10.mods.refreshed").to_owned());
                }
                _ => {}
            }
        } else if act & BACK != 0 {
            self.close(BACK);
        }
    }

    fn filter_mods(&mut self, back: bool) {
        self.mods.filter = self.mods.filter.next(back);
        self.top[MODS_PAGE] = 0;
    }

    /// A click on the `n`th row: the first one gets the cursor, one on the row that has it does what the row does.
    pub(super) fn click_on_mods(&mut self, n: usize, right: bool) {
        if n >= self.mods.len() {
            return;
        }
        self.note = None;
        if n != self.cursor[MODS_PAGE] {
            self.cursor[MODS_PAGE] = n;
        } else if right && n == FILTER_ROW {
            self.filter_mods(true);
        } else if !right {
            self.act_on_mods(CONFIRM);
        }
    }

    pub(super) fn mods_panel(&mut self) -> Panel {
        let list = self.mods.shown();
        let all = FIRST_MOD + list.len();
        // (A refresh can leave fewer.)
        let at = self.cursor[MODS_PAGE].min(all - 1);
        self.cursor[MODS_PAGE] = at;
        self.top[MODS_PAGE] = self.top[MODS_PAGE].min(all.saturating_sub(VISIBLE));
        self.scroll();
        let top = self.top[MODS_PAGE];
        let count = span(WHEN_AT + 6, format!("{}/{all}", at + 1), Tone::Dim);
        let about = span(1, cut(i18n::text("menu.f10.mods.about_page"), usize::from(WHEN_AT) + 4), Tone::Dim);
        let mut rows = vec![title_bar(MODS_PAGE), limiter_row(), row(Band::Plain, vec![about, count]), rule()];
        for slot in 0..VISIBLE {
            let n = top + slot;
            let selected = n == at;
            let label_tone = if selected { Tone::Heading } else { Tone::Text };
            let band = if selected { Band::Selected } else { Band::Plain };
            let spans = match n {
                FILTER_ROW => vec![span(LABEL_AT, i18n::text("menu.f10.mods.show"), label_tone), span(VALUE_AT, self.mods.filter.said(), Tone::Value)],
                REFRESH_ROW => {
                    let value = i18n::text("menu.f10.mods.press_enter");
                    vec![span(LABEL_AT, i18n::text("menu.f10.mods.refresh"), label_tone), span(VALUE_AT, value, Tone::Value)]
                }
                _ => match list.get(n - FIRST_MOD) {
                    Some(m) => {
                        let (state, tone) = if m.missing != 0 {
                            (i18n::text("menu.f10.mods.incomplete"), Tone::Later)
                        } else if m.enabled {
                            (Filter::Enabled.said(), Tone::Value)
                        } else {
                            (Filter::Disabled.said(), Tone::Dim)
                        };
                        vec![
                            span(LABEL_AT, cut(&m.name, NAME_WIDTH), label_tone),
                            span(VALUE_AT, state, tone),
                            span(WHEN_AT, source(m.source), Tone::Dim),
                        ]
                    }
                    None if n == FIRST_MOD => {
                        let none = if self.mods.read().mods.is_empty() { "menu.f10.mods.empty" } else { "menu.f10.mods.empty_filter" };
                        vec![span(LABEL_AT, i18n::text(none), Tone::Dim)]
                    }
                    None => Vec::new(),
                },
            };
            rows.push(row(band, spans));
        }
        rows.push(rule());

        let filter = self.mods.filter;
        let snapshot = self.mods.read();
        let wrong = warnings(snapshot);
        let enabled = snapshot.mods.iter().filter(|m| m.enabled).count();
        let summary = i18n::format("menu.f10.mods.summary", &[&enabled, &(snapshot.mods.len() - enabled), &wrong.len()]);
        let read_only = i18n::text("menu.f10.mods.read_only").to_owned();
        let selected = at.checked_sub(FIRST_MOD).and_then(|n| list.get(n));
        let (about, effect, tone) = match selected {
            Some(m) => {
                let mut about = match &m.version {
                    Some(version) => i18n::format("menu.f10.mods.version_files", &[&cut(version, 80), &m.files]),
                    None => i18n::format("menu.f10.mods.files", &[&m.files]),
                };
                if let Some(place) = &m.place {
                    about = format!("{about} {}", cut(place, 90));
                }
                if m.missing != 0 {
                    (about, i18n::format("menu.f10.mods.warn_missing", &[&m.missing]), Tone::Later)
                } else {
                    (about, read_only, Tone::Now)
                }
            }
            None => {
                let about = match at {
                    FILTER_ROW => i18n::format("menu.f10.mods.show_about", &[&filter.said()]),
                    _ => i18n::text("menu.f10.mods.refresh_about").to_owned(),
                };
                match wrong.first() {
                    Some(first) => (about, first.clone(), Tone::Later),
                    None => (about, read_only, Tone::Now),
                }
            }
        };
        rows.extend(wrapped(&about, ABOUT_ROWS, Tone::Text));
        rows.extend(wrapped(&effect, EFFECT_ROWS, tone));
        let (status, status_tone) = match &self.note {
            Some(note) => (note.clone(), Tone::Now),
            None => (summary, if wrong.is_empty() { Tone::Dim } else { Tone::Later }),
        };
        rows.push(row(Band::Plain, vec![span(1, status, status_tone)]));
        rows.push(rule());
        let hints = format!("Up/Down move  Left/Right page  A/Enter filter/refresh  Esc close  {} hide", menu_key_name());
        rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
        Panel { columns: COLUMNS, rows, tabs: panel_tabs(), active_tab: MODS_PAGE }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::f1;
    use tequila_overlay::overlay;

    fn one(name: &str, source: Source, enabled: bool, missing: usize) -> Mod {
        Mod { name: name.into(), source, version: Some("1.0".into()), enabled, files: 3, missing, place: None }
    }

    fn page(mods: Vec<Mod>) -> Menu {
        let mut menu = Menu::default();
        (menu.page, menu.open) = (MODS_PAGE, true);
        menu.mods.snapshot = Some(Snapshot { mods, ..Default::default() });
        menu
    }

    fn selected(panel: &Panel) -> Vec<String> {
        panel.rows.iter().find(|r| r.band == Band::Selected).unwrap().spans.iter().map(|s| s.text.clone()).collect()
    }

    fn says(panel: &Panel, what: &str) -> bool {
        panel.rows.iter().flat_map(|r| &r.spans).any(|s| s.text.contains(what))
    }

    #[test]
    fn rows_scroll_filter_and_say_what_is_wrong() {
        let _one = crate::settings::alone();
        let mut mods: Vec<_> = (0..30).map(|i| one(&format!("Mod {i:02}"), Source::Library, true, 0)).collect();
        mods.push(one("A name that is much longer than its column is wide", Source::Marketplace, false, 0));
        mods.push(one("Broken", Source::Manual, true, 2));
        let mut menu = page(mods);
        assert_eq!(menu.mods.len(), 34);
        let panel = menu.mods_panel();
        assert_eq!(selected(&panel), ["Show", "All"]);
        assert_eq!(panel.rows.len(), 4 + VISIBLE + 8);
        assert!(says(&panel, "31 enabled, 1 disabled, 1 warnings"), "{panel:?}");

        menu.act_on_mods(UP);
        let panel = menu.mods_panel();
        assert_eq!(selected(&panel), ["Broken", "Files missing", "Manual"]);
        assert!(says(&panel, "34/34") && says(&panel, "2 expected files are missing"));
        menu.act_on_mods(UP);
        assert_eq!(selected(&menu.mods_panel()), ["A name that is much longer ...", "Disabled", "Marketplace"]);
        menu.act_on_mods(DOWN);
        menu.act_on_mods(DOWN);
        assert_eq!(menu.cursor[MODS_PAGE], 0);

        menu.act_on_mods(CONFIRM);
        assert_eq!((menu.mods.filter, menu.mods.len()), (Filter::Enabled, 33));
        menu.click_on_mods(0, true);
        menu.click_on_mods(0, true);
        assert_eq!((menu.mods.filter, menu.mods.len()), (Filter::Warnings, 3));
        menu.click_on_mods(2, false);
        assert_eq!(selected(&menu.mods_panel())[0], "Broken");
        menu.click_on_mods(20, false);
        assert_eq!(menu.cursor[MODS_PAGE], 2, "nothing is there");
        assert_eq!(menu.page, MODS_PAGE);
    }

    #[test]
    fn an_empty_list_and_the_other_pages_beside_it() {
        let _one = crate::settings::alone();
        let mut menu = page(Vec::new());
        let panel = menu.mods_panel();
        assert!(says(&panel, "No mods found") && says(&panel, "1/2"));
        menu.act_on_mods(RIGHT);
        assert_eq!(menu.page, DISPLAY_PAGE);
        menu.page = MODS_PAGE;
        menu.act_on_mods(f1::PREV_PAGE);
        assert_eq!(menu.page, CONTROLS_PAGE);
    }

    #[test]
    fn closing_forgets_the_snapshot_and_damage_is_said() {
        let _one = crate::settings::alone();
        let mut menu = page(Vec::new());
        menu.mods.snapshot = Some(Snapshot { library_damaged: true, ..Default::default() });
        assert!(says(&menu.mods_panel(), "state.json cannot be read"));
        menu.act_on_mods(BACK);
        assert!(!menu.open && menu.mods.snapshot.is_none());
    }

    #[test]
    fn the_glass_menu_takes_the_page() {
        let _one = crate::settings::alone();
        let mut menu = page(vec![one("World Outfits", Source::Library, true, 0), one("TrueKeys", Source::Manual, false, 0)]);
        menu.cursor[MODS_PAGE] = 2;
        overlay::show(menu.mods_panel());
        let laid = overlay::lay([1600, 900]);
        assert!(!laid.is_empty());
        if let Some(to) = std::env::var_os("LARP_TEST_PICTURES") {
            let output = [1600, 900];
            let mut all = crate::panels::Pane { at: [0, 0], size: output, texels: vec![0; (output[0] * output[1]) as usize] };
            for l in &laid {
                for (row, line) in l.image.texels.chunks(l.image.size[0] as usize).enumerate() {
                    let at = (l.at[1] as usize + row) * output[0] as usize + l.at[0] as usize;
                    all.texels[at..at + line.len()].copy_from_slice(line);
                }
            }
            f1::tests::png(&std::path::Path::new(&to).join("f10-mods.png"), output, &all);
        }
        overlay::hide();
    }
}
