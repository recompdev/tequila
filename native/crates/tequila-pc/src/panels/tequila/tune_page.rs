//! The menu's page "Tune my PC": one row that finds the best-looking settings which reach a frame rate on this PC, puts them on, and shows before and
//! after. `crate::scene::bench::tune` searches, in a game begun anew with a copy of the player's saves and settings; that game begins the player's
//! again, and here the result is taken. From Xiaohu v4.3.0 (`panels/f1/tune.rs`, `larpxiaohu/xiaohu-launcher`, GPL-3.0-or-later), for F10.
//!
//! The player's settings are changed in one place only, [`put_on`], after the run, and what they were is written down first ([`BEFORE`]). What is asked
//! for waits in a file of its own ([`JOB`]), which says how far it is: a run that never came back (a crash, a closed window, the power) changes nothing,
//! and one that was cut off while the settings were put on has them put back at the next start ([`Then`]).
//!
//! `LARP_PC_TUNE=0` turns it off: nothing can be started then.
use std::fmt::Display;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use larp_core::i18n;
use tequila_overlay::overlay::{Band, Panel, Tone};

use super::menu::*;
use crate::render::frames::world_drawn;
use crate::scene::bench::{self, tune};
use crate::settings;
use tune::{Found, Limit, Numbers};

/// The files beside the player's settings: what is asked for until its result is taken ([`RUNS`] or [`APPLIES`]); what the settings that were changed
/// were before (a line `key = word` for each); and the last result ([`Card`]).
const JOB: &str = "tune-job.txt";
const BEFORE: &str = "tune-before.txt";
const LAST: &str = "tune-last.txt";
/// The run is under way, and nothing of the player's is changed.
const RUNS: &str = "run";
/// The settings are being put on: what they were is in [`BEFORE`] already.
const APPLIES: &str = "apply";
/// A label and a value as long as their columns.
const LABEL_WIDTH: usize = (VALUE_AT - LABEL_AT - 1) as usize;
const VALUE_WIDTH: usize = (COLUMNS - VALUE_AT - 1) as usize;

fn tr(key: &'static str) -> &'static str {
    i18n::text(key)
}

fn fmt(key: &'static str, args: &[&dyn Display]) -> String {
    i18n::format(key, args)
}

/// The switch says no.
fn off(word: Option<&str>) -> bool {
    word.is_some_and(|word| matches!(word.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

fn is_off() -> bool {
    static OFF: OnceLock<bool> = OnceLock::new();
    *OFF.get_or_init(|| off(std::env::var("LARP_PC_TUNE").ok().as_deref()))
}

/// The goals there are, in frames a second. `hz`: the screen's rate, a goal of its own where it is more than 60 and the benchmark can see it.
fn goals(hz: u32) -> Vec<u32> {
    std::iter::once(60).chain(Some(hz).filter(|hz| (61..=tune::MOST).contains(hz))).chain([40]).collect()
}

fn goal_name(fps: u32) -> String {
    match fps {
        60 => tr("menu.f10.tune.goal.sixty").to_owned(),
        40 => tr("menu.f10.tune.goal.picture").to_owned(),
        hz => fmt("menu.f10.tune.goal.screen", &[&hz]),
    }
}

/// How often a second the screen with the game's window shows a picture (0: nobody knows).
fn screen_rate() -> u32 {
    use windows_sys::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromWindow};
    let Some(window) = crate::system::window::handle() else { return 0 };
    // SAFETY: plain questions into structures that say how large they are.
    unsafe {
        let mut screen: MONITORINFOEXW = std::mem::zeroed();
        screen.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let mut mode: DEVMODEW = std::mem::zeroed();
        mode.dmSize = size_of::<DEVMODEW>() as u16;
        let monitor = MonitorFromWindow(window as *mut _, MONITOR_DEFAULTTONEAREST);
        let known = GetMonitorInfoW(monitor, (&raw mut screen).cast()) != 0 && EnumDisplaySettingsW(screen.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode) != 0;
        if known { mode.dmDisplayFrequency } else { 0 }
    }
}

/// The settings of these keys as the menu names them.
fn labels<'a>(keys: impl Iterator<Item = &'a str>) -> String {
    let all = settings::shown();
    keys.filter_map(|key| all.iter().find(|o| o.def.key == key)).map(|o| label(o.def)).collect::<Vec<_>>().join(", ")
}

// ---- A result -----------------------------------------------------------------------------------------------------------------------------

/// Whether there are old settings to put back, nearest ones that wait for the player's word, or neither.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Plain,
    Restore,
    Offer,
}

impl Kind {
    const ALL: [(Self, &'static str); 3] = [(Self::Plain, "plain"), (Self::Restore, "restore"), (Self::Offer, "offer")];

    fn word(self) -> &'static str {
        Self::ALL.iter().find(|(kind, _)| *kind == self).map_or("plain", |(_, word)| *word)
    }
}

/// One setting that gets another value: which it is, its new choice, the word that makes it what it was, and what it was and is then, as the menu says.
#[derive(Clone, Debug, PartialEq)]
struct Change {
    key: String,
    to: Option<usize>,
    back: &'static str,
    was: String,
    is: String,
}

/// The last result: what the run found, and what became of it.
#[derive(Clone, Debug, PartialEq)]
struct Card {
    /// The run's own text, which [`Found`] is read from.
    text: String,
    found: Found,
    kind: Kind,
    /// The settings' keys, what they were and what they are.
    changes: Vec<[String; 3]>,
    /// The graphics card and the size of the picture it was measured with.
    pc: String,
}

impl Card {
    /// The run's text, and ours after an empty line.
    fn render(&self) -> String {
        let mut text = format!("{}\n\ncard {}\n", self.text.trim_end(), self.kind.word());
        for change in &self.changes {
            text += &format!("change {}\n", change.join("\t"));
        }
        if !self.pc.is_empty() {
            text += &format!("pc {}\n", self.pc);
        }
        text
    }

    fn parse(text: &str) -> Option<Self> {
        let (run, ours) = text.split_once("\n\ncard ")?;
        let mut lines = ours.lines();
        let word = lines.next()?;
        let kind = Kind::ALL.iter().find(|(_, of)| *of == word)?.0;
        let (mut changes, mut pc) = (Vec::new(), String::new());
        for line in lines {
            if let Some(change) = line.strip_prefix("change ") {
                let mut parts = change.split('\t').map(str::to_owned);
                changes.push([parts.next()?, parts.next()?, parts.next()?]);
            } else if let Some(of) = line.strip_prefix("pc ") {
                pc = of.to_owned();
            }
        }
        Some(Self { text: run.to_owned(), found: Found::parse(run)?, kind, changes, pc })
    }
}

/// What came of it, in a sentence. `offered`: the settings it found are not on, and wait for the player's word.
fn verdict(found: &Found, offered: bool) -> String {
    let processor = found.limit == Some(Limit::Processor);
    tr(match (found.sets.is_empty(), found.reached) {
        (true, true) => "menu.f10.tune.result.already",
        (true, false) if processor => "menu.f10.tune.result.processor",
        (true, false) => return fmt("menu.f10.tune.result.nothing", &[&format!("{:.1}", found.noise)]),
        (false, true) => "menu.f10.tune.result.reached",
        (false, false) if offered => "menu.f10.tune.result.offer",
        (false, false) => "menu.f10.tune.result.nearest",
    })
    .to_owned()
}

/// What a measure had: in short, and with the card's memory where that is known.
fn numbers(n: &Numbers) -> [String; 2] {
    let (fps, low) = (format!("{:.0}", n.fps), format!("{:.0}", n.low));
    let short = fmt("menu.f10.tune.numbers_plain", &[&fps, &low]);
    if n.used == 0 || n.room == 0 {
        return [short.clone(), short];
    }
    let gb = |mib: u64| format!("{:.1}", mib as f64 / 1024.0);
    [short, fmt("menu.f10.tune.numbers", &[&fps, &low, &gb(n.used), &gb(n.room)])]
}

// ---- The player's settings ----------------------------------------------------------------------------------------------------------------

/// What of a run's settings would be another value than the player has now. Changes nothing.
fn plan(sets: &[(String, String)]) -> Vec<Change> {
    let all = settings::shown();
    let one = |(key, value): &(String, String)| {
        // (A variable that holds it now, or a value that no word brings back: it stays.)
        if tune::own(key).is_none_or(|own| own.held) {
            return None;
        }
        let o = all.iter().find(|o| o.def.key == key)?;
        let to = settings::named(key, value).ok()?;
        let back = o.pick.map_or("default", |i| o.def.choices[i].text);
        (to != o.pick).then(|| Change { key: key.clone(), to, back, was: text(o, o.pick), is: text(o, to) })
    };
    sets.iter().filter_map(one).collect()
}

/// Puts them on, for good, or changes nothing. What they were is written down before the first of them changes, and [`JOB`] says that it is under way
/// until all are.
fn put_on(home: &Path, planned: &[Change]) -> Result<(), String> {
    let before: String = planned.iter().map(|p| format!("{} = {}\n", p.key, p.back)).collect();
    let save = |name: &str, text: &str| std::fs::write(home.join(name), text).map_err(|e| format!("{name}: {e}"));
    save(BEFORE, &before)?;
    save(JOB, APPLIES)?;
    for p in planned {
        if let Err(why) = settings::choose(&p.key, p.to) {
            // (If that fails too, the job's file stays, and the next start tries again.)
            put_back(home)?;
            forget(home, JOB);
            return Err(format!("{}: {why}", p.key));
        }
    }
    forget(home, JOB);
    Ok(())
}

/// The lines of [`BEFORE`]: the setting and the word that makes it what it was.
fn before_lines(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|line| line.split_once(" = ")).map(|(key, word)| (key.trim(), word.trim())).filter(|(key, word)| !key.is_empty() && !word.is_empty())
}

/// Makes the settings what they were before the last run changed them. An error: some are not, and what they were is still written down.
fn put_back(home: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(home.join(BEFORE)).map_err(|e| format!("{BEFORE}: {e}"))?;
    let mut failed = None;
    for (key, word) in before_lines(&text) {
        match settings::named(key, word).and_then(|pick| settings::choose(key, pick)) {
            Ok(()) => tracing::info!("tune my PC: {key} = {word} again"),
            Err(why) => failed = Some(format!("{key}: {why}")),
        }
    }
    if let Some(why) = failed {
        return Err(why);
    }
    forget(home, BEFORE);
    Ok(())
}

fn forget(home: &Path, name: &str) {
    if let Err(e) = std::fs::remove_file(home.join(name))
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("tune my PC: {name}: {e}");
    }
}

fn keep(home: &Path, card: &Card) {
    if let Err(e) = std::fs::write(home.join(LAST), card.render()) {
        tracing::warn!("tune my PC: {LAST}: {e}");
    }
}

// ---- Taking the result --------------------------------------------------------------------------------------------------------------------

/// What a start of the player's game does about a job that waits.
#[derive(Clone, Debug, PartialEq)]
enum Then {
    /// Nobody asked for anything.
    Nothing,
    /// The run did not come to its end: nothing was changed and nothing is. Why, where the run said so.
    Unchanged(Option<bench::Cut>),
    /// It was cut off while the settings were put on: they are put back.
    PutBack,
    Apply(Found),
}

/// `job`: the text of [`JOB`]; `results`: what the run left in its copy.
fn then(job: Option<&str>, results: Option<&str>) -> Then {
    match job.map(str::trim) {
        None => Then::Nothing,
        Some(APPLIES) => Then::PutBack,
        Some(_) => match (results.and_then(bench::cut), results.and_then(Found::parse)) {
            (None, Some(found)) => Then::Apply(found),
            (cut, _) => Then::Unchanged(cut),
        },
    }
}

/// In the player's game, once: takes a result that waits. What to say, and the result if there is one.
fn take(home: &Path, results: Option<&str>, pc: impl FnOnce() -> String) -> Option<(String, Option<Card>)> {
    let job = std::fs::read_to_string(home.join(JOB)).ok();
    match then(job.as_deref(), results) {
        Then::Nothing => None,
        Then::Unchanged(cut) => {
            forget(home, JOB);
            let note = match cut {
                Some(bench::Cut::Stopped(why)) => format!("{} ({why})", tr("menu.f10.tune.cut")),
                _ => tr("menu.f10.tune.cut").to_owned(),
            };
            Some((note, None))
        }
        Then::PutBack => Some(match put_back(home) {
            // (The file goes once they are back: a start that is cut off here too does it again.)
            Ok(()) => {
                forget(home, JOB);
                (tr("menu.f10.tune.cut").to_owned(), None)
            }
            Err(why) => (fmt("menu.f10.tune.not_saved", &[&why]), None),
        }),
        Then::Apply(found) => {
            let planned = plan(&found.sets);
            // (A set that does not reach the goal is the player's to take or to leave: nothing is put on before they say so. Where nothing changes,
            // what an older run changed can still be put back.)
            let kind = match (planned.is_empty(), found.reached) {
                (true, _) if home.join(BEFORE).is_file() => Kind::Restore,
                (true, _) => Kind::Plain,
                (false, true) => Kind::Restore,
                (false, false) => Kind::Offer,
            };
            if !planned.is_empty()
                && found.reached
                && let Err(why) = put_on(home, &planned)
            {
                return Some((fmt("menu.f10.tune.not_saved", &[&why]), None));
            }
            let changes = planned.into_iter().map(|p| [p.key, p.was, p.is]).collect();
            let card = Card { text: results.unwrap_or_default().trim_end().to_owned(), found, kind, changes, pc: pc() };
            keep(home, &card);
            forget(home, JOB);
            Some((verdict(&card.found, kind == Kind::Offer), Some(card)))
        }
    }
}

/// The graphics card as Windows names it and the size of the game's picture.
fn pc() -> String {
    let size = crate::panels::PICTURE.load(std::sync::atomic::Ordering::Relaxed);
    crate::render::card_name().map_or_else(String::new, |card| format!("{card}, {}x{}", size >> 32, size as u32))
}

/// Shows how far the run is: the player stands in the city for minutes, and nothing else tells that something happens.
pub(crate) fn goes_on(told: &tune::Told) {
    crate::panels::notice(tr("menu.f10.tune.tab"), says(told));
}

fn says(told: &tune::Told) -> String {
    let named = |(key, value): (&str, &str)| {
        let def = larp_game::settings::SETTINGS.iter().find(|def| def.key == key)?;
        Some(format!("{}: {value}", label(def)))
    };
    let what = match told.tries.and_then(named) {
        Some(what) => what,
        None if told.checks => tr("menu.f10.tune.round.check").to_owned(),
        None => tr("menu.f10.tune.round.now").to_owned(),
    };
    fmt("menu.f10.tune.progress", &[&told.nth, &told.of, &what])
}

// ---- The page -----------------------------------------------------------------------------------------------------------------------------

#[derive(Default)]
pub(super) struct TunePage {
    /// What the player chose themselves may be lowered too.
    hand: bool,
    /// The screen's rate and the last result, once the page was looked at; and whether that result is shown.
    hz: Option<u32>,
    last: Option<Option<Card>>,
    shows: bool,
    /// Whether it was looked for a result that waits; and in the run itself, whether the player heard of it and ended it.
    taken: bool,
    told: bool,
    ended: bool,
}

/// What a row does, or what it says.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    Goal(u32),
    Hand,
    Last,
    Restore,
    Offer,
    Goals,
    /// A label, its value in short, and all there is to say of it.
    Says(String, String, String),
}

impl TunePage {
    /// The next look at the page sees the screen and the disk anew.
    pub(super) fn closes(&mut self) {
        (self.hz, self.last, self.shows) = (None, None, false);
    }

    fn card(&mut self) -> Option<&Card> {
        let read = || Card::parse(&std::fs::read_to_string(settings::home()?.join(LAST)).ok()?);
        self.last.get_or_insert_with(read).as_ref()
    }

    fn lines(&mut self) -> Vec<Line> {
        if is_off() {
            let why = tr("menu.f10.tune.off").to_owned();
            return vec![Line::Says(tr("menu.f10.tune.tab").to_owned(), why.clone(), why)];
        }
        let shows = self.shows;
        let found = match self.card() {
            Some(card) if shows => return lines_of(card),
            Some(card) => vec![Some(Line::Last), (card.kind == Kind::Restore).then_some(Line::Restore)],
            None => Vec::new(),
        };
        let hz = *self.hz.get_or_insert_with(screen_rate);
        goals(hz).into_iter().map(Line::Goal).chain([Line::Hand]).chain(found.into_iter().flatten()).collect()
    }
}

/// The result: what can be done about it, then what it is. Nothing of the player's is in it but the settings' names and values.
fn lines_of(card: &Card) -> Vec<Line> {
    let found = &card.found;
    let offered = card.kind == Kind::Offer;
    let mut lines = match card.kind {
        Kind::Plain => Vec::new(),
        Kind::Restore => vec![Line::Restore],
        Kind::Offer => vec![Line::Offer],
    };
    lines.push(Line::Goals);
    let mut says = |label: &str, value: String, about: String| lines.push(Line::Says(label.to_owned(), value, about));
    let goal = fmt("menu.f10.tune.goal_value", &[&found.goal, &tune::low_of(found.goal)]);
    says(tr("menu.f10.tune.goal.label"), format!("{} fps", found.goal), goal);
    let verdict = verdict(found, offered);
    says(tr("menu.f10.tune.result.label"), verdict.clone(), if found.unsteady { tr("menu.f10.tune.unsteady").to_owned() } else { verdict });
    let [short, all] = numbers(&found.before);
    says(tr("menu.f10.tune.before"), short, all);
    let [short, all] = numbers(&found.after);
    says(tr(if offered { "menu.f10.tune.nearest" } else { "menu.f10.tune.after" }), short, all);
    let limit = found.limit.map(|limit| match limit {
        Limit::Card => ["menu.f10.tune.limit.card", "menu.f10.tune.limit.card"],
        Limit::Processor => ["menu.f10.tune.limit.processor", "menu.f10.tune.result.processor"],
    });
    if let Some([value, about]) = limit {
        says(tr("menu.f10.tune.limit.label"), tr(value).to_owned(), tr(about).to_owned());
    }
    for [key, was, is] in &card.changes {
        let label = larp_game::settings::SETTINGS.iter().find(|def| def.key == key).map_or(key.as_str(), |def| label(def));
        let value = format!("{was} > {is}");
        says(label, value.clone(), value);
    }
    let kept = labels(found.kept.iter().map(String::as_str));
    if !kept.is_empty() {
        says(tr("menu.f10.tune.kept"), kept.clone(), kept);
    }
    if !card.pc.is_empty() {
        says(tr("menu.f10.tune.pc"), card.pc.clone(), card.pc.clone());
    }
    lines
}

/// As much of it as so many columns have room for.
fn cut(text: &str, most: usize) -> String {
    if i18n::display_width(text) <= most {
        return text.to_owned();
    }
    let mut room = most.saturating_sub(3);
    let fits = |c: &char| {
        let wide = i18n::char_width(*c);
        let fits = wide <= room;
        room = room.saturating_sub(wide);
        fits
    };
    format!("{}...", text.chars().take_while(fits).collect::<String>().trim_end())
}

impl Menu {
    #[cfg(test)]
    pub(super) fn tune_rows(&self) -> usize {
        // (What the page has without a screen or a result to ask for.)
        goals(0).len() + 1
    }

    /// At every poll. In the run itself: F10, or Esc or B once the world is there, ends it, and what the player holds does nothing else. In the player's
    /// game: takes a result that waits, once the world is there (before that the title's first pages want the keys, and a menu over them would keep the
    /// player from the game). Whether the menu has the input, where that is settled here.
    pub(super) fn tunes(&mut self, held: u32) -> Option<bool> {
        if bench::runs() {
            let pressed = held & !std::mem::replace(&mut self.held, held);
            let world = world_drawn();
            if world && !std::mem::replace(&mut self.tune.told, true) {
                crate::panels::notice(tr("menu.f10.tune.tab"), fmt("menu.f10.tune.safe", &[&tune::minutes()]));
            }
            if ends_it(pressed, world) && !std::mem::replace(&mut self.tune.ended, true) {
                bench::cancel();
            }
            return Some(world);
        }
        if self.tune.taken || !world_drawn() {
            return None;
        }
        let home = settings::home()?;
        self.tune.taken = true;
        let (note, card) = take(&home, bench::results().as_deref(), pc)?;
        crate::panels::notice(tr("menu.f10.tune.tab"), note);
        if let Some(card) = card {
            // (A value that was being chosen on another page is not.)
            self.leave();
            self.shows_result(card);
            (self.open, self.page) = (true, TUNE_PAGE);
            self.show();
        }
        None
    }

    fn shows_result(&mut self, card: Card) {
        (self.tune.shows, self.tune.last) = (true, Some(Some(card)));
        (self.cursor[TUNE_PAGE], self.top[TUNE_PAGE]) = (0, 0);
    }

    pub(super) fn act_on_tune(&mut self, act: u32) {
        let lines = self.tune.lines();
        self.note = None;
        if self.moves(act, lines.len()) {
            return;
        }
        if act & CONFIRM != 0 {
            if let Some(line) = lines.get(self.cursor[TUNE_PAGE]) {
                self.does(line);
            }
        } else if act & BACK != 0 {
            if self.tune.shows { self.does(&Line::Goals) } else { self.close(BACK) }
        }
    }

    /// A click on the `n`th row: the first one gets the cursor, one on the row that has it does what the row does.
    pub(super) fn click_on_tune(&mut self, n: usize, right: bool) {
        if n >= self.tune.lines().len() {
            return;
        }
        self.note = None;
        if n != self.cursor[TUNE_PAGE] {
            self.cursor[TUNE_PAGE] = n;
        } else if !right {
            self.act_on_tune(CONFIRM);
        }
    }

    fn does(&mut self, line: &Line) {
        match line {
            Line::Goal(fps) => {
                self.note = Some(match begin(*fps, self.tune.hand) {
                    Ok(()) => tr("menu.f10.tune.restarting").to_owned(),
                    Err(why) => why,
                });
            }
            Line::Hand => self.tune.hand = !self.tune.hand,
            Line::Last | Line::Goals => {
                self.tune.shows = *line == Line::Last;
                (self.cursor[TUNE_PAGE], self.top[TUNE_PAGE]) = (0, 0);
            }
            Line::Restore | Line::Offer => {
                let Some((home, mut card)) = settings::home().zip(self.tune.card().cloned()) else { return };
                let done = if *line == Line::Restore {
                    put_back(&home).map(|()| (Kind::Plain, "menu.f10.tune.restored"))
                } else {
                    let planned = plan(&card.found.sets);
                    let kind = if planned.is_empty() { Kind::Plain } else { Kind::Restore };
                    let on = if planned.is_empty() { Ok(()) } else { put_on(&home, &planned) };
                    on.map(|()| (kind, "menu.f10.tune.result.nearest"))
                };
                self.note = Some(match done {
                    Ok((kind, note)) => {
                        card.kind = kind;
                        keep(&home, &card);
                        self.shows_result(card);
                        tr(note).to_owned()
                    }
                    Err(why) => fmt("menu.f10.tune.not_saved", &[&why]),
                });
            }
            Line::Says(..) => {}
        }
    }

    pub(super) fn tune_panel(&mut self) -> Panel {
        let lines = self.tune.lines();
        let all = lines.len();
        let at = self.cursor[TUNE_PAGE].min(all.saturating_sub(1));
        self.cursor[TUNE_PAGE] = at;
        self.top[TUNE_PAGE] = self.top[TUNE_PAGE].min(all.saturating_sub(VISIBLE));
        self.scroll();
        let top = self.top[TUNE_PAGE];
        let count = span(WHEN_AT + 6, format!("{}/{all}", at + 1), Tone::Dim);
        let about = span(1, cut(tr("menu.f10.tune.page"), usize::from(WHEN_AT) + 4), Tone::Dim);
        let mut rows = vec![title_bar(TUNE_PAGE), limiter_row(), row(Band::Plain, vec![about, count]), rule()];
        let start = fmt("menu.f10.tune.start", &[&tune::minutes()]);
        let hand = tr(if self.tune.hand { "menu.f10.mods.enabled" } else { "menu.f10.mods.disabled" });
        let press = || tr("menu.f10.mods.press_enter").to_owned();
        for slot in 0..VISIBLE {
            let selected = top + slot == at;
            let Some(line) = lines.get(top + slot) else {
                rows.push(row(Band::Plain, Vec::new()));
                continue;
            };
            let (label, value, tone) = match line {
                Line::Goal(fps) => (goal_name(*fps), start.clone(), Tone::Value),
                Line::Hand => (tr("menu.f10.tune.hand.label").to_owned(), hand.to_owned(), Tone::Value),
                Line::Last => (tr("menu.f10.tune.last").to_owned(), press(), Tone::Value),
                Line::Restore => (tr("menu.f10.tune.restore").to_owned(), press(), Tone::Later),
                Line::Offer => (tr("menu.f10.tune.offer").to_owned(), press(), Tone::Later),
                Line::Goals => (tr("menu.f10.tune.back").to_owned(), press(), Tone::Value),
                Line::Says(label, value, _) => (label.clone(), value.clone(), Tone::Text),
            };
            let label_tone = if selected { Tone::Heading } else { Tone::Text };
            let spans = vec![span(LABEL_AT, cut(&label, LABEL_WIDTH), label_tone), span(VALUE_AT, cut(&value, VALUE_WIDTH), tone)];
            rows.push(row(if selected { Band::Selected } else { Band::Plain }, spans));
        }
        rows.push(rule());

        let shows = self.tune.shows;
        let result = self.tune.card().filter(|_| shows).map(|card| verdict(&card.found, card.kind == Kind::Offer)).unwrap_or_default();
        let (about, effect) = match lines.get(at) {
            Some(Line::Goal(_)) => (tr("menu.f10.tune.about").to_owned(), fmt("menu.f10.tune.safe", &[&tune::minutes()])),
            Some(Line::Hand) => {
                let yours = labels(tune::by_hand(tune::own).into_iter());
                let yours = if yours.is_empty() { String::new() } else { fmt("menu.f10.tune.hand.yours", &[&yours]) };
                (tr("menu.f10.tune.hand.about").to_owned(), yours)
            }
            Some(Line::Says(_, _, about)) => (about.clone(), String::new()),
            _ => (result, String::new()),
        };
        rows.extend(wrapped(&about, ABOUT_ROWS, Tone::Text));
        rows.extend(wrapped(&effect, EFFECT_ROWS, Tone::Later));
        rows.push(row(Band::Plain, vec![span(1, self.note.clone().unwrap_or_default(), Tone::Now)]));
        rows.push(rule());
        let hints = format!("Up/Down move   Left/Right page   A/Enter change   B/Esc close   {} hide", menu_key_name());
        rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
        Panel { columns: COLUMNS, rows, tabs: panel_tabs(), active_tab: TUNE_PAGE }
    }
}

/// Whether the player wants the run to end. (Before the world is there the keys are the title's, but for F10.)
fn ends_it(pressed: u32, world: bool) -> bool {
    pressed & crate::panels::f1::TOGGLE != 0 || world && pressed & BACK != 0
}

/// Starts it: the game begins anew for the run.
fn begin(fps: u32, hand: bool) -> Result<(), String> {
    if !crate::system::saves_settle(Duration::from_secs(5)) {
        return Err(tr("menu.f10.tune.saving").to_owned());
    }
    let home = settings::home().ok_or("the game has no data folder yet")?;
    let with = bench::ready_for_tune(fps, hand)?;
    std::fs::write(home.join(JOB), RUNS).map_err(|e| format!("{JOB}: {e}"))?;
    tracing::info!("tune my PC: for {fps} fps{}", if hand { ", the player's own choices too" } else { "" });
    crate::system::again(with, Vec::new());
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use tequila_overlay::overlay;

    use super::*;

    const WHOLE: &str = "# tune 60\nlimit = card\nnoise = 2.00\nreached = yes\nbefore = 50.00 24.00 30.00 4096 8192\nafter = 62.00 16.00 16.00 3900 8192\nset upscaler_mode = balanced\nset crowd_density = 65%\nkept draw_scale\ntried upscaler_mode = quality: 55.00 taken\n";

    /// A folder with the player's settings in it, which are the program's.
    fn home(name: &str, ini: &str) -> PathBuf {
        let home = std::env::temp_dir().join(format!("tequila-tune-page-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("settings.ini"), ini).unwrap();
        settings::load(home.join("settings.ini"));
        home
    }

    /// What two settings are, as the file has them.
    fn mode_and_crowd() -> [String; 2] {
        let all = settings::shown();
        ["upscaler_mode", "crowd_density"].map(|key| {
            let o = all.iter().find(|o| o.def.key == key).unwrap();
            o.pick.map_or("default", |i| o.def.choices[i].text).to_owned()
        })
    }

    fn page() -> Menu {
        let mut menu = Menu::default();
        (menu.page, menu.open) = (TUNE_PAGE, true);
        menu.tune.hz = Some(144);
        menu
    }

    /// Every row's label and value as the panel has them.
    fn table(menu: &mut Menu) -> Vec<(String, String)> {
        let panel = menu.tune_panel();
        assert_eq!(panel.rows.len(), 4 + VISIBLE + 8);
        let rows = &panel.rows[4..4 + VISIBLE];
        for span in rows.iter().flat_map(|r| &r.spans) {
            assert!(usize::from(span.column) + i18n::display_width(&span.text) <= usize::from(COLUMNS), "{}", span.text);
        }
        rows.iter().filter(|r| !r.spans.is_empty()).map(|r| (r.spans[0].text.clone(), r.spans[1].text.clone())).collect()
    }

    fn named(rows: &[(String, String)], key: &'static str) -> Option<String> {
        rows.iter().find(|(name, _)| *name == cut(tr(key), LABEL_WIDTH)).map(|(_, value)| value.clone())
    }

    fn shown(menu: &mut Menu, what: &str) -> bool {
        menu.tune_panel().rows.iter().flat_map(|r| &r.spans).any(|s| s.text.contains(what))
    }

    #[test]
    fn a_run_that_never_came_back_changes_nothing() {
        assert_eq!(then(None, Some(WHOLE)), Then::Nothing, "nobody asked");
        // A crash, a closed window, the power: the copy has no results, or half of them, or an older benchmark's.
        for results in [None, Some(""), Some(&WHOLE[..60]), Some("# Stable 30: reached\n# picked: 30.0 fps\n")] {
            assert_eq!(then(Some(RUNS), results), Then::Unchanged(None), "{results:?}");
        }
        assert_eq!(then(Some("run\n"), Some(bench::CANCELLED)), Then::Unchanged(Some(bench::Cut::Cancelled)));
        assert_eq!(then(Some(RUNS), Some("# stopped: why\n")), Then::Unchanged(Some(bench::Cut::Stopped("why".into()))));
        // Cut off while the settings were put on: they go back, whatever the results say.
        for results in [None, Some(WHOLE), Some(bench::CANCELLED)] {
            assert_eq!(then(Some(APPLIES), results), Then::PutBack);
        }
        assert!(matches!(then(Some(RUNS), Some(WHOLE)), Then::Apply(found) if found.sets.len() == 2));
    }

    #[test]
    fn what_reaches_the_goal_is_put_on_and_one_row_puts_the_old_back() {
        let _one = settings::alone();
        let home = home("restore", "crowd_density = 100%\nsomebodys_own = 7\n");
        std::fs::write(home.join(JOB), RUNS).unwrap();
        let (note, card) = take(&home, Some(WHOLE), || "A card, 2560x1440".into()).unwrap();
        let card = card.unwrap();
        assert_eq!(note, tr("menu.f10.tune.result.reached"));
        assert_eq!(mode_and_crowd(), ["balanced", "65%"]);
        assert!(!home.join(JOB).exists() && home.join(BEFORE).is_file());
        assert_eq!(take(&home, Some(WHOLE), String::new), None, "once");

        let mut menu = page();
        menu.shows_result(card.clone());
        let rows = table(&mut menu);
        assert!(named(&rows[..1], "menu.f10.tune.restore").is_some(), "first of all: {rows:?}");
        assert!(named(&rows, "menu.f10.tune.before").is_some_and(|value| value.contains("50") && value.contains("42")), "{rows:?}");
        assert!(named(&rows, "menu.f10.tune.after").is_some_and(|value| value.contains("62")), "{rows:?}");
        for value in ["default (quality) > balanced", "100% > 65%", "A card, 2560x1440"] {
            assert!(rows.iter().any(|row| row.1 == value), "{value}: {rows:?}");
        }
        // Another start of the game finds it as it was, and the row beside the goals too.
        let mut later = page();
        assert_eq!(later.tune.card(), Some(&card));
        assert!(named(&table(&mut later), "menu.f10.tune.restore").is_some());

        // A second run that changes nothing leaves the way back open.
        std::fs::write(home.join(JOB), RUNS).unwrap();
        let (_, again) = take(&home, Some(WHOLE), String::new).unwrap();
        assert_eq!(again.map(|card| (card.kind, card.changes.len())), Some((Kind::Restore, 0)));

        // One press: what was the default is that again, not a choice of its value.
        menu.act_on_tune(CONFIRM);
        assert_eq!(mode_and_crowd(), ["default", "100%"]);
        assert!(shown(&mut menu, tr("menu.f10.tune.restored")) && !home.join(BEFORE).exists());
        assert!(named(&table(&mut menu), "menu.f10.tune.restore").is_none());
        let kept = std::fs::read_to_string(home.join("settings.ini")).unwrap();
        assert!(kept.contains("somebodys_own = 7") && kept.contains("crowd_density = 100%"), "{kept}");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn what_misses_the_goal_waits_for_the_players_word() {
        let _one = settings::alone();
        let home = home("offer", "");
        std::fs::write(home.join(JOB), RUNS).unwrap();
        let missed = WHOLE.replace("reached = yes", "reached = no");
        let (note, card) = take(&home, Some(&missed), String::new).unwrap();
        assert_eq!(note, tr("menu.f10.tune.result.offer"));
        assert_eq!(mode_and_crowd(), ["default", "default"]);
        let mut menu = page();
        menu.shows_result(card.unwrap());
        assert!(named(&table(&mut menu), "menu.f10.tune.nearest").is_some());
        menu.act_on_tune(CONFIRM);
        assert_eq!(mode_and_crowd(), ["balanced", "65%"]);
        assert_eq!(menu.tune.card().unwrap().kind, Kind::Restore);
        menu.act_on_tune(CONFIRM);
        assert_eq!(mode_and_crowd(), ["default", "default"]);
        // Back to the goals first, and only then out of the menu.
        menu.act_on_tune(BACK);
        assert!(menu.open && !menu.tune.shows);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn one_that_was_cut_off_half_way_is_put_back() {
        let _one = settings::alone();
        let home = home("half", "upscaler_mode = balanced\ncrowd_density = 75%\n");
        // (The first was changed, the second not yet.)
        std::fs::write(home.join(BEFORE), "upscaler_mode = quality\ncrowd_density = 75%\n\n = x\nhalf\n").unwrap();
        std::fs::write(home.join(JOB), APPLIES).unwrap();
        let (note, card) = take(&home, Some(WHOLE), String::new).unwrap();
        assert_eq!((note.as_str(), card), (tr("menu.f10.tune.cut"), None));
        assert_eq!(mode_and_crowd(), ["quality", "75%"]);
        assert!(!home.join(JOB).exists() && !home.join(BEFORE).exists());
        // Cancelled: nothing is changed, and nothing is left behind.
        std::fs::write(home.join(JOB), RUNS).unwrap();
        assert!(take(&home, Some(bench::CANCELLED), String::new).unwrap().1.is_none());
        assert!(!home.join(JOB).exists() && !home.join(LAST).exists());
        assert_eq!(mode_and_crowd(), ["quality", "75%"]);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn the_result_says_what_was_found() {
        let found = Found::parse(WHOLE).unwrap();
        let card = Card { text: WHOLE.trim_end().into(), found: found.clone(), kind: Kind::Offer, changes: vec![["a".into(), "b".into(), "c".into()]], pc: "x".into() };
        assert_eq!(Card::parse(&card.render()), Some(card));
        assert_eq!(Card::parse(WHOLE), None, "a run's own text is no result that was taken");
        let none = Found { sets: Vec::new(), reached: false, ..found.clone() };
        assert_eq!(verdict(&none, false), fmt("menu.f10.tune.result.nothing", &[&"2.0"]));
        assert_eq!(verdict(&Found { limit: Some(Limit::Processor), ..none.clone() }, false), tr("menu.f10.tune.result.processor"));
        assert_eq!(verdict(&Found { reached: true, ..none }, false), tr("menu.f10.tune.result.already"));
        let missed = Found { reached: false, ..found.clone() };
        assert_ne!(verdict(&missed, true), verdict(&missed, false));
        // Where the frame rate moved by itself, the result says that the numbers are rough.
        let rough = Card { text: String::new(), found: Found { unsteady: true, ..found }, kind: Kind::Plain, changes: Vec::new(), pc: String::new() };
        assert!(lines_of(&rough).iter().any(|line| matches!(line, Line::Says(_, _, about) if about == tr("menu.f10.tune.unsteady"))));
        // Without the card's memory the numbers stand alone.
        let [short, all] = numbers(&Numbers { fps: 59.6, low: 47.4, used: 0, room: 0 });
        assert!(short == all && short.contains("60") && short.contains("47"), "{short}");
    }

    #[test]
    fn the_goals_and_the_time_are_told_before_it_begins() {
        let _one = settings::alone();
        let home = home("goals", "draw_scale = 80%\n");
        assert_eq!([0, 60, 144, 240, 360].map(goals), [vec![60, 40], vec![60, 40], vec![60, 144, 40], vec![60, 240, 40], vec![60, 40]]);
        let mut menu = page();
        let rows = table(&mut menu);
        assert_eq!(rows.len(), 4);
        assert!(rows[1].0.contains("144") && rows[0].1.contains(&tune::minutes().to_string()));
        // What the player chose is named beside the row that lets it change.
        menu.act_on_tune(UP);
        let theirs = labels(["draw_scale"].into_iter());
        assert!(!menu.tune.hand && !theirs.is_empty() && shown(&mut menu, &theirs));
        menu.act_on_tune(CONFIRM);
        assert!(menu.tune.hand);
        menu.act_on_tune(BACK);
        assert!(!menu.open);
        assert!(off(Some("0")) && off(Some(" OFF ")) && !off(None) && !off(Some("1")));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn keys_and_pads_end_the_run_and_the_player_reads_how_far_it_is() {
        let toggle = crate::panels::f1::TOGGLE;
        assert!(ends_it(toggle, false) && ends_it(toggle, true) && ends_it(BACK, true));
        assert!(!ends_it(BACK, false) && !ends_it(UP, true) && !ends_it(0, true));
        let told = |tries, checks| says(&tune::Told { nth: 3, of: 10, tries, checks });
        assert!(told(Some(("draw_scale", "80%")), false).contains("80%"));
        assert!(told(None, true).contains(tr("menu.f10.tune.round.check")) && told(None, false).contains(tr("menu.f10.tune.round.now")));
    }

    #[test]
    fn the_glass_menu_takes_the_result() {
        let _one = settings::alone();
        let mut menu = page();
        let found = Found::parse(WHOLE).unwrap();
        let changes = vec![["upscaler_mode".into(), "default (quality)".into(), "balanced".into()]];
        menu.shows_result(Card { text: WHOLE.into(), found, kind: Kind::Restore, changes, pc: "A graphics card, 2560x1440".into() });
        overlay::show(menu.tune_panel());
        let output = [1600, 900];
        let laid = overlay::lay(output);
        overlay::hide();
        assert!(!laid.is_empty());
        if let Some(to) = std::env::var_os("LARP_TEST_PICTURES") {
            let mut all = crate::panels::Pane { at: [0, 0], size: output, texels: vec![0; (output[0] * output[1]) as usize] };
            for l in &laid {
                for (row, line) in l.image.texels.chunks(l.image.size[0] as usize).enumerate() {
                    let at = (l.at[1] as usize + row) * output[0] as usize + l.at[0] as usize;
                    all.texels[at..at + line.len()].copy_from_slice(line);
                }
            }
            crate::panels::f1::tests::png(&Path::new(&to).join("f10-tune-result.png"), output, &all);
        }
    }

    /// What the page says above and below fits into its two rows, and the labels into their column, in every language that is not cut on purpose.
    #[test]
    fn every_text_has_room() {
        let _one = settings::alone();
        for key in ["about", "safe", "hand.about", "unsteady", "result.offer", "result.nothing", "result.processor", "cut", "off"] {
            let key = format!("menu.f10.tune.{key}");
            let text = i18n::format(&key, &[&"10.5"]);
            assert_ne!(text, key);
            assert_eq!(wrapped(&text, 2, Tone::Text).iter().map(|r| r.spans[0].text.as_str()).collect::<Vec<_>>().join(" ").trim(), text, "{key}");
        }
    }

    #[test]
    fn a_long_text_ends_where_its_column_does() {
        assert_eq!((cut("short", 5), cut("longer text", 9)), ("short".into(), "longer...".into()));
        let wide = cut("画面画面画面画面", 9);
        assert_eq!(wide, "画面画...");
        assert!(i18n::display_width(&wide) <= 9);
    }
}
