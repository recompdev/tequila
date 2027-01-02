//! The journal of a session, which the native engine writes if it is asked to (`native/crates/tequila-journal`): what is chosen for it in the Debug tab.
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Levels there is something for: none, totals and long frames, each frame and where the threads stood in long ones, single things (trees, objects, shadows, textures, buffers),
/// what each part of a frame costs the card.
pub const LEVELS: &[u8] = &[0, 1, 2, 3, 4, 5];
/// How often what stands at a moment is written, in the words `TEQUILA_JOURNAL_EVERY` takes.
pub const EVERY: [&str; 4] = ["frame", "10", "1s", "5s"];
/// What it can be about. (What every journal has is not asked for.)
pub const AREAS: [&str; 8] = ["picture", "vram", "card", "processor", "ram", "ssd", "shaders", "world"];

/// The seconds of draws kept in RAM, which a press of Insert saves too (0: none).
pub const BEFORE: [u32; 4] = [0, 5, 10, 20];
/// The whole frames written down after a press of Insert in the Lab.
pub const FRAMES: [u32; 4] = [2, 10, 30, 60];

/// What the variables are called: the launcher sets them itself, and not at all while there is to be no journal.
pub const VARIABLES: [&str; 3] = ["TEQUILA_JOURNAL", "TEQUILA_JOURNAL_EVERY", "TEQUILA_JOURNAL_AREAS"];
/// Those for a press of Insert, set only at the levels that have it. They yield to the Debug tab, where any number can be given.
pub const AT_A_PRESS: [&str; 3] = ["TEQUILA_JOURNAL_BEFORE", "TEQUILA_JOURNAL_FRAMES", "TEQUILA_JOURNAL_TAKE"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Journal {
    pub level: u8,
    pub every: String,
    /// The areas switched off, so that a new one is on.
    pub without: Vec<String>,
    pub before: u32,
    pub frames: u32,
    /// Whether the largest buffer nobody was seen to use loses its memory for a moment after a press.
    pub take: bool,
}

impl Default for Journal {
    fn default() -> Self {
        Journal { level: 0, every: "1s".into(), without: Vec::new(), before: 10, frames: 30, take: false }
    }
}

impl Journal {
    /// Without what this launcher does not know: a file may be from another version.
    pub fn tidy(&mut self) {
        if !LEVELS.contains(&self.level) {
            self.level = LEVELS.iter().copied().filter(|&level| level < self.level).max().unwrap_or(0);
        }
        if !EVERY.contains(&self.every.as_str()) {
            self.every = Journal::default().every;
        }
        if !BEFORE.contains(&self.before) {
            self.before = Journal::default().before;
        }
        if !FRAMES.contains(&self.frames) {
            self.frames = Journal::default().frames;
        }
        self.without.retain(|area| AREAS.contains(&area.as_str()));
        self.without.sort_unstable();
        self.without.dedup();
    }

    /// The game's variables for it.
    pub fn variables(&self) -> Vec<(&'static str, String)> {
        let mut known = self.clone();
        known.tidy();
        if known.level == 0 {
            return Vec::new();
        }
        let areas: Vec<_> = AREAS.into_iter().filter(|area| !known.without.iter().any(|off| off == area)).collect();
        // (With none of them there still is what every journal has.)
        let areas = if areas.is_empty() { "always".into() } else { areas.join(",") };
        VARIABLES.into_iter().zip([known.level.to_string(), known.every, areas]).collect()
    }

    /// Gives the game its variables. (Those for a press of Insert only where the Debug tab says nothing else.)
    pub fn sets(&self, child: &mut std::process::Command, debug: &[(String, String)]) {
        child.envs(self.variables());
        child.envs(self.at_a_press().into_iter().filter(|(name, _)| crate::debug_vars::given(debug, name).is_none()));
    }

    /// The game's variables for a press of Insert.
    fn at_a_press(&self) -> Vec<(&'static str, String)> {
        let mut known = self.clone();
        known.tidy();
        let values = [
            (known.level >= 4).then(|| known.before.to_string()),
            (known.level == 5).then(|| known.frames.to_string()),
            (known.level == 5 && known.take).then(|| "1".into()),
        ];
        AT_A_PRESS.into_iter().zip(values).filter_map(|(name, value)| Some((name, value?))).collect()
    }
}

/// Where the engine puts them, made if there is none yet.
pub fn folder(data_dir: &Path) -> Result<PathBuf> {
    let folder = data_dir.join("7952987A").join("journal");
    fs::create_dir_all(&folder).context("Creating the journals' folder")?;
    Ok(folder)
}

/// What the journals take on the disk, with their summaries and pictures.
pub fn size(data_dir: &Path) -> u64 {
    let ours = |entry: &fs::DirEntry| entry.file_name().to_string_lossy().starts_with("journal-");
    let Ok(all) = fs::read_dir(data_dir.join("7952987A").join("journal")) else { return 0 };
    all.flatten().filter(ours).filter_map(|entry| entry.metadata().ok()).filter(fs::Metadata::is_file).map(|m| m.len()).sum()
}

/// A larger one is not read for a report: only the summary the engine wrote goes with it.
const MOST_READ: u64 = 64 << 20;

/// What a report takes of a journal.
#[derive(Default)]
pub struct ForReport {
    pub level: Option<u8>,
    pub size: u64,
    /// The summary in plain words.
    pub summary: Option<String>,
    pub whole: Option<Vec<u8>>,
    /// Why the journal itself is not there.
    pub left_out: Option<&'static str>,
}

/// The journal in `folder` that was last written while `holds`, for a report: its summary, made now if the game ended before it could, and the journal itself
/// if it is no larger than `room` and nothing in it `names` the player. (Its pictures never go into a report.)
pub fn for_report(folder: &Path, holds: impl Fn(u64) -> bool, room: u64, names: impl Fn(&str) -> bool) -> Option<ForReport> {
    let written = |path: &Path| Some(path.metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs());
    let journals = fs::read_dir(folder).ok()?.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|e| e == "tqj"));
    let (_, path) = journals.filter_map(|path| Some((written(&path)?, path))).filter(|(time, _)| holds(*time)).max()?;
    let mut taken = ForReport { size: path.metadata().ok()?.len(), ..ForReport::default() };
    taken.summary = fs::read_to_string(path.with_extension("txt")).ok().map(|text| text.trim_start_matches('\u{feff}').to_owned());
    if taken.size > MOST_READ {
        taken.left_out = Some("too large");
        return Some(taken);
    }
    let bytes = fs::read(&path).ok()?;
    let Ok(read) = tequila_journal::file::Journal::read(&bytes[..]) else {
        taken.left_out = Some("cannot be read");
        return Some(taken);
    };
    taken.level = Some(read.head.level);
    if taken.summary.is_none() {
        taken.summary = Some(tequila_journal::summary::of(&read));
    }
    let mut said = read.head.facts.iter().map(|(_, said)| said).chain(read.later.iter().map(|(_, _, said)| said));
    if said.any(|said| names(said)) {
        taken.left_out = Some("names the player");
    } else if taken.size > room {
        taken.left_out = Some("too large");
    } else {
        taken.whole = Some(bytes);
    }
    Some(taken)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_asked_for_unless_a_level_is_chosen() {
        let mut journal: Journal = serde_json::from_str("{}").unwrap();
        assert_eq!((journal.clone(), journal.variables()), (Journal::default(), Vec::new()));
        journal.level = 1;
        assert_eq!(journal.variables(), [("TEQUILA_JOURNAL", "1".into()), ("TEQUILA_JOURNAL_EVERY", "1s".into()), ("TEQUILA_JOURNAL_AREAS", AREAS.join(","))]);
        journal.without = AREAS.iter().filter(|area| **area != "vram").map(|area| area.to_string()).collect();
        assert_eq!(journal.variables()[2].1, "vram");
        journal.without.push("vram".into());
        assert_eq!(journal.variables()[2].1, "always");
    }

    #[test]
    fn a_press_has_its_variables_only_at_the_levels_that_use_them() {
        // (As a file from before there were these choices.)
        let mut journal: Journal = serde_json::from_str(r#"{"level":3,"every":"5s","without":["ssd"]}"#).unwrap();
        assert_eq!((journal.before, journal.frames, journal.take), (10, 30, false));
        journal.take = true;
        assert_eq!(journal.at_a_press(), []);
        journal.level = 4;
        assert_eq!(journal.at_a_press(), [("TEQUILA_JOURNAL_BEFORE", "10".into())]);
        journal.level = 5;
        journal.before = 0;
        assert_eq!(journal.at_a_press(), [("TEQUILA_JOURNAL_BEFORE", "0".into()), ("TEQUILA_JOURNAL_FRAMES", "30".into()), ("TEQUILA_JOURNAL_TAKE", "1".into())]);
        journal.take = false;
        assert_eq!(journal.at_a_press().len(), 2);
        assert_eq!(serde_json::from_value::<Journal>(serde_json::to_value(&journal).unwrap()).unwrap(), journal);
    }

    #[test]
    fn what_another_version_wrote_is_brought_to_what_there_is() {
        let mut journal = Journal { level: 200, every: "hour".into(), without: ["vram", "sound", "vram"].map(String::from).to_vec(), before: 7, frames: 1000, take: true };
        journal.tidy();
        assert_eq!(journal, Journal { level: *LEVELS.last().unwrap(), every: "1s".into(), without: vec!["vram".into()], before: 10, frames: 30, take: true });
    }

    /// The engine's own list, and what the page shows.
    #[test]
    fn every_area_of_the_journal_can_be_chosen() {
        let table = include_str!("../../../native/crates/tequila-journal/src/areas.rs");
        let table = table.split("areas! {").nth(1).unwrap().split("\n}").next().unwrap();
        let known: Vec<_> = table.lines().filter_map(|line| line.trim().strip_suffix("\",")?.rsplit('"').next()).collect();
        assert_eq!(known, [&["always"][..], &AREAS].concat());
        let page = include_str!("../../src/journal-tab.ts");
        for word in AREAS.iter().chain(&EVERY) {
            assert!(page.contains(&format!("['{word}', ")), "{word}");
        }
        for level in LEVELS {
            assert!(page.contains(&format!("[{level}, ")), "{level}");
        }
        assert!(page.contains(&format!("const BEFORE = {BEFORE:?}")) && page.contains(&format!("const FRAMES = {FRAMES:?}")));
    }
}
