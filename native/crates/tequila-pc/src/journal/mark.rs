//! The key that marks a moment, for whoever reads the journal: Insert, or what `TEQUILA_JOURNAL_KEY` says (`f1` to `f12`, `insert`, `none`). A mark is a
//! record, and beside the journal a picture of the window as it was right after: whole, for in a half
//! one the noise of shadows and reflections is not what the player saw. On level 4 a burst follows it ([`super::burst`]).
//!
//! Taking the picture holds one frame up (`render::screen` waits until the card is through, to copy it): the summary puts that frame down to the mark.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use tequila_journal::{kinds, note, wants};

use crate::render::{frames, pictures};

const F1: u8 = 0x70;
const INSERT: u8 = 0x2D;
/// Two presses closer than this are one, in milliseconds.
const APART: u64 = 1000;

/// The journal's file, by which the pictures are named, and when it began.
static JOURNAL: OnceLock<(PathBuf, Instant)> = OnceLock::new();
static MARKS: AtomicU64 = AtomicU64::new(0);
/// When the last one was, in milliseconds since the beginning, and one more. Nought: there was none.
static LAST: AtomicU64 = AtomicU64::new(0);

pub(super) fn begins(journal: &Path) {
    let _ = JOURNAL.set((journal.to_owned(), Instant::now()));
}

/// Windows' number for what the variable says; none: no key marks anything.
fn key(said: Option<&str>) -> Option<u8> {
    let said = said.map(|said| said.trim().to_ascii_lowercase()).filter(|said| !said.is_empty());
    match said.as_deref() {
        None | Some("insert" | "ins") => Some(INSERT),
        Some(said) => said.strip_prefix('f')?.parse().ok().filter(|n| (1..=12).contains(n)).map(|n: u8| F1 - 1 + n),
    }
}

/// Whether this key is the one, while there is a journal. (Else it stays everybody else's.)
pub(crate) fn is_key(vk: usize) -> bool {
    static KEY: LazyLock<Option<u8>> = LazyLock::new(|| key(std::env::var("TEQUILA_JOURNAL_KEY").ok().as_deref()));
    wants::<kinds::Mark>() && KEY.is_some_and(|key| usize::from(key) == vk)
}

/// Whether a press at `now` is one of its own, after the one at `last` (both as in [`LAST`]).
fn is_new(last: u64, now: u64) -> bool {
    last == 0 || now.saturating_sub(last) >= APART
}

/// The key went down. On the window's thread, which nothing here holds up.
pub(crate) fn pressed() {
    let Some((journal, began)) = JOURNAL.get() else { return };
    let now = began.elapsed().as_millis() as u64 + 1;
    if !is_new(LAST.load(Relaxed), now) {
        return;
    }
    LAST.store(now, Relaxed);
    let mark = MARKS.fetch_add(1, Relaxed) + 1;
    // (The record first: should the picture go wrong, the file has the moment.)
    note!(Mark { mark, pictured: 1 });
    super::kept::pressed(mark, journal);
    pictures::keep(&picture(journal, mark), frames::so_far() + 1, false);
    // (What follows a mark takes the card for itself: a second one meanwhile has its picture and the seconds before it, and no more.)
    if super::stages::busy() {
        crate::panels::brief(&format!("Marked ({mark}), but the one before is not done"));
    } else {
        super::burst::asked(mark);
        crate::panels::brief(&format!("Marked ({mark})"));
    }
}

/// The journal's file, if there is one.
pub(super) fn journal() -> Option<&'static Path> {
    JOURNAL.get().map(|(journal, _)| &**journal)
}

/// So many whole frames are written down after a mark, if nothing is said, and the most.
const FRAMES: usize = 30;
const MOST: usize = 300;

/// How many, by what `TEQUILA_JOURNAL_FRAMES` says: no fewer than the two with their pictures.
fn whole(said: Option<&str>) -> usize {
    said.and_then(|said| said.trim().parse().ok()).unwrap_or(FRAMES).clamp(2, MOST)
}

/// In the lab frames behind a mark are written down whole: two with all pictures they are made of ([`crate::render::contact_sheet`]), for what differs between
/// the two, while the camera stands still, flickers; and then one after the other as lists alone.
pub(super) fn sheets(mark: u64) {
    let Some(journal) = journal() else { return };
    for which in ["a", "b"] {
        sheet(journal.with_extension(format!("mark-{mark}{which}")));
    }
    for n in 3..=whole(std::env::var("TEQUILA_JOURNAL_FRAMES").ok().as_deref()) {
        crate::render::lists::ask(&journal.with_extension(format!("mark-{mark}f{n:03}")));
    }
}

/// The sheets that are asked for: the last file each is to have, and since when. (One that fails never has it: after a minute nobody waits any more.)
static SHEETS: Mutex<Vec<(PathBuf, Instant)>> = Mutex::new(Vec::new());
const LONGEST: Duration = Duration::from_secs(60);

fn sheet(path: PathBuf) {
    crate::render::contact_sheet(&path);
    let mut last = path.file_name().unwrap_or_default().to_owned();
    last.push("-targets.txt");
    SHEETS.lock().unwrap_or_else(PoisonError::into_inner).push((path.with_file_name(last), Instant::now()));
}

/// Whether sheets or lists are still on their way to their files.
pub(super) fn sheets_open() -> bool {
    let mut sheets = SHEETS.lock().unwrap_or_else(PoisonError::into_inner);
    sheets.retain(|(last, since)| since.elapsed() < LONGEST && !last.exists());
    !sheets.is_empty() || crate::render::lists::open() != 0
}

/// The same for a frame without the memory of a buffer ([`super::take`]), and a picture of the window.
pub(super) fn without(mark: u64) {
    let Some(journal) = journal() else { return };
    sheet(journal.with_extension(format!("mark-{mark}c")));
    pictures::keep(&journal.with_extension(format!("mark-{mark}c.png")), frames::so_far() + 1, false);
}

fn picture(journal: &Path, mark: u64) -> PathBuf {
    journal.with_extension(format!("mark-{mark}.png"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_insert_or_one_of_the_row_above() {
        assert_eq!([None, Some(" "), Some("Insert"), Some("f2"), Some("F12")].map(key), [Some(0x2D), Some(0x2D), Some(0x2D), Some(0x71), Some(0x7B)]);
        assert_eq!([Some("none"), Some("f13"), Some("f0"), Some("x")].map(key), [None; 4]);
    }

    #[test]
    fn two_frames_are_written_down_at_least() {
        assert_eq!([None, Some("60"), Some("0"), Some("100000"), Some("many")].map(whole), [30, 60, 2, 300, 30]);
    }

    #[test]
    fn a_key_held_or_hit_twice_is_one_mark() {
        assert_eq!([is_new(0, 1), is_new(1, 900), is_new(1, 1001), is_new(5000, 5001)], [true, false, true, false]);
    }

    #[test]
    fn a_picture_lies_beside_its_journal() {
        assert_eq!(picture(Path::new("j/journal-2026-12-30-200256.tqj"), 2), Path::new("j/journal-2026-12-30-200256.mark-2.png"));
    }
}
