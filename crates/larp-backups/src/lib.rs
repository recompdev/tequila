//! Copies of the player's saves: one as the game begins, if anything in them is new since the last (`LARP_SAVE_BACKUPS=0`: none).
//!
//! `save-backups/<year><month><day>-<hour><minute><second>` beside `saves` has all that `saves` had. The last [`KEPT`] stay. To go back to one, the
//! player puts what is in it in the place of what is in `saves` while the game does not run. Nothing here ever writes into the saves themselves.
//!
//! From LarpSandwich Native by MochaMishu (`hustler-pc/src/system/backups.rs`, GPL-3.0-or-later). Different here: both versions share it, and what
//! copies cut off half-way have left behind goes.
#![cfg(windows)]
use std::collections::BTreeMap;
use std::fs;
use std::io::Result as Io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const KEPT: usize = 10;
/// A copy that is not whole yet has this at its end.
const PART: &str = ".part";

fn wanted(said: Option<&str>) -> bool {
    !said.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// Before the game has its saves, which are in `saves`. Whatever goes wrong, it begins without a copy, and the log says why.
pub fn make(saves: &Path) {
    if !wanted(std::env::var("LARP_SAVE_BACKUPS").ok().as_deref()) {
        return;
    }
    match copy_of(saves, &saves.with_file_name("save-backups"), &now()) {
        Ok(Some(to)) => tracing::info!("saves: a copy of all of them is in {}", to.display()),
        Ok(None) => {}
        Err(e) => tracing::warn!("saves: no copy of them was made: {e}"),
    }
}

/// The time as a name.
fn now() -> String {
    // SAFETY: a plain question.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        t
    };
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// Whether a folder is one of ours: the name [`now`] gives.
fn ours(name: &str) -> bool {
    name.len() == 15 && name.bytes().enumerate().all(|(i, b)| if i == 8 { b == b'-' } else { b.is_ascii_digit() })
}

/// The files under a folder, by their way from there: how long each is, and since when. (What leads elsewhere is left out.)
fn files(root: &Path) -> Io<BTreeMap<PathBuf, (u64, Option<SystemTime>)>> {
    let (mut all, mut folders) = (BTreeMap::new(), vec![PathBuf::new()]);
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(root.join(&folder))? {
            let entry = entry?;
            let (kind, way) = (entry.file_type()?, folder.join(entry.file_name()));
            if kind.is_dir() {
                folders.push(way);
            } else if kind.is_file() {
                let about = entry.metadata()?;
                all.insert(way, (about.len(), about.modified().ok()));
            }
        }
    }
    Ok(all)
}

/// The folders in `into` whose name says that they are ours, by name: the oldest first.
fn folders(into: &Path, named: impl Fn(&str) -> bool) -> Io<Vec<PathBuf>> {
    let mut all = Vec::new();
    for entry in fs::read_dir(into)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() && entry.file_name().to_str().is_some_and(&named) {
            all.push(entry.path());
        }
    }
    all.sort();
    Ok(all)
}

/// The copies there are, the oldest first.
fn copies(into: &Path) -> Io<Vec<PathBuf>> {
    folders(into, ours)
}

/// Where the copy is; `None`: there is nothing to copy, or the last copy has it all.
fn copy_of(saves: &Path, into: &Path, name: &str) -> Io<Option<PathBuf>> {
    if !saves.is_dir() {
        return Ok(None);
    }
    let there = files(saves)?;
    if there.is_empty() {
        return Ok(None);
    }
    fs::create_dir_all(into)?;
    for part in folders(into, |name| name.strip_suffix(PART).is_some_and(ours))? {
        fs::remove_dir_all(part)?;
    }
    if let Some(last) = copies(into)?.last()
        && files(last)? == there
    {
        return Ok(None);
    }
    let (to, part) = (into.join(name), into.join(format!("{name}{PART}")));
    if to.exists() {
        return Ok(None);
    }
    for way in there.keys() {
        let at = part.join(way);
        if let Some(folder) = at.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::copy(saves.join(way), at)?;
    }
    fs::rename(&part, &to)?;
    // (Only now that there is a new one do the oldest go.)
    let all = copies(into)?;
    for old in &all[..all.len().saturating_sub(KEPT)] {
        fs::remove_dir_all(old)?;
    }
    Ok(Some(to))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder for one test: where its saves are, and where the copies go.
    fn place(test: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("larp-backups-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        (root.join("saves"), root.join("save-backups"))
    }

    fn save(saves: &Path, what: &[u8]) {
        fs::create_dir_all(saves.join("slot/v1")).unwrap();
        fs::write(saves.join("slot/v1/0"), what).unwrap();
    }

    #[test]
    fn a_start_with_something_new_copies_all_of_the_saves() {
        let (saves, into) = place("new");
        assert_eq!(copy_of(&saves, &into, "20260101-000000").unwrap(), None, "there are no saves yet");
        save(&saves, b"first");
        let first = copy_of(&saves, &into, "20260101-000001").unwrap().expect("a copy");
        assert_eq!(first, into.join("20260101-000001"));
        assert_eq!(fs::read(first.join("slot/v1/0")).unwrap(), b"first");
        assert_eq!(copy_of(&saves, &into, "20260101-000002").unwrap(), None, "nothing is new");
        save(&saves, b"second");
        let second = copy_of(&saves, &into, "20260101-000003").unwrap().expect("another copy");
        assert_eq!([&first, &second].map(|c| fs::read(c.join("slot/v1/0")).unwrap()), [b"first".to_vec(), b"second".to_vec()]);
        assert_eq!(fs::read(saves.join("slot/v1/0")).unwrap(), b"second", "the saves are as they were");
        fs::remove_dir_all(saves.parent().unwrap()).unwrap();
    }

    #[test]
    fn the_last_ten_stay_and_nothing_of_anybody_elses_goes() {
        let (saves, into) = place("ten");
        fs::create_dir_all(into.join("mine")).unwrap();
        for i in 10..25 {
            save(&saves, &vec![b'x'; i]);
            assert!(copy_of(&saves, &into, &format!("20260101-0000{i}")).unwrap().is_some());
        }
        let left = copies(&into).unwrap();
        assert_eq!(left.len(), KEPT);
        assert!(left[0].ends_with("20260101-000015") && left[KEPT - 1].ends_with("20260101-000024"));
        assert!(into.join("mine").is_dir());
        fs::remove_dir_all(saves.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_copy_cut_off_half_way_is_none_and_goes() {
        let (saves, into) = place("cut");
        save(&saves, b"whole");
        fs::create_dir_all(into.join("20260101-000001.part/slot")).unwrap();
        fs::create_dir_all(into.join("theirs.part")).unwrap();
        assert!(copies(&into).unwrap().is_empty());
        assert_eq!(copy_of(&saves, &into, "20260101-000002").unwrap(), Some(into.join("20260101-000002")));
        assert!(!into.join("20260101-000001.part").exists() && into.join("theirs.part").is_dir());
        fs::remove_dir_all(saves.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_name_is_a_time() {
        assert!(ours(&now()), "{}", now());
        assert!(!ours("mine") && !ours("20260101-000001.part") && !ours("2026010100000001"));
    }

    #[test]
    fn it_is_on_unless_it_is_said_to_be_off() {
        assert!(wanted(None) && wanted(Some("1")) && wanted(Some("")));
        assert!(!wanted(Some("0")) && !wanted(Some(" Off ")));
    }
}
