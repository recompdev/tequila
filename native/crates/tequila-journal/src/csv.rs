//! A kind's records as a table for a spreadsheet: one line each, its columns named with their units.
use std::fmt::Write as _;

use crate::file::Journal;

/// None: the file knows no such kind.
pub fn of(journal: &Journal, name: &str) -> Option<String> {
    let kind = journal.kinds.iter().position(|k| k.name.eq_ignore_ascii_case(name))?;
    let mut text = String::from("seconds,frame");
    for (name, unit, _) in &journal.kinds[kind].fields {
        let _ = write!(text, ",{name} ({unit})");
    }
    text.push('\n');
    for r in journal.records.iter().filter(|r| r.kind == kind) {
        let _ = write!(text, "{:.6},{}", r.time as f64 / 1e9, r.frame);
        for at in 0..r.words.len() {
            text.push(',');
            // (What nobody knew stays empty.)
            if let Some(n) = journal.number(r, at) {
                let _ = write!(text, "{n}");
            }
        }
        text.push('\n');
    }
    Some(text)
}
