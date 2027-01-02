//! The Release notes page: what each version brought.
//!
//! The notes are the sections of CHANGELOG.md, which is built into the launcher, so they are there without a
//! connection. The releases on GitHub only add what this copy of it cannot have: newer versions, and release
//! candidates for who takes them. They are kept for a while (notes_cache.rs). Nothing here is HTML: the page gets the Markdown as it is written, and makes its
//! elements itself (src/release-notes.js).

use anyhow::{Context, Result, ensure};
use reqwest::Url;
use serde::Serialize;
use tauri::{State, async_runtime};

use crate::{
    Launcher, Reply, allow_dev_updates, marketplace, reply,
    updater::{self, CURRENT_VERSION, KnownRelease, Look, OFFICIAL_REPO, ReleaseFiles, SemVer, parse_semver},
    version_switch,
};

const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");
/// Versions of the changelog that never had a release of their own.
const NOT_PUBLISHED: [&str; 1] = ["1.0.1"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseNote {
    version: String,
    /// `2026-12-30`, or empty.
    date: String,
    /// What the heading says after the version, or empty.
    title: String,
    /// Markdown, without that heading.
    body: String,
    /// The release on GitHub, or empty where it is not known to have one.
    url: String,
    /// A release candidate or another version before a full one.
    candidate: bool,
    is_current: bool,
    /// Newer than this launcher.
    is_newer: bool,
    /// Its files, where this launcher can change to it.
    files: Option<ReleaseFiles>,
    /// From before the versions this launcher can change to.
    is_too_old: bool,
    /// Came with this launcher and not yet with the version whose notes were last seen.
    is_new: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseNotes {
    notes: Vec<ReleaseNote>,
    /// False: the releases on GitHub were asked for and did not come.
    complete: bool,
}

/// The day in the brackets of a heading: `(2026-12-30)`, `(pre-0.3.0, 2026-12-15)`.
fn day(text: &str) -> &str {
    let is_day = |part: &&str| {
        part.len() == 10
            && part.bytes().enumerate().all(|(i, b)| if matches!(i, 4 | 7) { b == b'-' } else { b.is_ascii_digit() })
    };
    text.split(['(', ')', ',', ' ']).find(is_day).unwrap_or("")
}

/// Version, day and title of `v1.0.0 (2026-12-30) — Title`. None for a heading of something that was not released:
/// `Unreleased`, `v0.3.0 release candidate (2026-12-14, not published)`.
fn heading(text: &str) -> Option<(&str, &str, &str)> {
    let (version, rest) = text.trim().split_once(char::is_whitespace).unwrap_or((text.trim(), ""));
    parse_semver(version)?;
    let rest = rest.trim_start();
    if !rest.is_empty() && !rest.starts_with(['(', '—', '-']) {
        return None;
    }
    let title = rest.split_once('—').map_or("", |(_, title)| title.trim());
    Some((version.trim_start_matches(['v', 'V']), day(rest), title))
}

fn note(version: &str, date: &str, title: &str, body: &str, url: String) -> Option<(SemVer, ReleaseNote)> {
    let parsed = parse_semver(version)?;
    let candidate = parsed.is_pre();
    let is_too_old = version_switch::too_old(&parsed);
    Some((
        parsed,
        ReleaseNote {
            version: version.to_owned(),
            date: date.to_owned(),
            title: title.to_owned(),
            body: body.trim().to_owned(),
            url,
            candidate,
            is_current: false,
            is_newer: false,
            files: None,
            is_too_old,
            is_new: false,
        },
    ))
}

/// The released versions of a changelog.
fn sections(changelog: &str) -> Vec<(SemVer, ReleaseNote)> {
    let mut found: Vec<(&str, String)> = Vec::new();
    for line in changelog.lines() {
        if let Some(text) = line.strip_prefix("## ") {
            found.push((text, String::new()));
        } else if let Some((_, body)) = found.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    let mut notes: Vec<(SemVer, ReleaseNote)> = Vec::new();
    for (text, body) in found {
        let Some((version, date, title)) = heading(text) else { continue };
        // Full versions are on the official page, but for one that was skipped ([`merge`]). Candidates may be elsewhere:
        // GitHub's own list says where.
        let url = match version.contains('-') || NOT_PUBLISHED.contains(&version) {
            true => String::new(),
            false => format!("https://github.com/{OFFICIAL_REPO}/releases/tag/v{version}"),
        };
        notes.extend(note(version, date, title, &body, url).filter(|(v, _)| notes.iter().all(|(seen, _)| seen != v)));
    }
    notes
}

/// A release's text without a first heading that only names the version, and that heading's title.
fn without_heading<'a>(body: &'a str, version: &str) -> (&'a str, &'a str) {
    let body = body.trim_start_matches(['\u{feff}', '\r', '\n', ' ']);
    let (first, rest) = body.split_once('\n').unwrap_or((body, ""));
    let text = first.trim_start_matches('#');
    if text.len() == first.len() || !text.contains(version) {
        return (body, "");
    }
    (rest, heading(text).map_or("", |(_, _, title)| title))
}

fn published(release: updater::PublishedNotes) -> Option<(SemVer, ReleaseNote)> {
    let version = release.tag.trim().trim_start_matches(['v', 'V']);
    let (body, title) = without_heading(&release.body, version);
    note(version, day(release.published_at.get(..10).unwrap_or("")), title, body, release.url)
}

/// Both, newest first. The changelog's text stays, so that what is being read does not change when the answer from
/// GitHub comes. Of the candidates only GitHub has, those before the newest full version have had their day: its
/// notes say what became of them.
fn merge(
    mut notes: Vec<(SemVer, ReleaseNote)>,
    online: Vec<(SemVer, ReleaseNote)>,
    current: &str,
    seen: Option<&str>,
) -> Vec<ReleaseNote> {
    let current = parse_semver(current);
    let seen = seen.and_then(parse_semver);
    let newest_full = notes.iter().chain(&online).map(|(v, _)| v).filter(|v| !v.is_pre()).max().cloned();
    // A version of the changelog that GitHub does not list, though it lists older ones, was never published (1.0.1).
    if let Some(oldest) = online.iter().map(|(v, _)| v).filter(|v| !v.is_pre()).min() {
        for (version, note) in notes.iter_mut().filter(|(v, _)| !v.is_pre() && v > oldest) {
            if online.iter().all(|(listed, _)| listed != version) {
                note.url.clear();
            }
        }
    }
    for (version, release) in online {
        if let Some((_, known)) = notes.iter_mut().find(|(v, _)| *v == version) {
            known.url = release.url;
            if known.date.is_empty() {
                known.date = release.date;
            }
        } else if !release.candidate || Some(&version) > newest_full.as_ref() || Some(&version) == current.as_ref() {
            notes.push((version, release));
        }
    }
    notes.sort_by(|(a, _), (b, _)| b.cmp(a));
    notes
        .into_iter()
        .map(|(version, mut note)| {
            note.is_current = current.as_ref() == Some(&version);
            note.is_newer = current.as_ref().is_some_and(|current| version > *current);
            note.is_new = !note.is_newer && seen.as_ref().map_or(note.is_current, |seen| version > *seen);
            note
        })
        .collect()
}

fn notes(look: Look, allow_dev_updates: bool, seen: Option<&str>) -> ReleaseNotes {
    // Who runs a candidate reads of the next one, too.
    let (releases, complete) = updater::published_notes(allow_dev_updates || CURRENT_VERSION.contains('-'), look);
    // The offered update's text is here already: its notes open even if GitHub fails now.
    let releases = releases.into_iter().chain(updater::offered_notes()).filter_map(published).collect();
    let mut notes = merge(sections(CHANGELOG), releases, CURRENT_VERSION, seen);
    for note in notes.iter_mut().filter(|note| !note.is_current) {
        note.files = updater::release_files(&note.url, allow_dev_updates);
    }
    ReleaseNotes { notes, complete }
}

/// The versions this launcher can change to as far as it knows them by itself. Asks nothing of the internet.
pub(crate) fn known_releases(allow_dev_updates: bool) -> Vec<KnownRelease> {
    let known = notes(Look::Kept, allow_dev_updates, None).notes.into_iter();
    known
        .filter_map(|note| {
            let files = note.files.or_else(|| updater::release_files(&note.url, allow_dev_updates))?;
            Some(KnownRelease { date: note.date, files })
        })
        .collect()
}

/// `online`: GitHub may be asked, if it was not lately. `again`: the player asks for it after it had failed.
/// `seen`: the version whose notes the player last saw, None if there is none yet.
#[tauri::command]
pub async fn release_notes(
    state: State<'_, Launcher>,
    online: bool,
    again: bool,
    seen: Option<String>,
) -> Reply<ReleaseNotes> {
    let state = state.inner().clone();
    let look = Look::new(online, again);
    async_runtime::spawn_blocking(move || notes(look, allow_dev_updates(&state), seen.as_deref()))
        .await
        .map_err(|error| error.to_string())
}

/// An address in the notes that may be opened. They are texts from the internet: GitHub's pages and nothing else.
fn github_link(address: &str) -> Result<Url> {
    let url = Url::parse(address).context("Not a web address")?;
    ensure!(
        url.scheme() == "https"
            && url.host_str() == Some("github.com")
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none(),
        "Only pages on github.com can be opened from here"
    );
    Ok(url)
}

/// Opens a link of the notes in the browser, written anew from its parts (as in marketplace.rs).
#[tauri::command]
pub fn open_release_link(address: String) -> Reply<()> {
    reply(github_link(&address).and_then(|url| marketplace::open_in_explorer(url.as_str())))
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_launcher_knows_versions_to_change_to_by_itself() {
        let known: Vec<String> = known_releases(false).into_iter().map(|known| known.files.tag().to_owned()).collect();
        for tag in ["v1.0.0", "v0.8.2", "v0.7.0"] {
            assert!(known.iter().any(|there| there == tag), "{tag}");
        }
        assert!(["v1.0.1", "v0.6.0"].iter().all(|tag| known.iter().all(|there| there != tag)));
    }

    use super::*;

    fn release(tag: &str, body: &str) -> (SemVer, ReleaseNote) {
        published(updater::PublishedNotes {
            tag: tag.to_owned(),
            body: body.to_owned(),
            url: format!("https://github.com/o/p/releases/tag/{tag}"),
            published_at: "2026-12-31T00:32:48Z".to_owned(),
        })
        .unwrap()
    }

    fn versions(notes: &[ReleaseNote]) -> Vec<&str> {
        notes.iter().map(|n| n.version.as_str()).collect()
    }

    const LOG: &str = "# Changelog\r\n\r\n## Unreleased\r\n\r\n- Soon\r\n\r\n## v1.1.0-rc1 (2026-12-30)\r\n\r\n- Try it\r\n\r\n\
        ## v1.0.0 (2026-12-29) — Big — and good\r\n\r\nIntro\r\n\r\n### New\r\n- One\r\n\r\n\
        ## v0.3.0 (2026-12-16) — final\n- Full\n\n## v0.3.0-pre (pre-0.3.0, 2026-12-15) — early\n- Pre\n\n\
        ## v0.3.0 release candidate (2026-12-14, not published) — never\n- Never\n";

    #[test]
    fn the_changelog_becomes_one_note_for_each_released_version() {
        let notes = merge(sections(LOG), Vec::new(), "1.0.0", None);
        assert_eq!(versions(&notes), ["1.1.0-rc1", "1.0.0", "0.3.0", "0.3.0-pre"]);
        assert_eq!((notes[1].date.as_str(), notes[1].title.as_str()), ("2026-12-29", "Big — and good"));
        assert_eq!(notes[1].body, "Intro\n\n### New\n- One");
        assert_eq!(notes[1].url, "https://github.com/recompdev/tequila/releases/tag/v1.0.0");
        assert_eq!(notes[2].body, "- Full");
        assert_eq!(notes[3].date, "2026-12-15");
        assert_eq!(notes.iter().map(|n| n.candidate).collect::<Vec<_>>(), [true, false, false, true]);
        // Where a candidate was published is not known without GitHub.
        assert_eq!(notes[0].url, "");
    }

    #[test]
    fn the_changelog_of_this_build_reads() {
        let notes = notes(Look::Kept, false, None);
        assert!(notes.complete && notes.notes.len() >= 21, "{}", notes.notes.len());
        for note in &notes.notes {
            // (This build's own has no date until it is released.)
            assert!(!note.body.is_empty() && (note.date.len() == 10 || note.is_current && note.date.is_empty()), "{}", note.version);
            assert!(!note.body.contains("\n## "), "{}", note.version);
            // No page that is not there, also as long as GitHub has not been asked.
            let published = !note.candidate && !NOT_PUBLISHED.contains(&note.version.as_str());
            assert_eq!(!note.url.is_empty(), published, "{}", note.version);
        }
        assert!(notes.notes.windows(2).all(|w| parse_semver(&w[0].version) > parse_semver(&w[1].version)));
        assert!(notes.notes.iter().any(|n| n.is_current && n.is_new), "CHANGELOG.md has no section for {CURRENT_VERSION}");
        // Every version but this one can be changed to, down to the oldest that knows today's files.
        for note in notes.notes.iter().filter(|n| !n.candidate) {
            let published = !NOT_PUBLISHED.contains(&note.version.as_str());
            assert_eq!(note.files.is_some(), published && !note.is_current && !note.is_too_old, "{}", note.version);
        }
        let oldest = notes.notes.iter().rfind(|n| n.files.is_some()).unwrap();
        assert_eq!(oldest.version, version_switch::OLDEST);
    }

    #[test]
    fn github_adds_what_the_changelog_lacks_and_leaves_its_texts() {
        let online = vec![
            release("v1.2.0-rc10", "# Tequila v1.2.0-rc10\n\nTen"),
            release("v1.2.0-rc2", "## v1.2.0-rc2 (2026-12-31) — Second\n\nTwo"),
            release("v1.1.0", ""),
            release("v1.1.0-rc1", "Another text"),
            release("v1.1.0-rc2", "Has had its day"),
            release("v1.0.0", "Another text"),
        ];
        let notes = merge(sections(LOG), online, "1.0.0", Some("1.0.0"));
        assert_eq!(versions(&notes), ["1.2.0-rc10", "1.2.0-rc2", "1.1.0", "1.1.0-rc1", "1.0.0", "0.3.0", "0.3.0-pre"]);
        assert_eq!((notes[0].body.as_str(), notes[0].title.as_str()), ("Ten", ""));
        assert_eq!((notes[1].body.as_str(), notes[1].title.as_str()), ("Two", "Second"));
        assert_eq!(notes[2].body, "");
        assert_eq!((notes[3].body.as_str(), notes[3].url.as_str()), ("- Try it", "https://github.com/o/p/releases/tag/v1.1.0-rc1"));
        assert_eq!(notes[4].body, "Intro\n\n### New\n- One");
        assert!(notes[..4].iter().all(|n| n.is_newer && !n.is_new) && notes[4].is_current);
        // An older candidate stays for who runs it.
        let own = merge(sections(LOG), vec![release("v0.9.0-rc1", "Own")], "0.9.0-rc1", None);
        assert!(own.iter().any(|n| n.version == "0.9.0-rc1" && n.is_current));
    }

    #[test]
    fn a_version_that_was_skipped_has_no_page() {
        let url = |online: Vec<(SemVer, ReleaseNote)>| {
            let notes = merge(sections(LOG), online, "1.1.0", None);
            notes.into_iter().find(|n| n.version == "1.0.0").unwrap().url
        };
        assert_eq!(url(vec![release("v1.1.0", ""), release("v0.3.0", "")]), "");
        // Not known: GitHub's list does not go back that far, or has not come.
        assert!(url(vec![release("v1.1.0", "")]).ends_with("/v1.0.0"));
        assert!(url(vec![release("v1.1.0", ""), release("v0.3.0-pre", "")]).ends_with("/v1.0.0"));
        assert!(url(Vec::new()).ends_with("/v1.0.0"));
    }

    #[test]
    fn new_is_what_came_since_the_notes_were_last_seen() {
        let new = |current: &str, seen: Option<&str>| {
            let notes = merge(sections(LOG), Vec::new(), current, seen);
            notes.into_iter().filter(|n| n.is_new).map(|n| n.version).collect::<Vec<_>>()
        };
        assert_eq!(new("1.1.0-rc1", Some("0.3.0")), ["1.1.0-rc1", "1.0.0"]);
        assert_eq!(new("1.0.0", Some("0.3.0")), ["1.0.0"]);
        assert!(new("1.0.0", Some("1.0.0")).is_empty());
        // Back to an earlier version: nothing in it is new.
        assert!(new("0.3.0", Some("1.0.0")).is_empty());
        // Never seen, or not a version: the installed one alone.
        assert_eq!(new("1.0.0", None), ["1.0.0"]);
        assert_eq!(new("1.0.0", Some("nonsense")), ["1.0.0"]);
    }

    #[test]
    fn only_a_heading_that_names_the_version_is_taken_off() {
        assert_eq!(without_heading("### Highlights\n- One", "1.0.0"), ("### Highlights\n- One", ""));
        assert_eq!(without_heading("Tequila v1.0.0 is out\n- One", "1.0.0"), ("Tequila v1.0.0 is out\n- One", ""));
        assert_eq!(without_heading("\r\n# Tequila v1.0.0", "1.0.0"), ("", ""));
    }

    #[test]
    fn only_github_pages_open() {
        for good in ["https://github.com/recompdev/tequila/releases/tag/v1.0.0", "https://github.com/a/b/issues/1#c"] {
            assert_eq!(github_link(good).unwrap().as_str(), good);
        }
        assert_eq!(github_link("https://github.com/a\" /select,c:\\").unwrap().as_str(), "https://github.com/a%22%20/select,c:/");
        for bad in [
            "", "calc.exe", "C:\\Windows\\System32\\calc.exe", "file:///C:/Windows/System32/calc.exe", "javascript:alert(1)",
            "http://github.com/a", "https://github.com.evil.example/a", "https://github.com@evil.example/a",
            "https://user@github.com/a", "https://github.com:8443/a", "https://gist.github.com/a", "https://example.com/",
        ] {
            assert!(github_link(bad).is_err(), "{bad}");
        }
    }
}
