//! What the repositories last said of their releases, in `release-notes.json` in the launcher's own folder, and when
//! they were asked. The Release notes page, the version menu and the settings read it before they ask anyone: however
//! often they are opened and the launcher started, GitHub is asked once for a while, and what it gave stays when it
//! cannot be reached. (Without an account it answers 60 requests an hour, for all who share an address.)

use std::{collections::BTreeMap, fs, io::Write, path::PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::updater::GitHubRelease;

/// An answer is good for this long,
const FRESH_SECS: u64 = 30 * 60;
/// and after none came the next try waits this long. "Try again" does not.
const PAUSE_SECS: u64 = 5 * 60;
/// Who asks for a good answer anew gets one that is older than this.
const AGAIN_SECS: u64 = 60;
/// GitHub counts anew every hour. A later time than that is one of a wrong clock.
const LIMIT_SECS: u64 = 60 * 60;

#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Answer {
    /// Seconds since 1970.
    asked_at: u64,
    failed: bool,
    /// Asking has no use before this, by GitHub's own word (seconds since 1970).
    limited_until: u64,
    /// Of the last answer that came.
    releases: Vec<GitHubRelease>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct NotesCache {
    /// None: kept until the launcher ends.
    #[serde(skip)]
    file: Option<PathBuf>,
    repositories: BTreeMap<String, Answer>,
}

impl NotesCache {
    pub const fn new() -> Self {
        Self { file: None, repositories: BTreeMap::new() }
    }

    /// A file that is missing or damaged is an empty one: all that is in it can be asked for again.
    pub fn open(file: PathBuf) -> Self {
        let kept: Option<Self> = fs::read(&file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
        Self { file: Some(file), ..kept.unwrap_or_default() }
    }

    /// Whether `repo` may be asked now. `again`: the player asked for it.
    pub fn is_due(&self, repo: &str, now: u64, again: bool) -> bool {
        self.repositories.get(repo).is_none_or(|last| {
            let pause = match (last.failed, again) {
                (true, _) => PAUSE_SECS,
                (false, true) => AGAIN_SECS,
                (false, false) => FRESH_SECS,
            };
            // (A time that is still to come: the PC's clock was set back.)
            let limited = !again && now < last.limited_until.min(last.asked_at.saturating_add(LIMIT_SECS));
            again && last.failed || now < last.asked_at || now - last.asked_at >= pause && !limited
        })
    }

    /// `releases`: None if no answer came. Those from before stay then, and also for an answer that has lost them all.
    pub fn keep(&mut self, repo: &str, now: u64, releases: Option<Vec<GitHubRelease>>) {
        let last = self.repositories.entry(repo.to_owned()).or_default();
        last.asked_at = now;
        let releases = releases.filter(|releases| !releases.is_empty() || last.releases.is_empty());
        last.failed = releases.is_none();
        last.limited_until = 0;
        if let Some(releases) = releases {
            last.releases = releases;
        }
    }

    /// After [`Self::keep`]: GitHub said that it gives no answer before `until`.
    pub fn limited(&mut self, repo: &str, until: u64) {
        self.repositories.entry(repo.to_owned()).or_default().limited_until = until;
    }

    pub fn releases(&self, repo: &str) -> &[GitHubRelease] {
        self.repositories.get(repo).map_or(&[], |last| &last.releases)
    }

    pub fn failed(&self, repo: &str) -> bool {
        self.repositories.get(repo).is_some_and(|last| last.failed)
    }

    pub fn save(&self) -> Result<()> {
        let Some(file) = &self.file else { return Ok(()) };
        let dir = file.parent().context("The release notes have no folder")?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(&serde_json::to_vec(self)?)?;
        temp.persist(file).with_context(|| format!("Saving {}", file.display()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPO: &str = "o/p";

    fn some_notes() -> Vec<GitHubRelease> {
        serde_json::from_value(serde_json::json!([{ "tag_name": "v1.0.0", "body": "- Notes" }])).unwrap()
    }

    #[test]
    fn asks_once_for_a_while_also_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("release-notes.json");
        let mut cache = NotesCache::open(file.clone());
        assert!(cache.is_due(REPO, 1_000_000, false));
        cache.keep(REPO, 1_000_000, Some(some_notes()));
        cache.save().unwrap();

        let mut cache = NotesCache::open(file.clone());
        assert!(!cache.is_due(REPO, 1_000_000 + FRESH_SECS - 1, false));
        assert!(!cache.is_due(REPO, 1_000_000 + AGAIN_SECS - 1, true), "it was only just asked");
        assert!(cache.is_due(REPO, 1_000_000 + AGAIN_SECS, true));
        assert!(cache.is_due(REPO, 1_000_000 + FRESH_SECS, false));
        assert!(cache.is_due(REPO, 999_999, false), "the clock was set back");
        assert!(cache.is_due("another/one", 1_000_001, false));

        // No answer: the notes stay, and the pause is a shorter one that the player can end.
        cache.keep(REPO, 2_000_000, None);
        cache.save().unwrap();
        let mut cache = NotesCache::open(file);
        assert!(cache.failed(REPO));
        assert_eq!(cache.releases(REPO)[0].body, "- Notes");
        assert!(!cache.is_due(REPO, 2_000_000 + PAUSE_SECS - 1, false));
        assert!(cache.is_due(REPO, 2_000_000 + PAUSE_SECS, false));
        assert!(cache.is_due(REPO, 2_000_001, true));
        // It said when it answers again. The player can still try, as from another connection.
        for (until, due) in [(2_002_000, 2_002_000), (2_000_100, 2_000_000 + PAUSE_SECS), (u64::MAX, 2_000_000 + LIMIT_SECS)] {
            cache.limited(REPO, until);
            assert!(!cache.is_due(REPO, due - 1, false) && cache.is_due(REPO, due, false), "{until}");
            assert!(cache.is_due(REPO, 2_000_001, true));
        }
        // An empty list is no answer from a repository that had releases.
        cache.keep(REPO, 3_000_000, Some(Vec::new()));
        assert!(cache.failed(REPO) && cache.releases(REPO).len() == 1);
    }

    #[test]
    fn a_damaged_file_or_none_is_an_empty_one() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("release-notes.json");
        for bytes in [&b""[..], b"{", b"[]", b"\xff\xfe", br#"{"repositories":{"o/p":{"releases":[{}]}}}"#] {
            fs::write(&file, bytes).unwrap();
            let mut cache = NotesCache::open(file.clone());
            assert!(cache.is_due(REPO, 1, false) && cache.releases(REPO).is_empty());
            cache.keep(REPO, 1, Some(some_notes()));
            cache.save().unwrap();
            assert_eq!(NotesCache::open(file.clone()).releases(REPO).len(), 1);
        }
        // A folder that cannot be written: the notes stay in memory.
        let mut cache = NotesCache::open(dir.path().join("none").join("release-notes.json"));
        cache.keep(REPO, 1, Some(some_notes()));
        assert!(cache.save().is_err());
        assert_eq!(cache.releases(REPO).len(), 1);
    }

    #[test]
    fn a_time_that_cannot_be_is_no_reason_to_stop() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("release-notes.json");
        let never = u64::MAX;
        fs::write(&file, format!(r#"{{"repositories":{{"{REPO}":{{"askedAt":{never},"limitedUntil":{never}}}}}}}"#)).unwrap();
        assert!(NotesCache::open(file).is_due(REPO, 1_700_000_000, false));
    }
}
