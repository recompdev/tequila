//! The fixes and their switches, the rows of `script-fix-rows.toml`, and what one does to a script's code.
//! From EngineHook (`script_fixes/rows.rs` and `enginehook-settings/src/fixes.rs`, GPL-3.0-or-later).
use std::ops::Range;
use std::sync::atomic::AtomicBool;

use super::table::{self, Keys};

/// Every fix, also those [`Fix::at_first`] leaves out.
pub(super) const EVERY: &str = "LARP_PC_SCRIPT_FIXES_ALL";

/// One fix: its name in the table, its own switch, and whether it is on without one.
#[derive(Debug, PartialEq)]
pub(super) struct Fix {
    pub(super) name: &'static str,
    pub(super) switch: &'static str,
    pub(super) at_first: bool,
}

const fn fix(name: &'static str, switch: &'static str, at_first: bool) -> Fix {
    Fix { name, switch, at_first }
}

/// On are the plain mistakes. The others may be what the game means to do, or have a price, which is said with each.
#[rustfmt::skip]
pub(super) static FIXES: [Fix; 18] = [
    // Stunt jumps no longer stay off after one mission when its car is left at the wrong moment.
    fix("fix_stunt_jumps", "LARP_PC_SCRIPT_FIX_STUNT_JUMPS", true),
    // Spoken lines that never came are heard, and a few no longer repeat without end.
    fix("fix_lost_lines", "LARP_PC_SCRIPT_FIX_LOST_LINES", true),
    // In missions, orders meant for one person, car or lift no longer go to another.
    fix("fix_mission_mixups", "LARP_PC_SCRIPT_FIX_MISSION_MIXUPS", true),
    // The twin-stick arcade shooter also aims and fires straight up and down.
    fix("fix_minigame_controls", "LARP_PC_SCRIPT_FIX_MINIGAME_CONTROLS", true),
    // Random picks of a line, a place or a move also give the last one of their list.
    fix("fix_full_picks", "LARP_PC_SCRIPT_FIX_FULL_PICKS", true),
    // Trains run again after one mission, and a partner who is called comes.
    fix("fix_stuck_moments", "LARP_PC_SCRIPT_FIX_STUCK_MOMENTS", true),

    // Going to sleep shows its other scene, the one with the alarm, half the time. (May be meant so.)
    fix("fix_sleep_scene", "LARP_PC_SCRIPT_FIX_SLEEP_SCENE", false),
    // Meditation takes both triggers at nine tenths, not only fully pressed. (May be meant so.)
    fix("fix_soft_triggers", "LARP_PC_SCRIPT_FIX_SOFT_TRIGGERS", false),
    // One more hideout has its general remark half the time. (The usual reminder can then follow right behind it.)
    fix("fix_hideout_remark", "LARP_PC_SCRIPT_FIX_HIDEOUT_REMARK", false),
    // In one mission the middle lift waits with the companion left in it, not the one beside it. (It may stay open and stop the mission.)
    fix("fix_middle_lift", "LARP_PC_SCRIPT_FIX_MIDDLE_LIFT", false),
    // A third mood in story talks also when the two leads are not on good terms. (Looks meant so.)
    fix("fix_third_mood", "LARP_PC_SCRIPT_FIX_THIRD_MOOD", false),
    // A water level chosen at random can also be the normal one. (May be meant so.)
    fix("fix_water_level", "LARP_PC_SCRIPT_FIX_WATER_LEVEL", false),
    // The safehouse's old furniture goes at once when it is moved. (Another set, which the map may hold, would stay.)
    fix("fix_moved_furniture", "LARP_PC_SCRIPT_FIX_MOVED_FURNITURE", false),
    // The television goes on as soon as a call ends. (The game does so when the phone closes.)
    fix("fix_tv_call", "LARP_PC_SCRIPT_FIX_TV_CALL", false),
    // After eight missions the wanted level stops at five stars again, not at six. (May be meant so.)
    fix("fix_wanted_limit", "LARP_PC_SCRIPT_FIX_WANTED_LIMIT", false),
    // At six hideouts the talk starts half the time, where it never does. (May be meant so.)
    fix("fix_hideout_talks", "LARP_PC_SCRIPT_FIX_HIDEOUT_TALKS", false),
    // In one encounter the player is set against the second group too, not twice against the first. (May be meant so.)
    fix("fix_second_group", "LARP_PC_SCRIPT_FIX_SECOND_GROUP", false),
    // In one encounter with cars the second and third person end by their own dispute, not by the first one's. (May be meant so.)
    fix("fix_own_dispute", "LARP_PC_SCRIPT_FIX_OWN_DISPUTE", false),
];

impl Fix {
    /// Its own switch is heard first, then [`EVERY`]. `said` gives what a switch is set to.
    pub(super) fn wanted(&self, said: impl Fn(&str) -> Option<bool>) -> bool {
        said(self.switch).unwrap_or_else(|| self.at_first || said(EVERY) == Some(true))
    }
}

/// New bytes at a place of the script's code.
#[derive(Debug)]
struct Edit {
    at: usize,
    from: Vec<u8>,
    to: Vec<u8>,
}

impl Edit {
    fn range(&self) -> Range<usize> {
        self.at..self.at + self.to.len()
    }
}

/// What a fix changes in one function of one script.
#[derive(Debug)]
pub(super) struct Row {
    pub(super) fix: &'static Fix,
    /// The hash of the script's name.
    pub(super) script: u32,
    /// How long all of its code is.
    pub(super) code: usize,
    function: Range<usize>,
    digest: blake3::Hash,
    edits: Vec<Edit>,
    /// The log has what came of it. (A script is loaded many times.)
    pub(super) told: AtomicBool,
}

fn row(mut keys: Keys) -> Result<Row, String> {
    let name = keys.text("fix")?;
    let fix = FIXES.iter().find(|fix| fix.name == name).ok_or_else(|| format!("{name} is no fix"))?;
    let (script, code) = (keys.number("script")?, keys.number("code_len")?);
    let (start, len) = (keys.number::<usize>("function")?, keys.number::<usize>("function_len")?);
    let function = start..start.checked_add(len).filter(|end| *end <= code).ok_or("a function past the code")?;
    let digest = blake3::Hash::from_hex(keys.text("blake3")?).map_err(|e| e.to_string())?;
    let mut edits = Vec::new();
    for mut keys in keys.tables("edits")? {
        let edit = Edit { at: keys.number("at")?, from: keys.bytes("from")?, to: keys.bytes("to")? };
        keys.end()?;
        let inside = edit.at >= function.start && edit.at.checked_add(edit.to.len()).is_some_and(|end| end <= function.end);
        if !inside || edit.to.is_empty() || edit.from.len() != edit.to.len() || edit.from == edit.to {
            return Err(format!("a wrong change at {:#x}", edit.at));
        }
        edits.push(edit);
    }
    keys.end()?;
    if edits.is_empty() {
        return Err("no change".into());
    }
    Ok(Row { fix, script, code, function, digest, edits, told: AtomicBool::new(false) })
}

/// Every row of `text`, sorted by script. No two changes of a script meet, so the fixes do not depend on each other.
pub(super) fn parse(text: &str) -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    for (heading, keys) in table::parse(text)? {
        match heading {
            "" => keys.end()?,
            "[[row]]" => {
                let number = rows.len() + 1;
                rows.push(row(keys).map_err(|e| format!("row {number}: {e}"))?);
            }
            _ => return Err(format!("{heading} is not known here")),
        }
    }
    rows.sort_by_key(|row| row.script);
    let mut edits: Vec<_> = rows.iter().flat_map(|row| row.edits.iter().map(|edit| (row.script, edit.range()))).collect();
    edits.sort_by_key(|(script, range)| (*script, range.start));
    match edits.windows(2).find(|two| two[0].0 == two[1].0 && two[0].1.end > two[1].1.start) {
        Some(two) => Err(format!("two changes of script {:#010x} meet at {:#x}", two[0].0, two[1].1.start)),
        None => Ok(rows),
    }
}

/// The rows of `script`, of `rows` as [`parse`] sorts them.
pub(super) fn of(rows: &[Row], script: u32) -> &[Row] {
    let start = rows.partition_point(|row| row.script < script);
    let end = rows.partition_point(|row| row.script <= script);
    &rows[start..end]
}

impl Row {
    /// Whether `code` is the script this was written for: its length, all of the function that changes, and the bytes that go.
    fn fits(&self, code: &[u8]) -> bool {
        code.len() == self.code
            && code.get(self.function.clone()).is_some_and(|function| blake3::hash(function) == self.digest)
            && self.edits.iter().all(|edit| code.get(edit.range()) == Some(&edit.from[..]))
    }
}

/// Writes `rows`, all of one script, into its `code`, and tells of each whether it went in. All are compared with the code as the game loaded it,
/// before the first is written, for two may change one function. One that does not fit writes nothing.
pub(super) fn apply(rows: &[Row], code: &mut [u8], mut told: impl FnMut(&Row, bool)) {
    let fit: Vec<bool> = rows.iter().map(|row| row.fits(code)).collect();
    for (row, fits) in rows.iter().zip(fit) {
        if fits {
            for edit in &row.edits {
                if let Some(place) = code.get_mut(edit.range()) {
                    place.copy_from_slice(&edit.to);
                }
            }
        }
        told(row, fits);
    }
}
